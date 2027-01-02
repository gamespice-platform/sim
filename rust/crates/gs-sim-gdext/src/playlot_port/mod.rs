//! game-playlot's tick code ported on rust-all.

pub(crate) mod after_move;
mod arena;
mod blasts;
mod brains;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod buttons;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod client;
mod crowd;
mod damage;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod drive;
mod effects;
mod entities;
mod faces;
mod flight;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod frame;
pub(crate) mod game;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch"
))]
pub(crate) mod hands;
mod harm;
mod held;
#[cfg(all(feature = "zones", feature = "ragdoll"))]
mod hooks;
mod hud;
#[cfg(feature = "net_bits")]
pub(crate) mod hulls;
#[cfg(feature = "npc_ai_think")]
mod hunter;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod input;
pub(crate) mod panes;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod picture;
pub(crate) mod players;
mod riders;
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) mod seat;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod selector;
#[cfg(all(
    feature = "net_bits",
    feature = "rank",
    feature = "players",
    feature = "motor",
    feature = "timer",
    feature = "npc_ai_world",
    feature = "npc_ai_senses",
    feature = "npc_ai_think",
    feature = "npc_director",
    feature = "crowd",
    feature = "senses"
))]
mod server;
mod shots;
mod soldier;
mod tick;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "net_pull_batch",
    feature = "net_bits",
    feature = "figure"
))]
mod view;
mod walk_anim;
mod world_nodes;
mod wrist;
mod zones;

use godot::builtin::AnyDictionary;
use godot::prelude::*;

/// The live object in `value`.
pub(crate) fn object(value: &Variant) -> Option<Gd<Object>> {
    value
        .try_to::<Gd<Object>>()
        .ok()
        .filter(Gd::is_instance_valid)
}

/// A number held as a float or an int.
#[allow(clippy::cast_precision_loss)] // what `float(int)` does
fn number(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|n| n as f64))
}

/// The object held in property `name` of `object`.
fn child(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    object(&of.get(name))
}

/// A player's movement state, `controller.state`.
fn state_of(player: &Gd<Object>) -> Option<Gd<Object>> {
    child(&child(player, "controller")?, "state")
}

fn vector(of: &Gd<Object>, name: &str) -> Vector3 {
    of.get(name).try_to::<Vector3>().unwrap_or(Vector3::ZERO)
}

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

/// The rows of a table as they stand, so calls that change the table do not move under the walk.
fn rows(table: &AnyDictionary) -> Vec<(Variant, Variant)> {
    table.iter_shared().collect()
}
