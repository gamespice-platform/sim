//! Deathrun's server tick: what the course does to everybody ([`watch`]), the ends of everybody's movement
//! tick ([`tick`]), and the stand-ins' driver ([`drive`]).

#[cfg(all(
    feature = "course",
    feature = "motor",
    feature = "rank",
    feature = "present",
    feature = "players",
    feature = "survivors",
    feature = "net_bits",
    feature = "figure"
))]
pub(crate) mod client;
pub(crate) mod draw;
#[cfg(feature = "course")]
mod drive;
#[cfg(feature = "course")]
mod fight;
#[cfg(feature = "net_core")]
mod heard;
#[cfg(all(
    feature = "course",
    feature = "motor",
    feature = "rank",
    feature = "present",
    feature = "players",
    feature = "survivors"
))]
pub(crate) mod hud;
#[cfg(all(
    feature = "course",
    feature = "motor",
    feature = "rank",
    feature = "present",
    feature = "players",
    feature = "survivors",
    feature = "net_bits",
    feature = "figure"
))]
mod input;
#[cfg(all(
    feature = "motor",
    feature = "net_bits",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) mod net;
#[cfg(all(
    feature = "course",
    feature = "killview",
    feature = "events",
    feature = "weapon",
    feature = "net_bits",
    feature = "motor",
    feature = "rank",
    feature = "present",
    feature = "players",
    feature = "survivors"
))]
mod player;
#[cfg(all(
    feature = "course",
    feature = "motor",
    feature = "rank",
    feature = "present",
    feature = "players",
    feature = "survivors",
    feature = "net_bits",
    feature = "figure",
    feature = "killview"
))]
mod replay;
#[cfg(feature = "course")]
mod tick;
#[cfg(feature = "course")]
mod watch;
#[cfg(all(
    feature = "course",
    feature = "motor",
    feature = "rank",
    feature = "present",
    feature = "players",
    feature = "survivors"
))]
pub(crate) mod world;

use crate::roster_tick::field;
use godot::prelude::*;
use gs_sim_math::Vec3;

pub(crate) type Obj = Gd<Object>;

/// `GSFpsState._f`'s columns.
pub(crate) const VELOCITY: usize = 3;
pub(crate) const MODE: usize = 9;
pub(crate) const CROUCH: usize = 30;
const COLUMNS: usize = 31;
/// `GSFpsState.is_crouched`.
pub(crate) const CROUCHED: f64 = 0.001;

/// `DrGame.RUNNERS` and `DrGame.ACTIVATORS`.
pub(crate) const RUNNERS: i64 = 1;
pub(crate) const ACTIVATORS: i64 = 2;

/// The names every per-player read here uses.
pub(crate) struct Names {
    pub controller: StringName,
    pub state: StringName,
    pub tunables: StringName,
    pub entity_id: StringName,
    pub at_end: StringName,
    pub wants_use: StringName,
    values: StringName,
    health: StringName,
    alive: StringName,
    watching: StringName,
}

impl Names {
    pub fn new() -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            controller: n("controller"),
            state: n("state"),
            tunables: n("tunables"),
            entity_id: n("entity_id"),
            at_end: n("at_end"),
            wants_use: n("wants_use"),
            values: n("_f"),
            health: n("health"),
            alive: n("alive"),
            watching: n("watching"),
        }
    }

    /// Alive, and in the round rather than watching it.
    pub fn plays(&self, player: &Obj) -> bool {
        !field::<bool>(player, &self.watching).unwrap_or(false)
            && field::<Option<Obj>>(player, &self.health)
                .flatten()
                .is_none_or(|h| field(&h, &self.alive).unwrap_or(true))
    }

    pub fn state(&self, player: &Obj) -> Option<Obj> {
        let controller: Obj = field(player, &self.controller)?;
        field(&controller, &self.state)
    }

    /// The player's movement state as its columns.
    pub fn values(&self, player: &Obj) -> Option<PackedFloat64Array> {
        field::<PackedFloat64Array>(&self.state(player)?, &self.values)
            .filter(|f| f.len() >= COLUMNS)
    }

    pub fn at_end(&self, player: &Obj) -> bool {
        field(player, &self.at_end).unwrap_or(false)
    }

    pub fn entity(&self, player: &Obj) -> i64 {
        field(player, &self.entity_id).unwrap_or(0)
    }
}

/// Three columns as the vector they are kept for.
pub(crate) fn vec_of(f: &[f64]) -> Vec3 {
    Vec3::new(f[0] as f32, f[1] as f32, f[2] as f32)
}

/// The side in `sides` (a player's id to `RUNNERS` or `ACTIVATORS`), 0 for none.
pub(crate) fn side_of(sides: &godot::builtin::AnyDictionary, id: &Variant) -> i64 {
    sides
        .get(id)
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(0)
}
