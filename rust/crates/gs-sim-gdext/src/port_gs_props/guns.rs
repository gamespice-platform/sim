//! `GSPhysGun.hold` and `GSGravGun.carry`: the prop in hand follows the aim, one physics step at a time.

use godot::classes::RigidBody3D;
use godot::prelude::*;

use super::bodies::{Obj, flag};
use crate::game_frame::{num, obj};
use crate::gs_props::{alive, body};

/// Share of a carried prop's spin the gravity gun takes off, a second: a little is kept, or it looks welded to the air.
const SPIN_DAMPING: f64 = 6.0;

/// The body `gun` has in hand. A prop removed while held (an undo, a cleanup) is let go with the gun's own `release`.
fn in_hand(gun: &mut Obj, slot: &str, release: &str) -> Option<Gd<RigidBody3D>> {
    if gun.get(slot).is_nil() {
        return None;
    }
    let found = obj(gun, slot)
        .filter(alive)
        .and_then(|prop| body(&prop))
        .filter(|body| body.is_instance_valid());
    if found.is_none() {
        gun.call(release, &[]);
    }
    found
}

/// The velocity that would take `body` to `reach` metres down the aim.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn wanted(
    gun: &Obj,
    body: &Gd<RigidBody3D>,
    reach: &str,
    from: Vector3,
    direction: Vector3,
) -> Vector3 {
    let goal = from + direction.normalized_or_zero() * num(gun, reach) as f32;
    (goal - body.get_global_position()) * num(gun, "stiffness") as f32
}

/// The spring asks for a speed proportional to the distance: uncapped, a prop swung from sky to feet tunnels the world.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn capped(gun: &Obj, speed: Vector3) -> Vector3 {
    speed.limit_length(Some(num(gun, "max_speed") as f32))
}

#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn share(rate: f64, delta: f64) -> f32 {
    (rate * delta).clamp(0.0, 1.0) as f32
}

/// `GSSimPropGuns`: what the two guns do each step. The scripts' `hold` and `carry` are one call here each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropGuns {}

#[godot_api]
impl GSSimPropGuns {
    #[func]
    fn hold(&self, mut gun: Obj, from: Vector3, direction: Vector3, view: Basis, delta: f64) {
        crate::calls::hit("GSSimPropGuns.hold");
        let Some(mut body) = in_hand(&mut gun, "held", "release") else {
            return;
        };
        let wanted = wanted(&gun, &body, "hold_distance", from, direction);
        let speed = body
            .get_linear_velocity()
            .lerp(wanted, share(num(&gun, "damping"), delta));
        body.set_linear_velocity(capped(&gun, speed));
        // Assigned, not sprung: a held prop that fights back when turned is worse than one that turns.
        if !flag(&gun, "rotating") {
            let turn: Basis = gun.get("hold_rotation").try_to().unwrap_or_default();
            body.set_angular_velocity(Vector3::ZERO);
            body.set_global_basis(view * turn);
        }
    }

    #[func]
    fn carry(&self, mut gun: Obj, from: Vector3, direction: Vector3, delta: f64) {
        crate::calls::hit("GSSimPropGuns.carry");
        let Some(mut body) = in_hand(&mut gun, "carried", "drop") else {
            return;
        };
        let speed = wanted(&gun, &body, "carry_distance", from, direction);
        body.set_linear_velocity(capped(&gun, speed));
        let spin = body
            .get_angular_velocity()
            .lerp(Vector3::ZERO, share(SPIN_DAMPING, delta));
        body.set_angular_velocity(spin);
    }
}
