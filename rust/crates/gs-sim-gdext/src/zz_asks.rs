//! What Zombie Zone's rules ask of the game, its horde and its boxes every tick, read from their fields: the answers of the
//! small script methods of the same names, without a script call each.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::gs_npc_ai::npc;
use crate::stock::Stock;
use crate::zz::horde::can_be_harmed;
use crate::zz_survivor;
use crate::zz_tick::{Obj, as_obj, flag, int, name};

/// `ZzGame.SURVIVORS`.
const SURVIVORS: i64 = 1;
/// Seconds an answer of `infected_left` is kept.
const LEFT_KEPT: f64 = 1.0;

pub(crate) fn list(of: &Obj, field: &str) -> AnyArray {
    of.get(field)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

pub(crate) fn dict(of: &Obj, field: &str) -> AnyDictionary {
    of.get(field)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}

/// `ZzGame.now`.
pub(crate) fn now(game: &Obj) -> f64 {
    int(game, "_tick") as f64 / int(game, "tick_rate").max(1) as f64
}

/// `ZzGame.survivors`: everybody on the survivors' side, in the players' order.
pub(crate) fn survivors(game: &Obj) -> Vec<Obj> {
    crate::zz_team::on(&dict(game, "players"), &dict(game, "sides"), SURVIVORS)
}

/// How many survivors are alive, playing and harmable; at least one.
pub(crate) fn team(game: &Obj) -> i64 {
    let gate = game
        .get("harm_gate")
        .try_to()
        .unwrap_or_else(|_| Callable::invalid());
    let at = now(game);
    let standing = survivors(game)
        .into_iter()
        .filter(|player| !flag(player, "watching") && zz_survivor::is_alive(player))
        .filter(|player| can_be_harmed(player, &player.get("player_id"), at, &gate))
        .count();
    (standing as i64).max(1)
}

/// `ZzConfig.commons_cap`.
pub(crate) fn commons_cap(config: &Obj, survivors: i64) -> i64 {
    let per = int(config, "commons_per_survivor");
    let first = (survivors - 1).clamp(0, 7);
    let mid = (survivors - 8).clamp(0, 8);
    let past = (survivors - 16).max(0);
    let cap = int(config, "commons_base")
        + per * first
        + (per * mid) / 3
        + (per * past) / int(config, "commons_far_divisor").max(1);
    let most = int(config, "commons_max");
    if most > 0 { cap.min(most) } else { cap }
}

/// The game-wide effect `what` that a box's handler runs, when it is on.
fn effect(game: &Obj, what: &str) -> Option<AnyDictionary> {
    let boxes = obj(game, "boxes")?;
    list(&boxes, "effects")
        .iter_shared()
        .filter_map(|e| e.try_to::<AnyDictionary>().ok())
        .find(|e| {
            let text = |key: &str| e.get(&key.to_variant()).map(|v| v.stringify().to_string());
            text("what").as_deref() == Some(what)
                && text("who").as_deref() == Some("")
                && e.contains_key(&"handler".to_variant())
        })
}

/// `ZzHorde.hard_stacks`.
pub(crate) fn hard_stacks(horde: &Obj) -> i64 {
    obj(horde, "game")
        .and_then(|game| effect(&game, "hard"))
        .and_then(|e| e.get(&"stacks".to_variant()))
        .map_or(0, |v| crate::game_frame::float(&v) as i64)
}

/// `ZzHorde.runner_fraction`: the share of commons running now.
pub(crate) fn runner_fraction(horde: &Obj) -> f64 {
    let mut share = 0.0;
    if obj(horde, "game").is_some_and(|game| effect(&game, "angry").is_some()) {
        let sprinters = num(horde, "box_sprinters");
        share = if sprinters >= 0.0 {
            sprinters
        } else {
            obj(horde, "config").map_or(0.0, |c| num(&c, "angry_runner_fraction"))
        };
    }
    if num(horde, "_time") < num(horde, "box_rush_until") {
        share = (share + num(horde, "box_rush_share")).min(1.0);
    }
    share
}

/// `ZzHorde.ladders`: the map's ladder boxes; the map builds them at the first question.
pub(crate) fn ladders(horde: &Obj) -> Variant {
    let mechanics = obj(horde, "game")
        .and_then(|game| obj(&game, "map"))
        .and_then(|map| obj(&map, "mechanics"));
    let Some(mut mechanics) = mechanics else {
        return Array::<Aabb>::new().to_variant();
    };
    if flag(&mechanics, "_ladders_built") || obj(&mechanics, "_ents").is_none() {
        mechanics.get("_ladders")
    } else {
        mechanics.call("ladder_boxes", &[])
    }
}

/// `ZzHorde.commons`: the commons the spawner counts.
pub(crate) fn commons(horde: &Obj) -> i64 {
    obj(horde, "spawner")
        .and_then(|s| dict(&s, "_by_kind").get(&name("common")))
        .map_or(0, |v| v.try_to().unwrap_or_default())
}

/// What still waits to spawn, as `[kind, at, target, flag, owner, maker]` rows.
fn waiting(horde: &Obj) -> Vec<AnyArray> {
    list(horde, "_pending")
        .iter_shared()
        .filter_map(|row| row.try_to().ok())
        .collect()
}

fn says(row: &AnyArray, at: usize, text: &str) -> bool {
    row.get(at).is_some_and(|v| v.stringify() == text)
}

/// `ZzHorde.pending_commons`.
pub(crate) fn pending_commons(horde: &Obj) -> i64 {
    let rows = waiting(horde);
    rows.iter().filter(|row| says(row, 0, "common")).count() as i64
}

/// The living zombies of the wave.
fn of_wave(horde: &Obj) -> Vec<Obj> {
    let Some(spawner) = obj(horde, "spawner") else {
        return Vec::new();
    };
    let Some(ids) = dict(&spawner, "_by_owner").get(&name("wave")) else {
        return Vec::new();
    };
    let npcs = dict(&spawner, "_npcs");
    crate::zz_tick::rows(&ids)
        .iter()
        .filter_map(|id| npcs.get(id).and_then(|v| as_obj(&v)))
        .filter(npc::is_alive)
        .collect()
}

/// `ZzHorde.wave_alive`: the wave's living zombies and those still to come out.
pub(crate) fn wave_alive(horde: &Obj) -> i64 {
    let rows = waiting(horde);
    let due = rows.iter().filter(|row| says(row, 4, "wave")).count();
    (of_wave(horde).len() + due) as i64
}

/// The wave's living brutes.
pub(crate) fn wave_brutes(horde: &Obj) -> i64 {
    of_wave(horde)
        .iter()
        .filter_map(|npc| obj(npc, "def"))
        .filter(|def| def.get("id").stringify() == "brute")
        .count() as i64
}

/// `ZzHorde.infected_left`, counted again after a second.
pub(crate) fn infected_left(horde: &mut Obj) -> i64 {
    let at = num(horde, "_time");
    if at - num(horde, "_left_at") < LEFT_KEPT {
        return int(horde, "_left");
    }
    horde.set("_left_at", &at.to_variant());
    let left = crate::zz::horde::left(horde);
    horde.set("_left", &left.to_variant());
    left
}

/// The server module's rules a mod may have changed.
static MODULE: Stock = Stock::new(
    "gs_game_module.gd",
    &["can_peer_be_harmed", "can_be_harmed", "is_loading"],
);

/// `ZzGame.harm_gate` of a server: a seat behind its client's loading cover is neither hurt, pinned nor hunted. The
/// module's script answers only when a mod changed its rule. The module keeps this object; a callable does not.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHarmGate {
    module: Option<Obj>,
}

#[godot_api]
impl GSSimZzHarmGate {
    #[func]
    fn bind(&mut self, module: Obj) {
        crate::calls::hit("GSSimZzHarmGate.bind");
        self.module = Some(module);
    }

    /// Whether the player `player_id` ("u" and its session) may be harmed.
    #[func]
    fn allows(&self, player_id: StringName) -> bool {
        crate::calls::hit("GSSimZzHarmGate.allows");
        let Some(module) = self.module.clone().filter(|m| m.is_instance_valid()) else {
            return true;
        };
        let Some(bridge) = obj(&module, "bridge") else {
            return true;
        };
        let id = player_id.to_string();
        let session = GString::from(id.strip_prefix('u').unwrap_or(&id)).to_int();
        let peer: i64 = dict(&bridge, "_peer_of_player")
            .get(&session.to_variant())
            .map_or(0, |v| v.try_to().unwrap_or_default());
        if peer <= 0 {
            return true;
        }
        if MODULE.own(&module) != 0 {
            let mut module = module;
            return module
                .call("can_peer_be_harmed", &[peer.to_variant()])
                .booleanize();
        }
        let Some(roster) = obj(&module, "roster") else {
            return true;
        };
        let seat = dict(&roster, "_peer_seat")
            .get(&peer.to_variant())
            .map_or(-1, |v| v.try_to::<i64>().unwrap_or(-1));
        seat < 0 || !dict(&roster, "_loading").contains_key(&seat.to_variant())
    }
}
