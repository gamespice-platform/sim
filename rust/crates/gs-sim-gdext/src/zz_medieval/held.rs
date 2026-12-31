//! `GSSimMedievalHeld`: a held medieval weapon's whole frame in one call: animation, grip, string, bent limbs, the
//! nocked missile and the arms.

use godot::builtin::{AnyArray, EulerOrder, VarDictionary};
use godot::classes::{Mesh, Node3D, Skeleton3D};
use godot::prelude::*;

pub(super) mod events;
mod glove;

use super::anim::{self, Pose};
use super::arms::{self, Reach, facing, line};
use super::cord::Cord;
use super::{number, vector};
use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(HeldNames {
    shoulder,
    bone,
    show_arms,
    hand_mounted,
    carry_shift,
    carry_shift_aimed,
    aim = "_aim",
    shared_arms,
    anim,
    weapon_id,
    arms,
    tick,
    step,
    advance,
    pose,
    grip_transform,
    glove_mesh,
    shared = "_shared",
    shared_for = "_shared_for",
    take_shared = "_take_shared",
    dt = "_dt",
    grip = "_grip",
    row = "_row",
    string_a = "_string_a",
    string_b = "_string_b",
    missile = "_missile",
    skel = "_skel",
    limbs = "_arms",
});

thread_local! {
    static KEYS: HeldNames = HeldNames::default();
}

static HELD: Stock = Stock::new(
    "zz_medieval_held.gd",
    &[
        "grip_transform",
        "step",
        "glove_mesh",
        "_on_loosed",
        "_on_cue",
        "_take_shared",
    ],
);
const GRIP: u32 = 1;
const STEP: u32 = 2;
static ANIM: Stock = Stock::new("zz_weapon_anim.gd", &["advance", "pose"]);
const ADVANCE: u32 = 1;
const POSE: u32 = 2;

/// How far holstered a weapon has left the hand: gone from view, not just lowered (the arms too).
const STOWED: f64 = 0.97;
/// A figure's hand: a little over life size reads.
const FIGURE_SCALE: f64 = 1.6;

fn row_of(view: &Gd<Node3D>, k: &HeldNames) -> VarDictionary {
    any_dict::element(&view.get(&k.row))
}

fn turned(degrees: Vector3) -> Basis {
    Basis::from_euler(
        EulerOrder::YXZ,
        Vector3::new(
            degrees.x.to_radians(),
            degrees.y.to_radians(),
            degrees.z.to_radians(),
        ),
    )
}

fn step_anim(view: &Gd<Node3D>, k: &HeldNames, dt: f64) {
    if let Some(mut anim) = held::<Object>(view, &k.anim) {
        if ANIM.own(&anim) & ADVANCE != 0 {
            anim.call(&k.advance, &[dt.to_variant()]);
        } else {
            anim::step(&mut anim, dt);
        }
    }
}

fn pose_of(view: &Gd<Node3D>, k: &HeldNames) -> Pose {
    held::<Object>(view, &k.anim).map_or_else(Pose::default, |mut anim| {
        if ANIM.own(&anim) & POSE != 0 {
            Pose::from_answer(&any_dict::element(&anim.call(&k.pose, &[])))
        } else {
            anim::pose_of(&anim)
        }
    })
}

/// The grip in the aim frame, or in the hand of a figure that carries it.
fn grip_of(view: &Gd<Node3D>, k: &HeldNames, row: &VarDictionary, pose: &Pose) -> Transform3D {
    let hold = turned(vector(row, "hold").unwrap_or_default());
    let scale = number(row, "scale", 1.0);
    if read::<bool>(view, &k.hand_mounted) {
        // The carrier's mount may be scaled for gun models; these weapons are modelled in metres, so undo it.
        let mount = view
            .get_parent()
            .and_then(|p| p.try_cast::<Node3D>().ok())
            .filter(|p| p.is_inside_tree())
            .map_or(1.0, |p| {
                f64::from(p.get_global_transform().basis.get_scale().x).max(0.01)
            });
        let scale = (scale / mount * FIGURE_SCALE) as f32;
        return Transform3D::new(hold.scaled(Vector3::splat(scale)), Vector3::ZERO);
    }
    let rest = vector(row, "rest").unwrap_or(Vector3::new(0.3, -0.3, -0.5));
    let shift = read::<Vector3>(view, &k.carry_shift);
    let raised = read::<Vector3>(view, &k.carry_shift_aimed);
    let shift = if shift == raised {
        shift
    } else {
        let aim = held::<Object>(view, &k.anim).map_or(0.0, |anim| read::<f64>(&anim, &k.aim));
        shift.lerp(raised, aim as f32)
    };
    Transform3D::new(
        (turned(pose.rot) * hold).scaled(Vector3::splat(scale as f32)),
        rest + pose.pos + shift,
    )
}

/// The missile on the string: nock at `nock`, along the row's axis, or over the rest beside the stave.
fn missile_at(row: &VarDictionary, nock: Vector3) -> Transform3D {
    let arrow = row
        .get("projectile")
        .is_some_and(|p| p.to_string() == "arrow");
    // As `ZzMedievalModels.projectile_length`.
    let half = if arrow { 0.45 } else { 0.2 };
    let (axis, lift) = match vector(row, "arrow_rest") {
        Some(over) => ((over - nock).normalized_or_zero(), Vector3::ZERO),
        None => (
            vector(row, "nock_axis").unwrap_or(Vector3::FORWARD),
            vector(row, "nock_lift").unwrap_or_default(),
        ),
    };
    let up = if axis.y.abs() > 0.9 {
        Vector3::BACK
    } else {
        Vector3::UP
    };
    Transform3D::new(facing(axis, up), nock + axis * half + lift)
}

fn limbs(view: &Gd<Node3D>, k: &HeldNames) -> Vec<VarDictionary> {
    view.get(&k.limbs)
        .try_to::<AnyArray>()
        .map(|a| a.iter_shared().map(|v| any_dict::element(&v)).collect())
        .unwrap_or_default()
}

fn hide_limbs(view: &Gd<Node3D>, k: &HeldNames) {
    for arm in &limbs(view, k) {
        arms::show(arm, false);
    }
}

/// The shared arms reach for the weapon: they hold the grip node, so its pose is what moves them.
fn step_shared(view: &mut Gd<Node3D>, k: &HeldNames, stowed: bool) {
    let taken = held::<Object>(view, &k.shared).is_some()
        && read::<StringName>(view, &k.shared_for) == read::<StringName>(view, &k.weapon_id);
    if !taken && (HELD.own(view) & 32 == 0 || !view.call(&k.take_shared, &[]).booleanize()) {
        return;
    }
    if let Some(mut worn) =
        held::<Object>(view, &k.shared).and_then(|shared| held::<Node3D>(&shared, &k.arms))
    {
        worn.set_visible(!stowed);
        let dt = read::<f64>(view, &k.dt);
        #[cfg(feature = "arms")]
        crate::arms_tick::pose(&mut worn, 0., dt);
        #[cfg(not(feature = "arms"))]
        worn.call(&k.tick, &[0.0_f64.to_variant(), dt.to_variant()]);
    }
    write(view, &k.dt, 0.0_f64);
    hide_limbs(view, k);
}

/// Reaches both of the pack's own arms: the main hand to the grip, the other to the weapon's second grip, the string, or
/// hanging loose.
fn place_limbs(
    view: &mut Gd<Node3D>,
    k: &HeldNames,
    row: &VarDictionary,
    grip: Transform3D,
    pose: &Pose,
    string: Option<Vector3>,
    stowed: bool,
) {
    let shoulder = read::<Vector3>(view, &k.shoulder);
    let bone = read::<f64>(view, &k.bone) as f32;
    let shown = read::<bool>(view, &k.show_arms) && !stowed;
    let side = number(row, "side", 1.0) as f32;
    let up = grip.basis.col_b().normalized_or_zero();
    let second = vector(row, "offhand");
    let mut off = second.map_or(Vector3::new(-0.30 * side, -0.46, -0.34), |at| grip * at);
    let mut off_up = if second.is_some() {
        up
    } else {
        Vector3::FORWARD
    };
    let mut draw = 0.0;
    if let Some(at) = string {
        let on = pose.off_string as f32;
        if on > 0.0 {
            off = off.lerp(grip * at, on);
            off_up = if off_up.dot(up) > -0.99 {
                off_up.slerp(up, on)
            } else {
                up
            };
        }
        if second.is_none() {
            draw = on * gs_sim_hold::pack_pose::smoothstep(0.25, 0.85, pose.string_pull) as f32;
        }
    }
    let main = Reach {
        shoulder: Vector3::new(shoulder.x * side, shoulder.y, shoulder.z),
        hand: grip.origin,
        side,
        up,
        draw: 0.0,
        bone,
    };
    let other = Reach {
        shoulder: Vector3::new(-shoulder.x * side, shoulder.y, shoulder.z),
        hand: off,
        side: -side,
        up: off_up,
        draw,
        bone,
    };
    for (mut arm, to) in limbs(view, k).into_iter().zip([main, other]) {
        arms::place(&mut arm, to, |left| {
            if HELD.own(view) & 4 == 0 {
                return glove::fist(left);
            }
            view.call(&k.glove_mesh, &[left.to_variant()])
                .try_to::<Gd<Mesh>>()
                .ok()
        });
        arms::show(&arm, shown);
    }
}

fn apply(view: &mut Gd<Node3D>, k: &HeldNames) {
    let Some(mut grip) = held::<Node3D>(view, &k.grip) else {
        return;
    };
    if read::<StringName>(view, &k.weapon_id).is_empty() {
        return;
    }
    let row = row_of(view, k);
    let pose = pose_of(view, k);
    let at = if HELD.own(view) & GRIP != 0 {
        view.call(&k.grip_transform, &[])
            .try_to()
            .unwrap_or_default()
    } else {
        grip_of(view, k, &row, &pose)
    };
    grip.set_transform(at);
    let stowed = pose.holstered >= STOWED;
    grip.set_visible(!stowed);

    let cord = row
        .get("string")
        .and_then(|v| Cord::from_row(&any_dict::element(&v)));
    let string = cord.as_ref().map(|c| c.point(pose.string_pull));
    if let (Some(cord), Some(nock)) = (&cord, string) {
        if let Some(mut skeleton) = held::<Skeleton3D>(view, &k.skel) {
            cord.bend(&mut skeleton, pose.string_pull);
        }
        for (half, tip) in [&k.string_a, &k.string_b]
            .into_iter()
            .zip(cord.tips(pose.string_pull))
        {
            if let Some(mut half) = held::<Node3D>(view, half) {
                half.set_transform(line(tip, nock));
            }
        }
        if row.contains_key("projectile")
            && let Some(mut missile) = held::<Node3D>(view, &k.missile)
        {
            missile.set_visible(pose.nock);
            missile.set_transform(missile_at(&row, nock));
        }
    }

    if read::<bool>(view, &k.hand_mounted) {
        // A figure's own arm holds it: the built arm parts (unit-length limbs) must not show.
        hide_limbs(view, k);
    } else if read::<bool>(view, &k.shared_arms) {
        step_shared(view, k, stowed);
    } else {
        place_limbs(view, k, &row, at, &pose, string, stowed);
    }
}

fn step(view: &mut Gd<Node3D>, k: &HeldNames, dt: f64) {
    step_anim(view, k, dt);
    write(view, &k.dt, dt);
    apply(view, k);
}

/// A drawn frame of `view`: its own `step` when its class has one.
pub(super) fn frame(mut view: Gd<Node3D>, dt: f64) {
    KEYS.with(|k| {
        if HELD.own(&view) & STEP != 0 {
            view.call(&k.step, &[dt.to_variant()]);
        } else {
            step(&mut view, k, dt);
        }
    });
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMedievalHeld {}

#[godot_api]
impl GSSimMedievalHeld {
    #[func]
    fn glove_fist(left: bool) -> Option<Gd<Mesh>> {
        glove::fist(left)
    }

    #[func]
    fn impact_burst(
        parent: Gd<Node>,
        point: Vector3,
        normal: Vector3,
        surface: StringName,
    ) -> Gd<godot::classes::CpuParticles3D> {
        events::burst(parent, point, normal, surface)
    }

    #[func]
    fn stream_for(
        cue: StringName,
        weapon_id: StringName,
    ) -> Option<Gd<godot::classes::AudioStream>> {
        events::stream(&cue, &weapon_id)
    }

    #[func]
    fn loosed(&self, charge: f64, mut view: Gd<Node3D>) {
        if HELD.own(&view) & 8 != 0 {
            view.call("_on_loosed", &vslice![charge]);
        } else {
            events::loosed(view, charge);
        }
    }

    #[func]
    fn cue(&self, cue: StringName, mut view: Gd<Node3D>) {
        if HELD.own(&view) & 16 != 0 {
            view.call("_on_cue", &vslice![cue]);
        } else {
            events::cue(view, cue);
        }
    }

    /// Advances the animation by `dt` seconds and lays every part out.
    #[func]
    fn step(mut view: Gd<Node3D>, dt: f64) {
        crate::calls::hit("GSSimMedievalHeld.step");
        KEYS.with(|k| step(&mut view, k, dt));
    }

    /// Lays every part out for the current animation state.
    #[func]
    fn apply(mut view: Gd<Node3D>) {
        crate::calls::hit("GSSimMedievalHeld.apply");
        KEYS.with(|k| apply(&mut view, k));
    }

    /// The stock grip, for a class whose own `grip_transform` starts from it.
    #[func]
    fn grip_transform(view: Gd<Node3D>) -> Transform3D {
        crate::calls::hit("GSSimMedievalHeld.grip_transform");
        KEYS.with(|k| grip_of(&view, k, &row_of(&view, k), &pose_of(&view, k)))
    }
}
