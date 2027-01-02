//! The order of a Wipeout tick. Crossing takes precedence over the map's
//! volumes. A covered client advances only a body whose sampler is local.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::after::GSSimWipeoutAfter;
use super::hands::GSSimWipeoutHands;
use super::map::{child, flag, num, real};
use super::watch::GSSimWipeoutWatch;
use crate::stock::Stock;

type Obj = Gd<Object>;
const COURSE: i64 = 2;
const HANDOVER: i64 = 3;
const FINALE: i64 = 4;
static GAME: Stock = Stock::new(
    "wo_game.gd",
    &[
        "is_covered",
        "_drive_bots",
        "_watch_progress",
        "_advance_pickups",
        "_advance_grabs",
        "_watch_thrown",
        "_advance_weapons",
        "_advance_toys",
        "sides_are_playable",
        "_io_gun_phase",
        "_arm_for_io_course",
        "_on_hit_by_thrown",
    ],
);
static IO: Stock = Stock::new("wo_game_io.gd", &["_use_io", "_step_io"]);
static LIGHTS: Stock = Stock::new(
    "wo_game_flashlight.gd",
    &["_advance_flashlights", "_flashlight_stage_id"],
);
static AFTER: Stock = Stock::new("wo_after.gd", &["step_roster"]);
static SPECTATE: Stock = Stock::new("gs_spectator_host.gd", &["advance"]);
static COMBAT: Stock = Stock::new("gs_combat_manager.gd", &["tick"]);
static MATCH: Stock = Stock::new("gs_match.gd", &["tick"]);

fn members(game: &Obj) -> AnyArray {
    game.get("players")
        .to::<VarDictionary>()
        .values_array()
        .upcast_any_array()
}
fn hands(game: &Obj) -> Option<Gd<GSSimWipeoutHands>> {
    game.get("_hands").try_to().ok()
}
fn watch(game: &Obj) -> Option<Gd<GSSimWipeoutWatch>> {
    game.get("_watch").try_to().ok()
}

fn clock(game: &mut Obj, delta: f64) {
    let watch = child(game, "_watch");
    #[cfg(feature = "survivors")]
    crate::round_clock::GSSimRoundClock::wipeout(game.clone(), delta, watch);
    #[cfg(not(feature = "survivors"))]
    if let Some(mut clock) = child(game, "_clock") {
        clock.call("wipeout", vslice![*game, delta, watch]);
    }
}

fn light(game: &mut Obj) {
    if LIGHTS.own(game) != 0 {
        game.call("_advance_flashlights", &[]);
        return;
    }
    let (Some(watch), Some(cfg)) = (watch(game), child(game, "flashlight_config")) else {
        return;
    };
    let id = child(game, "stage")
        .and_then(|s| s.get("doc").try_to::<VarDictionary>().ok())
        .and_then(|doc| doc.get("id"))
        .map(|v| v.stringify())
        .unwrap_or_default();
    let moved = game.get("_flashlight_stage") != id.to_variant();
    if moved {
        game.set("_flashlight_stage", &id.to_variant());
    }
    let seats = members(game);
    let due = watch.bind().unlit(seats.clone(), moved);
    if due.is_empty() {
        return;
    }
    let allowed = cfg.get("allowed_maps").to::<PackedStringArray>();
    let enabled = flag(&cfg, "enabled") && (allowed.is_empty() || allowed.as_slice().contains(&id));
    let dark = cfg.get("dark_moods").to::<PackedStringArray>();
    let mood = game.get("_stage_mood").stringify();
    let on = enabled
        && match num(&cfg, "default_state") {
            1 => true,
            2 => dark.as_slice().contains(&mood) || real(&cfg, "dark_ambient_floor") > 1.0,
            _ => false,
        };
    for seat in due.as_slice() {
        if let Some(mut player) = seats
            .get(*seat as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        {
            player.set("flashlight", &on.to_variant());
        }
    }
}

fn roster(game: &Obj, delta: f64) {
    let Some(mut after) = child(game, "_after") else {
        return;
    };
    let stage = child(game, "stage");
    let tick = num(game, "_tick");
    if AFTER.own(&after) != 0 || !AFTER.extends(&after) {
        after.call(
            "step_roster",
            vslice![stage, game.get("players"), tick, delta],
        );
    } else if let Ok(native) = after.get("_native").try_to::<Gd<GSSimWipeoutAfter>>() {
        native.bind().step_roster(after, stage, tick, delta);
    }
}

fn pickup(game: &mut Obj) {
    let Some(watch) = watch(game) else {
        return;
    };
    let pickups = game.get("pickups").to::<VarDictionary>();
    if pickups.is_empty() {
        return;
    }
    let seats = members(game);
    let found = watch.bind().reached(
        seats.clone(),
        pickups.values_array().upcast_any_array(),
        2.0,
    );
    if found.is_empty() {
        return;
    }
    let mut pickups = pickups;
    let ids = pickups.keys_array();
    let mut armed = -1;
    for row in found.as_slice().as_chunks::<2>().0 {
        if armed == row[0] {
            continue;
        }
        let Some(id) = ids.get(row[1] as usize) else {
            continue;
        };
        let Some(item) = pickups
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        let Some(player) = seats
            .get(row[0] as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        if game
            .call("arm", &[player.to_variant(), item.at("weapon")])
            .booleanize()
        {
            armed = row[0];
            pickups.remove(&id);
            game.emit_signal("pickup_taken", &[id, player.get("player_id")]);
        }
    }
}

fn grabs(game: &mut Obj, delta: f64) {
    let phase = num(game, "phase");
    if phase != FINALE && phase != HANDOVER {
        return;
    }
    let Some(hands) = hands(game) else {
        return;
    };
    let seats = members(game);
    let actions = hands.bind().grabs(seats.clone(), phase == FINALE, delta);
    for row in actions.as_slice().as_chunks::<2>().0 {
        if let Some(player) = seats.get(row[0] as usize) {
            game.call("_on_hand_asked", &[player, row[1].to_variant()]);
        }
    }
}

fn thrown(game: &mut Obj) {
    let mut records = game.get("_thrown").to::<VarDictionary>();
    if records.is_empty() || game.get("combat").is_nil() {
        return;
    }
    let (Some(watch), Some(config)) = (watch(game), child(game, "config")) else {
        return;
    };
    let seats = members(game);
    let seen = watch.bind().thrown(
        seats.clone(),
        records.clone().upcast_any_dictionary(),
        num(game, "_tick"),
        real(&config, "throw_hurt_speed"),
    );
    for id in seen.at(0).to::<PackedInt64Array>().as_slice() {
        records.remove(*id);
    }
    for row in seen
        .at(1)
        .to::<PackedInt64Array>()
        .as_slice()
        .as_chunks::<2>()
        .0
    {
        let Some(info) = records
            .get(row[1])
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        let Some(player) = seats
            .get(row[0] as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        let Some(prop) = info.get("prop").and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let by = info.at("by").to::<StringName>();
        if GAME.own(game) & 2048 != 0 {
            game.call("_on_hit_by_thrown", vslice![player, prop, by]);
        } else {
            super::damage::impact(game, &player, &prop, by);
        }
    }
}

fn guns(game: &mut Obj) {
    let phase = num(game, "phase");
    if game.get("combat").is_nil() {
        return;
    }
    let course = if GAME.own(game) & 512 != 0 {
        game.call("_io_gun_phase", &[]).booleanize()
    } else {
        phase == COURSE
            && child(game, "config").is_some_and(|cfg| flag(&cfg, "io_sidearm"))
            && child(game, "stage").and_then(|s| child(&s, "io")).is_some()
    };
    if phase != FINALE && !course {
        return;
    }
    let seats = members(game);
    if GAME.own(game) & 1024 != 0 {
        game.call("_arm_for_io_course", &[]);
    } else if course
        && flag(game, "authoritative")
        && let Some(watch) = watch(game)
    {
        let bare = watch.bind().unarmed(seats.clone());
        if !bare.is_empty() {
            game.call("_on_unarmed", &[bare.to_variant()]);
        }
    }
    if let Some(mut layer) = child(game, "weapon_layer") {
        super::weapons::floor(&mut layer, game);
    }
    let (Some(hands), Ok(turn)) = (
        hands(game),
        game.get("_turn")
            .try_to::<Gd<crate::armed_turn::GSSimArmedTurn>>(),
    ) else {
        return;
    };
    if game.get("physics").is_nil() {
        return;
    }
    let mask = num(game, "_world_mask");
    let shooters = hands.bind().triggers(seats.clone());
    turn.bind()
        .run_course(game.clone(), seats, shooters, FINALE, mask);
}

fn toys(game: &Obj, delta: f64) {
    let Some(mut toys) = child(game, "stage").and_then(|s| child(&s, "toys")) else {
        return;
    };
    if !super::weapons::toys_live(&toys) {
        return;
    }
    if let Some(watch) = watch(game) {
        watch.bind().push_toys(members(game), toys.clone());
    }
    crate::toy_box::advance(&mut toys, delta);
}

fn combat(game: &Obj, tick: i64, delta: f64) {
    let Some(mut manager) = child(game, "combat") else {
        return;
    };
    if COMBAT.own(&manager) != 0 || !COMBAT.extends(&manager) {
        manager.call("tick", vslice![tick, delta]);
    } else if let Ok(table) = manager.get("_healths").try_to::<AnyDictionary>() {
        crate::gs_combat::healths::tick_all(table, tick, delta);
    }
}

fn spectate(game: &Obj, tick: i64) {
    let Some(mut host) = child(game, "spectate") else {
        return;
    };
    #[cfg(all(feature = "motor", feature = "players"))]
    if SPECTATE.own(&host) == 0
        && let Some(manager) = child(&host, "manager")
        && let Some(native) = child(&manager, "native")
        && let Ok(walk) = native
            .get("_walk")
            .try_to::<Gd<crate::spectate::GSSimSpectate>>()
    {
        crate::spectate::GSSimSpectate::advance(walk, manager, tick);
        return;
    }
    host.call("advance", &[tick.to_variant()]);
}

pub(super) fn step(game: &mut Obj, delta: f64) {
    let tick = num(game, "_tick");
    let covered = if GAME.own(game) & 1 != 0 {
        game.call("is_covered", &[]).booleanize()
    } else {
        game.get("covered")
            .try_to::<Callable>()
            .ok()
            .is_some_and(|f| {
                if !f.is_valid() {
                    return false;
                }
                if f.method_name().is_some_and(|name| name == "_covered")
                    && let Some(mut client) = f.object()
                    && Stock::new("wo_client.gd", &["_covered"]).extends(&client)
                {
                    return super::client::covered(&mut client);
                }
                f.call(&[]).booleanize()
            })
    };
    if covered {
        super::walk::covered(game, tick, delta);
        return;
    }
    clock(game, delta);
    let authority = flag(game, "authoritative");
    if authority {
        light(game);
    }
    if let Some(mut stage) = child(game, "stage") {
        super::stage::pose(&mut stage, tick);
    }
    let hooks = GAME.own(game);
    if hooks & 2 != 0 {
        game.call("_drive_bots", &[]);
    } else {
        super::bots::drive(game);
    }
    roster(game, delta);
    if IO.own(game) & 1 != 0 {
        game.call("_use_io", &[]);
    } else if let Some(hands) = hands(game) {
        GSSimWipeoutHands::map_use(hands, game.clone());
    }
    if hooks & 4 != 0 {
        game.call("_watch_progress", &[]);
    } else {
        super::damage::progress(game);
    }
    if IO.own(game) & 2 != 0 {
        game.call("_step_io", &[]);
    } else if let Some(hands) = hands(game) {
        hands.bind().map_step(game.clone());
    }
    if hooks & 8 != 0 {
        game.call("_advance_pickups", &[]);
    } else {
        pickup(game);
    }
    if hooks & 16 != 0 {
        game.call("_advance_grabs", &[delta.to_variant()]);
    } else {
        grabs(game, delta);
    }
    if hooks & 32 != 0 {
        game.call("_watch_thrown", &[]);
    } else {
        thrown(game);
    }
    if hooks & 64 != 0 {
        game.call("_advance_weapons", &[]);
    } else {
        guns(game);
    }
    if authority {
        if hooks & 128 != 0 {
            game.call("_advance_toys", &[delta.to_variant()]);
        } else {
            toys(game, delta);
        }
    }
    combat(game, tick, delta);
    spectate(game, tick);
    if num(game, "phase") == 0 {
        let ready = if hooks & 256 != 0 {
            game.call("sides_are_playable", &[]).booleanize()
        } else if authority {
            game.get("players").to::<VarDictionary>().len() >= 2
        } else {
            flag(game, "remote_playable")
        };
        if !ready {
            return;
        }
    }
    if let Some(mut matched) = child(game, "match_node") {
        #[cfg(feature = "rank")]
        if MATCH.own(&matched) == 0 && MATCH.extends(&matched) {
            crate::match_tick::tick(&matched, tick);
            return;
        }
        matched.call("tick", &[tick.to_variant()]);
    }
}

#[godot_api(secondary)]
impl GSSimWipeoutWatch {
    #[func]
    fn step_game(mut game: Obj, delta: f64) {
        step(&mut game, delta);
    }
    #[func]
    fn game_lights(mut game: Obj) {
        let _entered = crate::stock::entered(&game, "_advance_flashlights");
        light(&mut game);
    }
    #[func]
    fn game_pickups(mut game: Obj) {
        pickup(&mut game);
    }
    #[func]
    fn game_grabs(mut game: Obj, delta: f64) {
        grabs(&mut game, delta);
    }
    #[func]
    fn game_thrown(mut game: Obj) {
        thrown(&mut game);
    }
    #[func]
    fn game_weapons(mut game: Obj) {
        guns(&mut game);
    }
    #[func]
    fn game_toys(game: Obj, delta: f64) {
        toys(&game, delta);
    }
}
