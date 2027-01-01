//! What Zombie Zone's survivors (`zz_player_state.gd`) say about themselves, read from their properties: the rules
//! `is_up`, `is_alive` and `is_pinned` without a script call each.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

/// `ZzPlayer.Life.UP`.
const UP: i64 = 0;
/// `ZzPlayer.Life.DEAD`.
pub const DEAD: i64 = 2;

/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;
/// Eye heights of `ZzPlayer`: on the floor, standing, crouched.
const EYE_DOWN: f32 = 0.45;
const EYE_UP: f64 = 1.6256;
const EYE_CROUCHED: f64 = 1.372 - 0.15;

pub fn object(of: Variant) -> Option<Gd<Object>> {
    of.try_to().ok()
}

pub fn read<T: FromGodot + Default>(of: &Gd<Object>, name: &str) -> T {
    of.get(name).try_to_relaxed().unwrap_or_default()
}

/// A survivor without health yet counts as alive.
fn has_health(player: &Gd<Object>) -> bool {
    object(player.get("health")).is_none_or(|health| read::<bool>(&health, "alive"))
}

pub fn is_up(player: &Gd<Object>) -> bool {
    read::<i64>(player, "life") == UP && has_health(player)
}

pub fn is_alive(player: &Gd<Object>) -> bool {
    read::<i64>(player, "life") != DEAD && has_health(player)
}

pub fn is_pinned(player: &Gd<Object>) -> bool {
    read::<i64>(player, "pinned_by") != 0
}

/// Up, not held, and its hands free.
pub fn is_free(player: &Gd<Object>) -> bool {
    is_up(player) && !is_pinned(player) && player.get("using").to_string().is_empty()
}

/// The motor's state (`GSFpsState`) of a survivor's controller.
pub fn motor_state(controller: &Gd<Object>) -> Option<Gd<Object>> {
    object(controller.get("state"))
}

/// What the bots remember of `player`.
pub fn memory(player: &Gd<Object>, memories: &AnyDictionary) -> Option<VarDictionary> {
    memories
        .get(&player.get("player_id"))
        .and_then(|memory| memory.try_to().ok())
}

/// A survivor's feet and eyes (`ZzPlayer.feet`, `ZzPlayer.eye_position`).
pub fn stand(player: &Gd<Object>) -> Option<(Vector3, Vector3)> {
    let state = motor_state(&object(player.get("controller"))?)?;
    let feet: Vector3 = crate::fps_state::value(&state, "position");
    let up = if read::<i64>(player, "life") == DOWN {
        EYE_DOWN
    } else {
        let crouch: f64 = crate::fps_state::value(&state, "crouch_fraction");
        (EYE_UP + (EYE_CROUCHED - EYE_UP) * crouch) as f32
    };
    Some((feet, feet + Vector3::new(0.0, up, 0.0)))
}

/// Where a survivor looks (`ZzPlayer.aim_direction`).
pub fn aim(player: &Gd<Object>) -> Option<Vector3> {
    let state = motor_state(&object(player.get("controller"))?)?;
    let angle = |name| read::<f64>(&state, name).to_radians() as f32;
    let turned = Vector3::new(angle("pitch"), angle("yaw"), 0.0);
    Some(-Basis::from_euler(EulerOrder::YXZ, turned).col_c())
}

/// Where a survivor stands (`ZzPlayer.feet`): the motor's place, the body's own before it has a controller.
pub fn feet(player: &Gd<Object>) -> Vector3 {
    let state = object(player.get("controller")).and_then(|c| motor_state(&c));
    state.map_or_else(
        || read(player, "global_position"),
        |state| crate::fps_state::value(&state, "position"),
    )
}

pub fn is_down(player: &Gd<Object>) -> bool {
    read::<i64>(player, "life") == DOWN
}

/// `ZzPlayer.can_act`.
pub fn can_act(player: &Gd<Object>) -> bool {
    is_up(player) && !is_pinned(player) && !read::<bool>(player, "watching")
}

/// Health without the borrowed part (`ZzPlayer.real_health`).
pub fn real_health(player: &Gd<Object>) -> f64 {
    let held = object(player.get("health")).map_or(0.0, |h| read::<f64>(&h, "health"));
    (held - read::<f64>(player, "temp_health")).max(0.0)
}

/// `ZzPlayer.health_fraction`: 0 to 1 of the maximum.
pub fn health_fraction(player: &Gd<Object>) -> f64 {
    object(player.get("health")).map_or(0.0, |h| {
        (read::<f64>(&h, "health") / read::<f64>(&h, "max_health").max(1.0)).clamp(0.0, 1.0)
    })
}

/// `GSFpsState.horizontal_speed`.
pub fn speed(state: &Gd<Object>) -> f64 {
    let all: PackedFloat64Array = read(state, "_f");
    let along = |at: usize| all.get(at).unwrap_or_default() as f32;
    f64::from(Vector2::new(along(3), along(5)).length())
}

/// `GSFpsState.is_sliding`.
pub fn is_sliding(state: &Gd<Object>) -> bool {
    let all: PackedFloat64Array = read(state, "_f");
    all.get(17).unwrap_or_default() >= 0.0
}
