//! The ease out of a stride-clip cut ([`crate::figure_frame`] and the staged clips). The figure's `GSHumanoidBlend` keeps the
//! state.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_math::Quat;

use crate::figure::{Blend, v3};

fn quat(q: Quaternion) -> Quat {
    [q.x, q.y, q.z, q.w]
}

/// Remembers the pose on screen now for [param bones] (name to index), the hips and [param extra], to ease from.
pub(crate) fn begin(
    mut blend: Gd<Object>,
    skeleton: &Gd<Skeleton3D>,
    bones: &AnyDictionary,
    extra: &str,
    seconds: f64,
) {
    let turns = blend.get("rotations").try_to::<VarDictionary>();
    let spots = blend.get("positions").try_to::<VarDictionary>();
    let (Ok(mut rotations), Ok(mut positions)) = (turns, spots) else {
        return;
    };
    rotations.clear();
    for bone in bones.values_array().iter_shared() {
        if let Ok(bone) = bone.try_to::<i32>() {
            let turn = skeleton.get_bone_pose_rotation(bone);
            rotations.set(&bone.to_variant(), &turn.to_variant());
        }
    }
    for name in ["Body", "Hips", extra] {
        let bone = skeleton.find_bone(name);
        if bone >= 0 {
            let key = bone.to_variant();
            rotations.set(&key, &skeleton.get_bone_pose_rotation(bone).to_variant());
            positions.set(&key, &skeleton.get_bone_pose_position(bone).to_variant());
        }
    }
    let seconds = seconds.max(0.01);
    blend.set("seconds", &seconds.to_variant());
    blend.set("left", &seconds.to_variant());
}

/// Steps [param blend] by [param delta] and returns what to write over the pose, `None` once it is over.
pub(crate) fn step(mut blend: Gd<Object>, delta: f64) -> Option<Blend> {
    let left = blend.get("left").try_to::<f64>().ok()?;
    if left <= 0.0 {
        return None;
    }
    let seconds = blend.get("seconds").try_to::<f64>().ok()?;
    let mut rotations = blend.get("rotations").try_to::<AnyDictionary>().ok()?;
    let mut positions = blend.get("positions").try_to::<AnyDictionary>().ok()?;
    let left = (left - delta).max(0.0);
    blend.set("left", &left.to_variant());
    let rots = rotations
        .iter_shared()
        .filter_map(|(k, v)| Some((k.try_to::<i32>().ok()?, quat(v.try_to().ok()?))))
        .collect();
    let spots = positions
        .iter_shared()
        .filter_map(|(k, v)| Some((k.try_to::<i32>().ok()?, v3(v.try_to().ok()?))))
        .collect();
    if left <= 0.0 {
        rotations.clear();
        positions.clear();
    }
    Some(Blend {
        rots,
        spots,
        weight: (1.0 - left / seconds) as f32,
    })
}
