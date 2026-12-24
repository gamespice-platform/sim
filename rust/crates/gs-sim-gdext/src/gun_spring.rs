//! `GSSimGunSpring`: the spring that holds a gun off a wall (fc-weapons' `AwWallSlam`) and the move it gives the
//! drawn gun, one call each. It keeps nothing: the script's fields go in and come back as one row.

use godot::prelude::*;
use gs_sim_arms::wall_spring::{Give, Push, Spring};

use crate::world_hold::{gt, v3, xf};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGunSpring {}

#[godot_api]
impl GSSimGunSpring {
    /// One frame: `aim_at`, `set_lean` and `step` on [param state] (15 floats, `Spring`'s order), returned in the same
    /// order. [param hit] is `GSSimGunWall.probe`'s row and [param numbers] `Push`'s; empty when a row is short.
    #[func]
    fn settle(
        state: PackedFloat64Array,
        hit: PackedFloat64Array,
        eye: Transform3D,
        to_muzzle: Vector3,
        numbers: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimGunSpring.settle");
        let (Some(mut spring), Some(push), Ok(hit)) = (
            Spring::read(state.as_slice()),
            Push::read(numbers.as_slice()),
            hit.as_slice().try_into(),
        ) else {
            return PackedFloat64Array::new();
        };
        spring.settle(hit, &xf(eye), v3(to_muzzle), &push);
        PackedFloat64Array::from(spring.write())
    }

    /// The drawn gun's transform with the spring's `offset` on it, turned about [param grip]. [param numbers] is
    /// `Give`'s: retract, tilt, push, nudge, guard, impulse, lens share.
    #[func]
    fn carry(
        state: PackedFloat64Array,
        numbers: PackedFloat64Array,
        animated: Transform3D,
        grip: Vector3,
    ) -> Transform3D {
        crate::calls::hit("GSSimGunSpring.carry");
        let (Some(spring), Some(give)) = (
            Spring::read(state.as_slice()),
            Give::read(numbers.as_slice()),
        ) else {
            return animated;
        };
        gt(spring.carry(&give, &xf(animated), v3(grip)))
    }
}
