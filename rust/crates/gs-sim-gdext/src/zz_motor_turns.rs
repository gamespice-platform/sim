//! `GSSimZzMotorTurns`: which of Zombie Zone's stand-ins run their motor this tick, and which are far from anyone
//! watching. One call answers for the whole team; it reads the survivors, their commands and motor states itself.

use crate::zz_survivor::{is_alive, is_free, memory, motor_state, object, read};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_survivors::{Turns, Vec3, sleeps};
use std::collections::HashMap;

/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
/// Cooldowns that keep a motor awake while they run.
const COOLDOWNS: [&str; 4] = [
    "slide_cooldown_left",
    "launch_cooldown_left",
    "dash_cooldown_left",
    "wall_run_cooldown_left",
];

/// The tick's settings: `ZzConfig.bot_motor_stride_far` and the people it is measured from.
struct Watched<'a> {
    memories: &'a AnyDictionary,
    humans: Vec<Vec3>,
    tick: i64,
    stride: f64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzMotorTurns {
    turns: Turns,
    /// Stand-in -> its seat, for a team of `seated` survivors.
    seats: HashMap<i64, i64>,
    seated: usize,
}

fn feet(player: &Gd<Object>) -> Option<Vec3> {
    let state = motor_state(&object(player.get("controller"))?)?;
    let at: Vector3 = crate::fps_state::value(&state, "position");
    Some(Vec3::new(at.x, at.y, at.z))
}

fn humans<'a>(players: impl Iterator<Item = &'a Gd<Object>>) -> Vec<Vec3> {
    players
        .filter(|player| !read::<bool>(player, "is_bot") && is_alive(player))
        .filter_map(feet)
        .collect()
}

/// The last look found nothing in sight and no zombie close (`calm_until` in the bots' memory).
fn is_calm(player: &Gd<Object>, memories: &AnyDictionary, tick: i64) -> bool {
    memory(player, memories)
        .and_then(|memory| memory.get("calm_until"))
        .and_then(|until| until.try_to::<i64>().ok())
        .is_some_and(|until| tick < until)
}

/// Standing still with nothing asked of it and nothing running down.
fn is_still(player: &Gd<Object>) -> bool {
    let Some(controller) = object(player.get("controller")) else {
        return false;
    };
    let (Some(state), Some(command)) = (
        motor_state(&controller),
        object(controller.get("current_command")),
    ) else {
        return false;
    };
    read::<i64>(&command, "buttons") == 0
        && read::<Vector2>(&command, "move") == Vector2::ZERO
        && read::<i64>(&state, "previous_buttons") == 0
        && read::<f64>(&command, "yaw") == crate::fps_state::value::<f64>(&state, "yaw")
        && read::<f64>(&command, "pitch") == read::<f64>(&state, "pitch")
        && is_resting(&controller, &state)
}

fn is_resting(controller: &Gd<Object>, state: &Gd<Object>) -> bool {
    crate::fps_state::value::<i64>(state, "mode") == GROUND
        && crate::fps_state::value::<Vector3>(state, "velocity") == Vector3::ZERO
        && read::<Vector3>(controller, "_external_velocity") == Vector3::ZERO
        && crate::fps_state::value::<f64>(state, "crouch_fraction") == 0.0
        && !read::<bool>(state, "sprinting")
        && read::<f64>(state, "stamina") >= 1.0
        && crate::fps_state::value::<f64>(state, "slide_time") < 0.0
        && COOLDOWNS.iter().all(|left| read::<f64>(state, left) <= 0.0)
        && state
            .get("modifiers")
            .try_to::<AnyArray>()
            .is_ok_and(|modifiers| modifiers.is_empty())
}

#[godot_api]
impl GSSimZzMotorTurns {
    #[constant]
    const API: i64 = 1;

    /// The stand-ins of `roster` that decide this tick. The others get the command of the tick before again
    /// (`last_command` in `memories`, the bots' `player_id -> memory`): seats alternate, so half the team decides on each
    /// tick, and a far one (hands free, no zombie close, none of the people in `players` within `stride` metres) once in
    /// `every_far`. Whoever is down, pinned or using something decides every tick; with `every_far` 0 everybody does.
    #[func]
    pub(crate) fn deciding(
        &mut self,
        players: AnyDictionary,
        roster: AnyArray,
        memories: AnyDictionary,
        tick: i64,
        stride: f64,
        every_far: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzMotorTurns.deciding");
        let team: Vec<_> = roster.iter_shared().filter_map(object).collect();
        let watched = Watched {
            memories: &memories,
            humans: humans(
                players
                    .values_array()
                    .iter_shared()
                    .filter_map(object)
                    .collect::<Vec<_>>()
                    .iter(),
            ),
            tick,
            stride,
        };
        let mut out = VarArray::new();
        for player in &team {
            if !read::<bool>(player, "is_bot")
                || !is_alive(player)
                || read::<bool>(player, "watching")
            {
                continue;
            }
            if every_far <= 0 || !self.keeps(player, &team, &watched, every_far) {
                out.push(&player.to_variant());
            }
        }
        out
    }

    /// Per entry of `players`, in order: the seconds its motor owes on top of this tick's `delta`, or -1 to skip the
    /// motor. A still stand-in runs one tick in `idle_every`; a far one (see `deciding`) every second tick.
    #[func]
    pub(crate) fn turns(
        &mut self,
        players: AnyDictionary,
        memories: AnyDictionary,
        idle_every: i64,
        stride: f64,
        tick: i64,
        delta: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimZzMotorTurns.turns");
        let mut out = vec![0.0; players.len()];
        if idle_every <= 1 && stride <= 0.0 {
            return out.into();
        }
        let team: Vec<_> = players.values_array().iter_shared().map(object).collect();
        let watched = Watched {
            memories: &memories,
            humans: if stride > 0.0 {
                humans(team.iter().flatten())
            } else {
                Vec::new()
            },
            tick,
            stride,
        };
        for (player, owed) in team.iter().zip(&mut out) {
            let Some(player) = player else { continue };
            if !read::<bool>(player, "is_bot") || !is_free(player) {
                continue;
            }
            let id = read::<i64>(player, "entity_id");
            if sleeps(tick, id, idle_every) && is_still(player) {
                *owed = -1.0;
            } else if self.is_far(player, &watched) {
                *owed = self.turns.owed(tick, id, delta);
            }
        }
        out.into()
    }

    /// Hands the stand-in its last command again when this is not its tick to decide; false when it must decide.
    fn keeps(
        &mut self,
        player: &Gd<Object>,
        team: &[Gd<Object>],
        watched: &Watched,
        every_far: i64,
    ) -> bool {
        if !is_free(player) {
            return false;
        }
        let Some(kept) = memory(player, watched.memories)
            .and_then(|memory| memory.get("last_command"))
            .and_then(object)
        else {
            return false;
        };
        let every = if self.is_far(player, watched) {
            every_far
        } else {
            2
        };
        if (watched.tick + self.seat(player, team)) % every == 0 {
            return false;
        }
        if let Some(mut controller) = object(player.get("controller")) {
            controller.set("current_command", &kept.to_variant());
        }
        true
    }

    /// The stand-in's place among the team's stand-ins by player id; worked out again when the team changes size.
    fn seat(&mut self, player: &Gd<Object>, team: &[Gd<Object>]) -> i64 {
        let id = read::<i64>(player, "entity_id");
        if self.seated != team.len() || !self.seats.contains_key(&id) {
            let mut bots: Vec<(String, i64)> = team
                .iter()
                .filter(|other| read::<bool>(other, "is_bot"))
                .map(|other| {
                    let name = other.get("player_id").to_string();
                    (name, read::<i64>(other, "entity_id"))
                })
                .collect();
            bots.sort();
            self.seats = (0..).zip(bots).map(|(seat, (_, id))| (id, seat)).collect();
            self.seated = team.len();
        }
        self.seats.get(&id).copied().unwrap_or(0)
    }

    fn is_far(&mut self, player: &Gd<Object>, watched: &Watched) -> bool {
        if watched.stride <= 0.0
            || !read::<bool>(player, "is_bot")
            || !is_free(player)
            || !is_calm(player, watched.memories, watched.tick)
        {
            return false;
        }
        let Some(at) = feet(player) else { return false };
        let id = read::<i64>(player, "entity_id");
        self.turns
            .far(watched.tick, id, at, &watched.humans, watched.stride)
    }
}
