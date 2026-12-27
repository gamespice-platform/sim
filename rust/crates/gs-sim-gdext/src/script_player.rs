//! One Fatal Contact player read off their script objects: for the tick systems whose resident row is missing or out of
//! date (just joined, just moved by a rule).

use crate::roster_tick::field;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

/// The script names read here, made once.
pub(crate) struct ScriptPlayers {
    health: StringName,
    alive: StringName,
    team: StringName,
    controller: StringName,
    state: StringName,
    position: StringName,
    velocity: StringName,
    crouch_fraction: StringName,
    global_position: StringName,
}

impl Default for ScriptPlayers {
    fn default() -> Self {
        Self {
            health: "health".into(),
            alive: "alive".into(),
            team: "team".into(),
            controller: "controller".into(),
            state: "state".into(),
            position: "position".into(),
            velocity: "velocity".into(),
            crouch_fraction: "crouch_fraction".into(),
            global_position: "global_position".into(),
        }
    }
}

/// What a tick system reads of a player.
pub(crate) struct ScriptPlayer {
    pub alive: bool,
    pub team: i64,
    /// The motor state's own.
    pub feet: Vector3,
    pub velocity: Vector3,
    pub crouch: f64,
}

impl ScriptPlayers {
    /// Player `id` of `players`; None when they are not there or have no controller.
    pub(crate) fn read(&self, players: &AnyDictionary, id: i64) -> Option<ScriptPlayer> {
        let player = object(players, id)?;
        let health: Gd<Object> = field(&player, &self.health)?;
        let state = self.state_of(&player)?;
        Some(ScriptPlayer {
            alive: field(&health, &self.alive)?,
            team: field(&player, &self.team)?,
            feet: field(&state, &self.position)?,
            velocity: field(&state, &self.velocity)?,
            crouch: field(&state, &self.crouch_fraction)?,
        })
    }

    /// Where player `id`'s node stands and their crouch fraction, 0 without a controller.
    pub(crate) fn stand(&self, players: &AnyDictionary, id: i64) -> Option<(Vector3, f64)> {
        let player = object(players, id)?;
        let crouch = self
            .state_of(&player)
            .and_then(|s| field(&s, &self.crouch_fraction));
        Some((
            field(&player, &self.global_position)?,
            crouch.unwrap_or(0.0),
        ))
    }

    fn state_of(&self, player: &Gd<Object>) -> Option<Gd<Object>> {
        let controller: Gd<Object> = field(player, &self.controller)?;
        field(&controller, &self.state)
    }
}

fn object(players: &AnyDictionary, id: i64) -> Option<Gd<Object>> {
    players.get(id)?.try_to().ok()
}

/// The int keys of `players`, in their order.
pub(crate) fn ids(players: &AnyDictionary) -> impl Iterator<Item = i64> + '_ {
    players
        .iter_shared()
        .filter_map(|(id, _)| id.try_to::<i64>().ok())
}
