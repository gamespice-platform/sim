//! Fatal Contact's tick and frame code: each call walks what a script walked. A game's override hooks and rules are
//! still asked, by their own method names.

mod awards;
mod bot_beat;
mod bot_build;
mod bot_commands;
mod bot_probe;
mod bot_refresh;
pub(crate) mod bot_world;
mod bots;
mod client_bits;
mod drops;
mod follow;
mod game;
mod glow;
mod hulls;
mod killview;
mod late;
mod net;
mod players_call;
mod rides;
mod roles;
mod side_bits;
mod vehicle_view;
mod vehicles;
mod view;
mod world;
mod world_bits;
mod world_pass;

use godot::prelude::*;

/// The object in property `name`, `None` when unset or freed.
pub(super) fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// The object a variant holds, if any.
pub(super) fn as_object(value: &Variant) -> Option<Gd<Object>> {
    value.try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// `of.a.b...` as an object.
pub(super) fn path(of: &Gd<Object>, names: &[&str]) -> Option<Gd<Object>> {
    let mut at = of.clone();
    for name in names {
        at = object(&at, name)?;
    }
    Some(at)
}

pub(super) fn int(value: &Variant) -> i64 {
    value.try_to::<i64>().unwrap_or(0)
}

pub(super) fn float(value: &Variant) -> f64 {
    value.try_to::<f64>().unwrap_or_else(|_| int(value) as f64)
}

pub(super) fn vec3(value: &Variant) -> Vector3 {
    value.try_to::<Vector3>().unwrap_or(Vector3::ZERO)
}

/// The player `id` of a game's `_players`.
pub(super) fn player(players: &Variant, id: i64) -> Option<Gd<Object>> {
    as_object(&players.call("get", &[id.to_variant()]))
}

/// `player.health.alive`.
pub(super) fn alive(player: &Gd<Object>) -> bool {
    object(player, "health").is_some_and(|health| health.get("alive").booleanize())
}
