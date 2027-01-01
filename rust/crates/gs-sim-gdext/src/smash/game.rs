//! Smash Copter's fixed step, shared by the offline world and the network bridge.

use super::{walk, world};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

pub(super) type Obj = Gd<Object>;
pub(super) const SURVIVAL: i64 = 1;
pub(super) const HANDOVER: i64 = 2;
pub(super) const SHOWDOWN: i64 = 3;
pub(crate) static GAME: Stock = Stock::new(
    "sc_game.gd",
    &[
        "simulate",
        "_step",
        "_step_bodies_only",
        "_walk",
        "_advance_phase",
        "_advance_specials",
        "_advance_flashlights",
        "_advance_toys",
        "_drive_bots",
        "_fly_choppers",
        "_apply_wind",
        "_load_platforms",
        "_watch_props",
        "_watch_falls",
        "_advance_weapons",
        "sides_are_playable",
        "_land",
        "_crush_nearby",
        "can_be_harmed",
        "_kill_by_fall",
        "_watch_rider_fall",
        "_on_drop_asked",
        "_bot_now",
        "_bind_bot_sight",
        "_setup_bot_ground",
        "_flashlight_layout_id",
        "flashlight_conf",
        "tick_once",
        "delta_for_tick",
        "team_of",
    ],
);

pub(super) fn int(of: &Obj, key: &str) -> i64 {
    of.get(key).try_to().unwrap_or_default()
}
pub(super) fn flag(of: &Obj, key: &str) -> bool {
    of.get(key).booleanize()
}
pub(super) fn players(game: &Obj) -> AnyDictionary {
    game.get("players").to()
}
pub(super) fn sim(game: &Obj) -> Option<Gd<GSSimCopter>> {
    obj(game, "native_loops")?.get("sim").try_to().ok()
}

fn phase(game: &mut Obj, delta: f64) {
    let phase = int(game, "phase");
    if phase == 0 {
        return;
    }
    let elapsed = num(game, "round_elapsed") + delta;
    game.set("round_elapsed", &elapsed.to_variant());
    let Some(config) = obj(game, "config") else {
        return;
    };
    let survival = num(&config, "survival_seconds");
    if phase == SURVIVAL && elapsed >= survival {
        game.call("_begin_handover", &[]);
    } else if phase == HANDOVER && elapsed >= survival + num(&config, "showdown_warmup_seconds") {
        game.call("_begin_showdown", &[]);
    }
}

fn lights(game: &mut Obj) {
    if !flag(game, "authoritative") {
        return;
    }
    let Ok(lights) = game
        .get("_lights")
        .try_to::<Gd<crate::murder::tick::GSSimMurderTick>>()
    else {
        return;
    };
    let own = GAME.own(game);
    let id = if own & (1 << 25) != 0 {
        game.call("_flashlight_layout_id", &[]).stringify()
    } else {
        obj(game, "layout")
            .map(|l| l.get("id").stringify())
            .unwrap_or_default()
    };
    let anew = game.get("_flashlight_layout") != id.to_variant();
    if anew {
        game.set("_flashlight_layout", &id.to_variant());
    }
    if !lights.bind().unlit(players(game), anew) {
        return;
    }
    let cfg = if own & (1 << 26) != 0 || game.get("flashlight_config").is_nil() {
        game.call("flashlight_conf", &[]).try_to::<Obj>().ok()
    } else {
        obj(game, "flashlight_config")
    };
    let Some(cfg) = cfg else { return };
    let allowed = cfg.get("allowed_maps").to::<PackedStringArray>();
    let starts = flag(&cfg, "enabled")
        && (allowed.is_empty() || allowed.as_slice().contains(&id))
        && match int(&cfg, "default_state") {
            1 => true,
            2 => {
                cfg.get("dark_moods")
                    .to::<PackedStringArray>()
                    .as_slice()
                    .contains(&GString::from("snow_wind"))
                    || num(&cfg, "dark_ambient_floor") > 1.0
            }
            _ => false,
        };
    lights.bind().light(players(game), starts);
}

pub(super) fn playable(game: &mut Obj) -> bool {
    if GAME.own(game) & (1 << 15) != 0 {
        return game.call("sides_are_playable", &[]).booleanize();
    }
    if !flag(game, "authoritative") {
        return flag(game, "remote_playable");
    }
    let sides = game.get("sides").to::<AnyDictionary>();
    let mut values = sides
        .iter_shared()
        .map(|(_, side)| side.try_to_relaxed::<i64>().unwrap_or_default());
    let Some(first) = values.next() else {
        return false;
    };
    values.any(|side| side != first)
}

fn finish(game: &mut Obj, delta: f64) {
    let tick = int(game, "_tick");
    if let Some(mut combat) = obj(game, "combat") {
        static COMBAT: Stock = Stock::new("gs_combat_manager.gd", &["tick"]);
        if COMBAT.extends(&combat) && COMBAT.own(&combat) == 0 {
            crate::gs_combat::healths::tick_all(combat.get("_healths").to(), tick, delta);
        } else {
            combat.call("tick", vslice![tick, delta]);
        }
    }
    if let Some(mut host) = obj(game, "spectate") {
        static HOST: Stock = Stock::new("gs_spectator_host.gd", &["advance"]);
        if HOST.own(&host) == 0
            && HOST.extends(&host)
            && let Some(manager) = obj(&host, "manager")
            && let Some(native) = obj(&manager, "native")
            && let Ok(walk) = native
                .get("_walk")
                .try_to::<Gd<crate::spectate::GSSimSpectate>>()
        {
            crate::spectate::GSSimSpectate::advance(walk, manager, tick);
        } else {
            host.call("advance", vslice![tick]);
        }
    }
    if playable(game)
        && let Some(mut matched) = obj(game, "match_node")
    {
        static MATCH: Stock = Stock::new("gs_match.gd", &["tick"]);
        if MATCH.extends(&matched) && MATCH.own(&matched) == 0 {
            crate::match_tick::tick(&matched, tick);
        } else {
            matched.call("tick", vslice![tick]);
        }
    }
}

fn step(game: &mut Obj, delta: f64) {
    let own = GAME.own(game);
    if own & 2 != 0 {
        game.call("_step", vslice![delta]);
        return;
    }
    if own & 16 != 0 {
        game.call("_advance_phase", vslice![delta]);
    } else {
        phase(game, delta)
    }
    if own & 32 != 0 {
        game.call("_advance_specials", vslice![delta]);
    } else {
        super::specials::advance(game, delta);
    }
    if own & 64 != 0 {
        game.call("_advance_flashlights", &[]);
    } else {
        lights(game)
    }
    walk::run(game, delta, false);
    if flag(game, "authoritative") {
        if own & 128 != 0 {
            game.call("_advance_toys", vslice![delta]);
        } else {
            world::toys(game, delta)
        }
    }
    if own & 256 != 0 {
        game.call("_drive_bots", vslice![delta]);
    } else {
        world::bots(game, delta)
    }
    if own & 512 != 0 {
        game.call("_fly_choppers", vslice![delta]);
    } else {
        world::fly(game, delta)
    }
    if own & 1024 != 0 {
        game.call("_apply_wind", vslice![delta]);
    } else {
        world::wind(game, delta)
    }
    if own & 2048 != 0 {
        game.call("_load_platforms", &[]);
    } else {
        world::loads(game)
    }
    world::platforms(game, delta);
    if own & 4096 != 0 {
        game.call("_watch_props", vslice![delta]);
    } else {
        world::landings(game, delta)
    }
    if own & 8192 != 0 {
        game.call("_watch_falls", &[]);
    } else {
        world::falls(game)
    }
    if own & 16384 != 0 {
        game.call("_advance_weapons", &[]);
    } else {
        world::weapons(game)
    }
    if let Some(mut cannon) = obj(game, "cannon") {
        let active = game.get(if int(game, "phase") == SURVIVAL {
            "active"
        } else {
            "_inactive"
        });
        if let Ok(active) = active.try_to::<Obj>() {
            super::cannon::advance(&mut cannon, delta, num(game, "round_elapsed"), active);
        }
    }
    finish(game, delta);
}

fn simulate(game: &mut Obj, delta: f64) {
    let tick = int(game, "_tick") + 1;
    game.set("_tick", &tick.to_variant());
    let hold = game.get("hold_clock").try_to::<Callable>().ok();
    let held = hold.is_some_and(|clock| {
        if !clock.is_valid() {
            return false;
        }
        // The stock clock is the client's cover: read natively, no script call a tick.
        if clock.method_name().is_some_and(|name| name == "_covered")
            && let Some(mut client) = clock.object()
        {
            return super::input::covered(&mut client);
        }
        clock.call(&[]).booleanize()
    });
    if held {
        if GAME.own(game) & 4 != 0 {
            game.call("_step_bodies_only", vslice![delta]);
        } else {
            walk::run(game, delta, true)
        }
        return;
    }
    step(game, delta)
}

pub(crate) fn tick_once(game: &mut Obj, tick: i64) {
    if game.get("match_node").is_nil() {
        return;
    }
    game.set("_tick", &tick.to_variant());
    let delta = if GAME.own(game) & (1 << 28) != 0 {
        game.call("delta_for_tick", &[]).to()
    } else {
        1.0 / num(game, "tick_rate").max(1.0)
    };
    step(game, delta)
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    pub(super) fn physics(mut game: Obj, delta: f64) {
        if !flag(&game, "authoritative")
            || game.get("match_node").is_nil()
            || flag(&game, "external_tick")
        {
            return;
        }
        if GAME.own(&game) & 1 != 0 {
            game.call("simulate", vslice![delta]);
        } else {
            simulate(&mut game, delta)
        }
    }
    #[func]
    fn simulate(mut game: Obj, delta: f64) {
        simulate(&mut game, delta)
    }
    #[func]
    fn tick_once(mut game: Obj, tick: i64) {
        tick_once(&mut game, tick)
    }
    #[func]
    fn step_game(mut game: Obj, delta: f64) {
        let _entered = crate::stock::entered(&game, "_step");
        step(&mut game, delta)
    }
    #[func]
    fn walk(mut game: Obj, delta: f64, covered: bool) {
        let _entered = crate::stock::entered(&game, "_walk");
        walk::run(&mut game, delta, covered)
    }
    #[func]
    fn advance_phase(mut game: Obj, delta: f64) {
        phase(&mut game, delta)
    }
    #[func]
    fn advance_flashlights(mut game: Obj) {
        lights(&mut game)
    }
    #[func]
    fn drive_bots(mut game: Obj, delta: f64) {
        world::bots(&mut game, delta)
    }
    #[func]
    fn advance_toys(game: Obj, delta: f64) {
        world::toys(&game, delta)
    }
    #[func]
    fn fly_choppers(mut game: Obj, delta: f64) {
        world::fly(&mut game, delta)
    }
    #[func]
    fn advance_weapons(game: Obj) {
        world::weapons(&game)
    }
    #[func]
    fn apply_wind(game: Obj, delta: f64) {
        world::wind(&game, delta)
    }
    #[func]
    fn load_platforms(game: Obj) {
        world::loads(&game)
    }
    #[func]
    fn watch_props(mut game: Obj, delta: f64) {
        world::landings(&mut game, delta)
    }
    #[func]
    fn watch_falls(mut game: Obj) {
        world::falls(&mut game)
    }
    #[func]
    fn crush_nearby(game: Obj, at: Vector3, impulse: f64) {
        world::crush(&game, at, impulse)
    }
}
