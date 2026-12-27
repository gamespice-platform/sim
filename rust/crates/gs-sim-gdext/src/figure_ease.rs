//! `GSHumanoidBlend.step` for a figure stepped whole ([`crate::figure_frame`]): the ease out of a clip cut. The script
//! object keeps the state, so a figure may pass between the two mid-ease.

use godot::prelude::*;
use gs_sim_math::Quat;

use crate::figure::{Blend, v3};

fn quat(q: Quaternion) -> Quat {
    [q.x, q.y, q.z, q.w]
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
