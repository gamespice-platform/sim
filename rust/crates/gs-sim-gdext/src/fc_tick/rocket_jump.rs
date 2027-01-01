//! The Rocketjump warhead's blast on its own shooter: the self-damage of its own and the throw. The launch's maths is
//! arena-weapons' (`port_arena_weapons/rocket_jump.rs`).

use godot::builtin::math::ApproxEq;
use godot::prelude::*;

use super::{as_object, float, int, object, vec3, who};
use crate::port_arena_weapons::rocket_jump::{Thrown, is_rocketjump, launched};
use crate::stock::Stock;

/// Where a body's middle is, as a share of the eye height above the feet: what the blast pushes on.
const BODY_CENTRE: f64 = 0.5;
/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
/// A damage type's scaled copy, kept on it with its scale: made again when the cvar changed.
const COPY: &str = "fc_self_scaled";
const SCALE: &str = "fc_self_scaled_by";

static BUILD: Stock = Stock::new("fc_player_build.gd", &["eye_height"]);
static CONTROLLER: Stock = Stock::new(
    "gs_fps_controller_signals.gd",
    &["apply_external_velocity"],
);

/// What the blast of `def` hurts its shooter with: `base` with its self-damage scaled by
/// `sv_rocket_jump_self_damage_scale`. None leaves the blast its usual type.
pub(super) fn own_type(def: &Gd<Object>, rules: &Gd<Object>, base: &Variant) -> Option<Variant> {
    if !is_rocketjump(def) {
        return None;
    }
    let Some(mut base) = as_object(base) else {
        return Some(Variant::nil());
    };
    let scale = float(&rules.get("jump_self_damage_scale"));
    if base.has_meta(COPY) && float(&base.get_meta(SCALE)) == scale {
        return Some(base.get_meta(COPY));
    }
    let mut copy = as_object(&base.call("duplicate", &[]))?;
    copy.remove_meta(COPY);
    copy.remove_meta(SCALE);
    let own = float(&base.get("self_scale")) * scale;
    copy.set("self_scale", &own.to_variant());
    let copy = copy.to_variant();
    base.set_meta(COPY, &copy);
    base.set_meta(SCALE, &scale.to_variant());
    Some(copy)
}

/// The world direction `controller`'s last command asked to move in, not normalised.
fn move_direction(controller: &Gd<Object>, state: &Gd<Object>) -> Vector3 {
    let Some(command) = object(controller, "current_command") else {
        return Vector3::ZERO;
    };
    let asked = command.get("move").try_to::<Vector2>().unwrap_or_default();
    let yaw = float(&state.get("yaw")).to_radians();
    let forward = Vector3::new(-yaw.sin() as f32, 0.0, -yaw.cos() as f32);
    forward.cross(Vector3::UP) * asked.x + forward * asked.y
}

/// Throws `player` off their own blast at `at`, before their next motor step. Returns whether it pushed.
pub(super) fn throw(
    player: &Gd<Object>,
    def: &Gd<Object>,
    rules: &Gd<Object>,
    at: Vector3,
) -> Option<bool> {
    let mut controller = object(player, "controller")?;
    let state = object(&controller, "state")?;
    let eye = if BUILD.extends(player) && BUILD.own(player) == 0 {
        who::eye_height()
    } else {
        float(&player.clone().call("eye_height", &[]))
    };
    let velocity = vec3(&state.get("velocity"));
    let body = Thrown {
        velocity,
        center: vec3(&state.get("position")) + Vector3::UP * (eye * BODY_CENTRE) as f32,
        on_floor: int(&state.get("mode")) == GROUND,
        move_dir: move_direction(&controller, &state),
    };
    let after = launched(def, rules, &body, at)?;
    if after.approx_eq(&velocity) {
        return Some(false);
    }
    let push = after - velocity;
    thrown(&mut controller, push);
    Some(true)
}

/// `GSFpsController.apply_external_velocity`: `push` waits for the controller's next tick. A controller with its own is asked.
pub(super) fn thrown(controller: &mut Gd<Object>, push: Vector3) {
    if CONTROLLER.extends(controller) && CONTROLLER.own(controller) == 0 {
        let sum = vec3(&controller.get("_external_velocity")) + push;
        controller.set("_external_velocity", &sum.to_variant());
    } else {
        controller.call("apply_external_velocity", vslice![push]);
    }
}
