//! Clip and weapon changes invalidate the figure's arm binding. Rebuild the changed inputs here, then
//! draw the new binding in the same frame, before the legs and the turn limit run.
use super::lower::{set, vec};
use super::*;
use crate::figure::{GSSimFigurePose, GSSimLegs, Skel, parents_of};
use crate::figure_rig::{self as rig, GSSimFigureRig};
use crate::finger_ease::GSSimFingerEase;
use crate::secondary::GSSimSecondary;
use crate::stock::Stock;
use crate::support_hand::GSSimSupportHand;
use godot::classes::Skeleton3D;

static FIGURE: Stock = Stock::new(
    "gs_humanoid_figure.gd",
    &[
        "_upper_plain",
        "_apply_upper",
        "_queue_rig",
        "_apply_carry",
        "_apply_aim",
    ],
);
static CARRY: Stock = Stock::new(
    "gs_humanoid_carry_pose.gd",
    &["native_args", "apply", "ease_due"],
);
static RIG: Stock = Stock::new(
    "gs_humanoid_figure_rig.gd",
    &["_tell_wrap", "_tell_hold", "_bind_rig"],
);
struct Arm {
    bones: PackedInt32Array,
    keyed: PackedByteArray,
    frame: PackedFloat64Array,
}

fn arm(
    k: &Kit,
    f: &Script,
    carry: &Script,
    animation: &Gd<Animation>,
    skeleton: &Gd<Skeleton3D>,
) -> Option<Arm> {
    let b = &k.b;
    set(carry, &b.support_grip, rig::NONE);
    let clip = field::<StringName>(f, &b.clip)?;
    let weight = real(carry, &b.weight) * (1.0 - real(f, &b._overlay_weight).clamp(0.0, 1.0));
    if clip == k.clips.all[11] || clip == k.clips.all[16] || weight <= 0.001 {
        return None;
    }
    let style = part(carry, &b.style)?;
    let climb = real(f, &"_climb".into());
    let pitch = crate::figure_held::carry_pitch(
        real(f, &b.aim_pitch),
        real(&style, &"crouch_lift".into()),
        real(&style, &"pitch_up".into()),
        real(f, &"_fold".into()),
        climb,
    );
    let size = real(f, &b.height) / 1.8;
    let sprint = real(f, &"_sprint".into()).max(climb);
    let stride = stride_fraction(k, f);
    if CARRY.own(carry) & 1 != 0 {
        // A game's own carry pose answers for its arm.
        let args = call(
            carry,
            &"native_args".into(),
            &[
                f.get(&b._carry_n),
                skeleton.to_variant(),
                f.get(&b._model),
                f.get(&b._anim),
                pose::space(f).to_variant(),
                animation.to_variant(),
                stride.to_variant(),
                pitch.to_variant(),
                size.to_variant(),
                sprint.to_variant(),
                real(f, &b._speed).to_variant(),
                real(f, &b._overlay_weight).to_variant(),
            ],
        )
        .try_to::<AnyArray>()
        .ok()?;
        return Some(Arm {
            bones: args.get(0)?.try_to().ok()?,
            keyed: args.get(1)?.try_to().ok()?,
            frame: args.get(2)?.try_to().ok()?,
        });
    }
    let (bones, keyed) = carry_args::ready(k, f, carry, &style, animation, skeleton)?;
    let two = yes(&style, &b.two_handed) && yes(carry, &b.explicit) && real(carry, &b.swap) < 0.3;
    let frame = PackedFloat64Array::from(
        &[
            weight,
            sprint,
            stride,
            pitch,
            size,
            real(f, &b._speed),
            f64::from(u8::from(two)),
        ][..],
    );
    Some(Arm {
        bones,
        keyed,
        frame,
    })
}

pub(super) fn hand_on_gun(k: &Kit, f: &Script) -> bool {
    let hold = field::<i64>(f, &k.b.hold).unwrap_or_default();
    if hold != 1 {
        return hold != 0;
    }
    let slung = yes(f, &"emote_stows_gun".into())
        && !field::<StringName>(f, &k.b.action)
            .unwrap_or_default()
            .is_empty()
        && !yes(f, &k.b.downed)
        && !yes(f, &"seated".into())
        && !yes(f, &"driving".into())
        && part(f, &"_own".into()).is_some_and(|own| field::<i64>(&own, &"mode".into()) == Some(0));
    !slung
}

fn plan(f: &Script, animation: &Gd<Animation>, held: bool) -> Option<PackedFloat64Array> {
    let plans = field::<AnyDictionary>(f, &"_aim_plans".into())
        .and_then(|d| d.get(&animation.to_variant()));
    if let Some(plan) = plans
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .and_then(|a| a.get(usize::from(held)))
        .and_then(|v| v.try_to().ok())
    {
        return Some(plan);
    }
    call(f, &"_clip_plan".into(), &[]).try_to().ok()
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn queue(
    this: &mut Gd<GSSimFigureSteps>,
    k: &Kit,
    f: &Script,
    carry: &Script,
    skeleton: &Gd<Skeleton3D>,
    animation: &Gd<Animation>,
    arm: Option<&Arm>,
    plan: Option<&PackedFloat64Array>,
    handed: bool,
) -> bool {
    let b = &k.b;
    let slot = field::<i32>(f, &b._step_slot).unwrap_or(-1);
    let Some(mut rig) = field::<Gd<GSSimFigureRig>>(f, &b._rig) else {
        return false;
    };
    let Some(mut hand) = field::<Gd<GSSimSupportHand>>(f, &"_hold_n".into()) else {
        return false;
    };
    let Some(ease) = field::<Gd<GSSimFingerEase>>(carry, &b._ease) else {
        return false;
    };
    let Some(state) = field::<Gd<GSSimCarryState>>(carry, &b._state) else {
        return false;
    };
    if slot < 0 || !yes(f, &b._step_bound) || this.bind_mut().bones(slot).is_none() {
        return false;
    }
    let fresh = !same(f, &b._rig_skeleton, f, &b._skeleton)
        || !is(&f.get(&b._rig_carry), carry.instance_id())
        || !same(f, &b._rig_ease, carry, &b._ease);
    if fresh {
        set(f, &b._rig_skeleton, skeleton.clone());
        set(f, &b._rig_carry, carry.clone());
        set(f, &b._rig_ease, ease.clone());
        let legs = part(f, &b.legs).and_then(|v| field::<Gd<GSSimLegs>>(&v, &"_n".into()));
        rig.bind_mut().bind_to(
            Some(skeleton.clone()),
            field(f, &"_pose_n".into()),
            legs,
            Some(hand.clone()),
            Some(ease),
            Some(state.clone()),
        );
        if let Some(mut secondary) =
            part(f, &b.secondary).and_then(|v| field::<Gd<GSSimSecondary>>(&v, &b._native))
        {
            secondary.bind_mut().elbows_of(Some(state.clone()));
        }
        hand.bind_mut().elbows_of(Some(state));
    }
    let clip = field::<StringName>(f, &b.clip).unwrap_or_default();
    let bones = arm
        .map(|a| a.bones.clone())
        .or_else(|| field(f, &"_rig_arm".into()))
        .unwrap_or_default();
    let keyed = arm
        .map(|a| a.keyed.clone())
        .or_else(|| field(f, &"_rig_keyed".into()))
        .unwrap_or_default();
    let aim = plan
        .cloned()
        .or_else(|| field(f, &"_rig_plan".into()))
        .unwrap_or_default();
    set(f, &b._rig_clip, clip.clone());
    set(f, &"_rig_arm".into(), bones.clone());
    set(f, &"_rig_keyed".into(), keyed.clone());
    set(f, &"_rig_plan".into(), aim.clone());
    let (support, chain) = grip::bones(k, f);
    rig.bind_mut().clip(
        animation.instance_id().to_i64(),
        bones,
        keyed,
        aim,
        support,
        chain,
    );
    let style = part(carry, &b.style);
    let two = style.as_ref().is_some_and(|s| yes(s, &b.two_handed));
    let short = two
        && style
            .as_ref()
            .is_some_and(|s| vec(s, &"support".into()).length() < 0.15);
    let flags = i64::from(two)
        + i64::from(short) * 2
        + i64::from(plan.is_some()) * 4
        + i64::from(arm.is_some()) * 8;
    let lift = style
        .as_ref()
        .map_or(0.0, |s| real(s, &"crouch_lift".into()));
    let pitch = style.as_ref().map_or(0.0, |s| real(s, &"pitch_up".into()));
    let height = real(f, &b.height);
    let base = Transform3D::new(
        field(f, &b._model_basis).unwrap_or(Basis::IDENTITY),
        vec(f, &b._model_origin),
    );
    let clips = if k.clips.strides(&clip) {
        field::<Gd<GSSimClipPlayer>>(f, &b._clips)
    } else {
        None
    };
    let stride = if clips.is_some() {
        super::clip::stride_table(k, f, &clip)
    } else {
        PackedFloat32Array::new()
    };
    set(f, &b._told_slot, -1i64);
    let bound = this.bind_mut().hold_rig(
        slot,
        Some(rig),
        flags,
        PackedFloat64Array::from(&[lift, pitch, height / 1.8][..]),
        base,
        clips,
        clip,
        stride,
        field(f, &b.support_node),
        vec(f, &b.support_node_offset),
    );
    if !bound {
        return false;
    }
    set(f, &b._told_slot, i64::from(slot));
    set(f, &b._told_arm, arm.is_some());
    set(f, &b._told_hand, handed);
    set(f, &b._told_wrap, false);
    set(f, &b._told_height, height);
    for (dest, source) in [
        (&b._told_clips, &b._clips),
        (&b._told_node, &b.support_node),
        (&b._told_offset, &b.support_node_offset),
        (&b._told_basis, &b._model_basis),
        (&b._told_origin, &b._model_origin),
    ] {
        set(f, dest, f.get(source));
    }
    set(f, &b._told_style, carry.get(&b.style));
    true
}

pub(super) fn wrap(k: &Kit, f: &Script, carry: &Script) {
    if RIG.own(f) & 1 != 0 {
        call(f, &"_tell_wrap".into(), &[true.to_variant()]);
        return;
    }
    if yes(f, &k.b._told_arm)
        && !yes(f, &k.b.downed)
        && part(carry, &k.b.style).is_some_and(|s| yes(&s, &k.b.two_handed))
        && let Some(skeleton) = field::<Gd<Skeleton3D>>(f, &k.b._skeleton)
    {
        set(f, &k.b._told_wrap, true);
        grip::wrap(k, f, &skeleton);
    }
}

pub(super) fn draw(
    this: &mut Gd<GSSimFigureSteps>,
    k: &Kit,
    n: &upper::Names,
    f: &Script,
    carry: &mut Script,
    state: Option<usize>,
) -> bool {
    if FIGURE.own(f) & 1 != 0 {
        return false;
    }
    let b = &k.b;
    let Some(mut skeleton) = field::<Gd<Skeleton3D>>(f, &b._skeleton) else {
        return true;
    };
    let Some(mut pose) = field::<Gd<GSSimFigurePose>>(f, &"_pose_n".into()) else {
        return true;
    };
    let clip = field::<StringName>(f, &b.clip).unwrap_or_default();
    let Some(animation) =
        field::<Gd<AnimationPlayer>>(f, &b._anim).and_then(|p| p.get_animation(&clip))
    else {
        return true;
    };
    let seen = yes(f, &b._st_seen);
    let far = real(f, &b._st_far);
    let near = seen && far <= super::clip::ANIM_FAR;
    let space = pose::space(f);
    let handed = hand_on_gun(k, f);
    let plan = plan(f, &animation, handed);
    let cut = part(f, &b._ease).filter(|blend| real(blend, &b.left) > 0.0);
    let change = yes(carry, &b.explicit)
        && part(carry, &b.style).is_some_and(|s| yes(&s, &b.two_handed))
        && (yes(carry, &"switching".into()) || real(carry, &b.swap) >= 0.3);
    let arm = if near {
        arm(k, f, carry, &animation, &skeleton)
    } else {
        None
    };
    if cut.is_none()
        && FIGURE.own(f) == 0
        && CARRY.own(carry) == 0
        && RIG.own(f) & 6 == 0
        && !change
        && queue(
            this,
            k,
            f,
            carry,
            &skeleton,
            &animation,
            arm.as_ref(),
            plan.as_ref(),
            handed,
        )
    {
        upper::arms(this, k, n, f, carry, state);
        return true;
    }
    let pitch = real(f, &b.aim_pitch);
    let sprint = real(f, &b._sprint) * (1.0 - real(carry, &b.weight));
    if seen
        && !yes(f, &b.downed)
        && !matches!(state, Some(8..=10))
        && (pitch.abs() >= 0.00001 || sprint > 0.0)
        && let Some(plan) = plan
    {
        pose.bind_mut()
            .aim(Some(skeleton.clone()), plan, space, pitch, -0.6 * sprint);
    }
    if let Some(blend) = cut
        && let Some(blend) = crate::figure_ease::step(blend, real(f, &b._st_delta))
    {
        let parents = parents_of(&skeleton);
        blend.write(&mut Skel::new(
            &mut skeleton,
            &parents,
            &mut Vec::new(),
            &mut Vec::new(),
        ));
    }
    if let Some(legs) = part(f, &b.legs)
        && let Some(mut native) = field::<Gd<GSSimLegs>>(&legs, &"_n".into())
    {
        let twist = real(&legs, &b.twist);
        if twist.abs() >= 0.00001 {
            native
                .bind_mut()
                .apply(Some(skeleton.clone()), vec(f, &b._st_up), twist)
        }
    }
    let drawn = arm.is_some();
    if near && FIGURE.own(f) & 8 != 0 {
        call(f, &"_apply_carry".into(), &[]);
    } else if let Some(arm) = arm {
        let grip = pose.bind_mut().carry(
            Some(skeleton.clone()),
            arm.bones,
            arm.keyed,
            space,
            arm.frame,
        );
        set(carry, &b.support_grip, grip);
    }
    let close = seen && far <= 22.0;
    if close {
        grip::support(k, f, None);
    }
    if near && let Some(mut ease) = field::<Gd<GSSimFingerEase>>(carry, &b._ease) {
        let grip = vec(carry, &b.support_grip);
        let out = ease.bind_mut().ease(
            Some(skeleton),
            drawn,
            if drawn {
                animation.instance_id().to_i64()
            } else {
                0
            },
            grip,
        );
        set(carry, &b.eased, out.w > 0.0);
        if out.w > 0.0 && grip.is_finite() {
            set(carry, &b.support_grip, Vector3::new(out.x, out.y, out.z))
        }
        if out.w > 0.0 && close {
            grip::support(k, f, None);
        }
    }
    true
}

pub(super) fn replay(k: &Kit, f: &Script) {
    let b = &k.b;
    let Some(carry) = part(f, &b.carry) else {
        return;
    };
    let Some(skeleton) = field::<Gd<Skeleton3D>>(f, &b._skeleton) else {
        return;
    };
    let Some(mut pose) = field::<Gd<GSSimFigurePose>>(f, &b._carry_n) else {
        return;
    };
    let Some(clip) = field::<StringName>(f, &b.clip) else {
        return;
    };
    let Some(animation) =
        field::<Gd<AnimationPlayer>>(f, &b._anim).and_then(|p| p.get_animation(&clip))
    else {
        return;
    };
    if let Some(arm) = arm(k, f, &carry, &animation, &skeleton) {
        let grip = pose.bind_mut().carry(
            Some(skeleton),
            arm.bones,
            arm.keyed,
            pose::space(f),
            arm.frame,
        );
        set(&carry, &b.support_grip, grip);
    }
}
