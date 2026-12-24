//! Procedural creature poses: what a body does for each action, as joint turns.
//!
//! [`beast`] is zz-historical-monsters' `zhm_pose.gd` (degrees in the model's axes, on a
//! skeleton), [`bug`] is npc-bugged-up's `bug_view.gd` (radians, on a tree of pivots). Angles are
//! f64 and round to f32 once, going into a vector, as the scripts do it.

pub mod beast;
pub mod bug;

use gs_sim_math::Vec3;

/// Three f64 angles as the script's Vector3 constructor rounds them.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn turn(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x as f32, y as f32, z as f32)
}
