//! The fore-end and the support arm, including the hand leaving the gun during a change of weapon.
use super::lower::{set, vec};
use super::*;
use crate::figure::GSSimFigurePose;
use crate::figure_rig as rig;
use crate::stock::Stock;
use crate::support_hand::{self as hand, GSSimSupportHand};
use godot::classes::Skeleton3D;

static SUPPORT: Stock = Stock::new(
    "gs_humanoid_figure_support.gd",
    &["_apply_support", "_support_target", "_handed"],
);
static WRAP: Stock = Stock::new("gs_humanoid_support_wrap.gd", &["tell"]);

pub(super) fn wrap(k: &Kit, f: &Script, skeleton: &Gd<Skeleton3D>) {
    let Some(wrap) = part(f, &"_wrap".into()) else {
        return;
    };
    if WRAP.own(&wrap) == 0
        && field::<i64>(&wrap, &"_for".into()) == Some(skeleton.instance_id().to_i64())
    {
        return;
    }
    call(
        &wrap,
        &"tell".into(),
        &[
            f.get("_hold_n"),
            skeleton.to_variant(),
            f.get("_model"),
            f.get(&k.b._anim),
            StringName::from("ual_idle").to_variant(),
        ],
    );
}

pub(super) fn bones(k: &Kit, f: &Script) -> (PackedInt32Array, PackedInt32Array) {
    let clip = f.get(&k.b.clip);
    let packed: PackedInt32Array = field::<AnyDictionary>(f, &"_support_packed".into())
        .and_then(|all| all.get(&clip))
        .unwrap_or_else(|| call(f, &"_support_packed_for".into(), &[clip]))
        .try_to()
        .unwrap_or_default();
    let Some(&first) = packed.as_slice().first() else {
        return (packed, PackedInt32Array::new());
    };
    let key = first.to_variant();
    let chain = field::<AnyDictionary>(f, &"_support_chains".into())
        .and_then(|all| all.get(&key))
        .unwrap_or_else(|| call(f, &"_support_chain_from".into(), &[key]))
        .try_to()
        .unwrap_or_default();
    (packed, chain)
}

fn free(
    carry: &Script,
    skeleton: &Gd<Skeleton3D>,
    space: Transform3D,
    size: f64,
    swap: f64,
) -> Vector3 {
    let chest = field::<i32>(carry, &"_chest".into()).unwrap_or(-1);
    if chest < 0
        || field::<i64>(carry, &"_skeleton_id".into()) != Some(skeleton.instance_id().to_i64())
    {
        return rig::NONE;
    }
    let at = space * skeleton.get_bone_global_pose(chest);
    let hang = space.affine_inverse() * (at.origin + Vector3::new(-0.2, -0.44, 0.02) * size as f32);
    let last = vec(carry, &"_last_grip".into());
    if last.is_finite() {
        last.lerp(hang, ((swap - 0.3) / 0.7).clamp(0.0, 1.0) as f32)
    } else {
        hang
    }
}

fn fresh(k: &Kit, f: &Script) -> bool {
    let slot = field::<i32>(f, &k.b._step_slot).unwrap_or(-1);
    if slot < 0 {
        return !yes(f, &"_grip_stale".into()) && real(f, &"_grip_age".into()) <= 3.0;
    }
    field::<Gd<GSSimFigureSteps>>(f, &"_step_native".into())
        .is_some_and(|mut steps| steps.bind_mut().grip_fresh(slot))
}

pub(super) fn support(k: &Kit, f: &Script, regrip: Option<f64>) -> bool {
    if SUPPORT.own(f) != 0 {
        if let Some(blend) = regrip {
            set(f, &"_regrip_blend".into(), blend)
        }
        call(f, &k.n._apply_support, &[]);
        if regrip.is_some() {
            set(f, &"_regrip_blend".into(), 1.0)
        }
        return true;
    }
    let b = &k.b;
    if yes(f, &b.downed) {
        return false;
    }
    let Some(mut skeleton) = field::<Gd<Skeleton3D>>(f, &b._skeleton) else {
        return false;
    };
    let Some(mut pose) = field::<Gd<GSSimFigurePose>>(f, &"_pose_n".into()) else {
        return false;
    };
    let Some(mut hand) = field::<Gd<GSSimSupportHand>>(f, &"_hold_n".into()) else {
        return false;
    };
    let Some(carry) = part(f, &b.carry) else {
        return false;
    };
    let style = part(&carry, &b.style);
    let two = style.as_ref().is_some_and(|s| yes(s, &b.two_handed));
    let short = style
        .as_ref()
        .is_some_and(|s| vec(s, &"support".into()).length() < 0.15);
    let grip = vec(&carry, &b.support_grip);
    let given = vec(f, &b.support_point);
    let swap = real(&carry, &b.swap);
    let reload = real(&carry, &"reload".into());
    let carry_weight = real(&carry, &b.weight);
    let free_weight = if two && yes(&carry, &b.explicit) && swap > 0.0 {
        carry_weight
    } else {
        0.0
    };
    let leaving = swap >= 0.3 && free_weight > 0.0;
    let handed = given.is_finite() && !leaving && fresh(k, f);
    let support_weight = real(f, &"_support_weight".into());
    let share = if two {
        support_weight.clamp(0.0, 1.0) * carry_weight.clamp(0.0, 1.0) * (1.0 - swap.clamp(0.0, 1.0))
    } else {
        0.0
    };
    let reach = share
        * if handed {
            1.0
        } else {
            1.0 - reload.clamp(0.0, 1.0)
        };
    if regrip.is_some() && (reach <= 0.0 || !(given.is_finite() || grip.is_finite())) {
        return false;
    }
    let space = pose::space(f);
    let size = real(f, &b.height) / 1.8;
    let mut weight = support_weight.max(free_weight) * regrip.unwrap_or(1.0);
    let mut point = rig::NONE;
    if weight > 0.0
        && two
        && reload <= 0.0
        && !leaving
        && let Some(node) = field::<Gd<Node3D>>(f, &b.support_node)
        && let Some((end, bone)) = crate::figure_held::fore_end(
            node.instance_id(),
            vec(f, &b.support_node_offset),
            &skeleton,
        )
    {
        point = bone.map_or(end, |bone| skeleton.get_bone_global_pose(bone) * end);
    }
    let on_node = point.is_finite();
    if weight > 0.0 && !on_node {
        point = if leaving {
            free(&carry, &skeleton, space, size, swap)
        } else if handed {
            let local = vec(f, &b._support_local);
            if local.is_finite() {
                local
            } else if skeleton.is_inside_tree() {
                skeleton.get_global_transform().affine_inverse() * given
            } else {
                grip
            }
        } else {
            grip
        };
        if point.is_finite() && swap < 0.3 {
            set(&carry, &"_last_grip".into(), point)
        }
    }
    if !point.is_finite() && !handed && free_weight > 0.0 {
        weight = free_weight;
        point = free(&carry, &skeleton, space, size, swap);
    }
    if !point.is_finite() {
        return false;
    }
    let (bones, chain) = bones(k, f);
    if bones.is_empty() {
        return false;
    }
    let pole = space.basis.inverse() * Vector3::new(-0.5, -1.0, 0.4);
    pose.bind_mut().support(
        Some(skeleton.clone()),
        bones.clone(),
        chain.clone(),
        point,
        pole,
        weight,
    );
    let wrap_weight = if given.is_finite() || (short && grip.is_finite()) {
        share * (1.0 - reload.clamp(0.0, 1.0))
    } else {
        0.0
    };
    set(f, &b._wrap_w, wrap_weight);
    let seat = if given.is_finite() || short {
        share
    } else {
        0.0
    };
    let mut flags = hand::HELD;
    if two && !given.is_finite() {
        flags |= hand::REACH_ON_GRIP | hand::SEAT_ON_GRIP
    }
    let mut row = [0.0; hand::VALUES];
    if reach > 0.0 || seat > 0.0 || wrap_weight > 0.0 {
        if handed || on_node || leaving {
            rig::put(&mut row, 0, point)
        } else {
            flags |= hand::AT_GRIP
        }
        rig::put(&mut row, 3, pole);
        rig::put(
            &mut row,
            6,
            skeleton.get_global_basis().inverse() * Vector3::UP,
        );
    }
    row[9] = reach;
    row[10] = wrap_weight;
    row[11] = seat;
    row[12] = flags as f64;
    if wrap_weight > 0.0 {
        wrap(k, f, &skeleton)
    }
    hand.bind_mut().run_swung(
        &mut skeleton,
        bones.as_slice(),
        chain.as_slice(),
        &row,
        grip,
    );
    true
}
