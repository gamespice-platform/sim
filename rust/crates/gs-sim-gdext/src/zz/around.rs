//! `GSSimZzAround`: which survivors stand in a puddle or a blast, and who is on a projectile's path.

use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::zz_survivor::{is_alive, motor_state, object, read};

/// Height (m) of a survivor's middle over the feet.
const MIDDLE: f32 = 0.9;

fn feet(player: &Gd<Object>) -> Option<Vector3> {
    let state = motor_state(&object(player.get("controller"))?)?;
    Some(crate::fps_state::value(&state, "position"))
}

/// In play: living, and not only watching.
fn plays(player: &Gd<Object>) -> bool {
    is_alive(player) && !read::<bool>(player, "watching")
}

/// Metres from `point` to the nearest point of the segment.
fn off_segment(point: Vector3, from: Vector3, to: Vector3) -> f32 {
    let along = to - from;
    let length = along.length_squared();
    let share = if length < 1.0e-12 {
        0.0
    } else {
        ((point - from).dot(along) / length).clamp(0.0, 1.0)
    };
    point.distance_to(from + along * share)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzAround {}

#[godot_api]
impl GSSimZzAround {
    /// The survivors of [param players] in play within [param radius] of [param at] on the flat and [param vertical] up
    /// or down, in the roster's order.
    #[func]
    pub(super) fn within(
        &self,
        players: AnyArray,
        at: Vector3,
        radius: f64,
        vertical: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzAround.within");
        let mut found = VarArray::new();
        for player in players.iter_shared().filter_map(object) {
            let Some(feet) = feet(&player) else { continue };
            let off = feet - at;
            if f64::from(off.y.abs()) <= vertical
                && f64::from(Vector2::new(off.x, off.z).length()) <= radius
                && plays(&player)
            {
                found.push(&player.to_variant());
            }
        }
        found
    }

    /// The first survivor of [param players] in play whose middle is within [param radius] of the segment, or empty.
    #[func]
    fn near_segment(
        &self,
        players: AnyArray,
        from: Vector3,
        to: Vector3,
        radius: f64,
    ) -> StringName {
        crate::calls::hit("GSSimZzAround.near_segment");
        players
            .iter_shared()
            .filter_map(object)
            .find(|player| {
                feet(player).is_some_and(|feet| {
                    let middle = feet + Vector3::new(0.0, MIDDLE, 0.0);
                    f64::from(off_segment(middle, from, to)) <= radius
                }) && plays(player)
            })
            .map(|player| read(&player, "player_id"))
            .unwrap_or_default()
    }
}
