//! Prop Hunt's authority or offline turn. The movement pass sees the pending
//! disguise requests before the guns, toys, reveals, taunts and match clock.
pub(crate) mod blast;
mod death;
pub(crate) mod furniture;
pub(crate) mod projectiles;
pub(crate) mod requests;
use super::tick::GSSimPropTick;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{INode3D, Node3D, RefCounted};
use godot::prelude::*;
type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "ph_game.gd",
    &[
        "_step",
        "_run_pending_hide",
        "_drive_bots",
        "_advance_weapons",
        "_advance_toys",
        "_watch_world",
        "_advance_reveals",
        "_advance_taunts",
        "_advance_beacons",
        "_advance_flashlights",
        "simulate",
        "delta_for_tick",
        "sides_are_playable",
        "round_limit",
    ],
);
static ROWS: Stock = Stock::new("ph_rows.gd", &["tick", "ready"]);
static BOTS: Stock = Stock::new("ph_bots.gd", &["drive"]);
static SHOTS: Stock = Stock::new("ph_projectiles.gd", &["tick"]);
fn whole(game: &Obj, name: &str) -> i64 {
    game.get(name).to::<i64>()
}
fn flag(game: &Obj, name: &str) -> bool {
    game.get(name).booleanize()
}
fn all(game: &Obj) -> Option<Gd<GSSimPropTick>> {
    game.get("_all").try_to().ok()
}
fn players(game: &Obj) -> AnyDictionary {
    game.get("players").to::<AnyDictionary>()
}
fn sides(game: &Obj) -> AnyDictionary {
    game.get("sides").to::<AnyDictionary>()
}
fn interval(game: &Obj) -> f64 {
    1. / whole(game, "tick_rate").max(1) as f64
}
fn now(game: &Obj) -> f64 {
    whole(game, "_tick") as f64 * interval(game)
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimPhGame {
    base: Base<Node3D>,
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimPhProjectiles {
    base: Base<RefCounted>,
}

pub(crate) fn projectiles(shots: &mut Obj, delta: f64) {
    if SHOTS.own(shots) != 0 {
        shots.call("tick", &[delta.to_variant()]);
        return;
    }
    let live = shots.get("_live").to::<AnyArray>();
    if live.is_empty() {
        return;
    }
    let Ok(flight) = shots
        .get("_flight")
        .try_to::<Gd<super::flight::GSSimPropFlight>>()
    else {
        return;
    };
    let detonated = flight.bind().fly(
        live.clone(),
        obj(shots, "_combat"),
        num(shots, "_gravity"),
        delta,
    );
    for &index in detonated.as_slice() {
        let at = index as usize;
        if at >= live.len() {
            continue;
        }
        let shot = live.at(at).to::<Obj>();
        live.to_variant().call("remove_at", &[index.to_variant()]);
        projectiles::detonate(shots, &shot, shot.get("position").to());
    }
}
#[godot_api]
impl GSSimPhProjectiles {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        projectiles(&mut this.upcast(), delta);
    }
}
fn pending(game: &mut Obj) {
    let work = game.get("_pending_hide").to::<Array<VarDictionary>>();
    if work.is_empty() {
        return;
    }
    game.set("_pending_hide", &Array::<VarDictionary>::new().to_variant());
    for entry in work.iter_shared() {
        let Some(id) = entry.get("id") else {
            continue;
        };
        let reveal = entry.get("reveal").is_some_and(|v| v.booleanize());
        game.call(if reveal { "reveal" } else { "request_disguise" }, &[id]);
    }
}
fn bots(game: &mut Obj) {
    let Some(mut bots) = obj(game, "bots") else {
        return;
    };
    if BOTS.own(&bots) != 0 {
        bots.call("drive", &[]);
        return;
    }
    let (Ok(minds), Ok(ray)) = (
        bots.get("_minds")
            .try_to::<Gd<super::minds::GSSimPropMinds>>(),
        bots.get("_sight")
            .try_to::<Gd<crate::sight::GSSimSightRay>>(),
    ) else {
        return;
    };
    super::minds::GSSimPropMinds::run(minds, bots, ray, 64);
}
fn move_players(game: &Obj, delta: f64) {
    let Some(mut rows) = obj(game, "_rows") else {
        return;
    };
    let tick = whole(game, "_tick");
    if ROWS.own(&rows) & 1 != 0 {
        rows.call(
            "tick",
            &[game.get("players"), tick.to_variant(), delta.to_variant()],
        );
        return;
    }
    #[cfg(feature = "motor")]
    if delta > 0.
        && let Some(mut walk) = obj(&rows, "_rows")
        && let Ok(step) = rows
            .get("_step")
            .try_to::<Gd<crate::roster_step::GSSimRosterStep>>()
    {
        if flag(&rows, "_stale") {
            rows.call("_seat", &[game.get("players")]);
        }
        if walk.call("ready", &[]).booleanize() {
            step.bind()
                .run_props(walk, rows.get("_seated").to::<AnyArray>(), tick, delta);
        }
    }
}
fn weapons(game: &mut Obj) {
    if obj(game, "combat").is_none() || whole(game, "phase") != 2 {
        return;
    }
    let Some(all) = all(game) else {
        return;
    };
    if let Some(mut layer) = obj(game, "weapon_layer") {
        #[cfg(feature="weapon")]
        crate::weapon_ticks::arena::tick(&mut layer);
        #[cfg(not(feature="weapon"))]
        layer.call("tick",&[]);
    }
    let (Ok(turn), Some(mut physics)) = (
        game.get("_turn")
            .try_to::<Gd<crate::armed_turn::GSSimArmedTurn>>(),
        obj(game, "physics"),
    ) else {
        return;
    };
    let mask = ["world", "prop"].into_iter().fold(0i64, |mask, key| {
        mask | physics
            .call("layer_mask", &[StringName::from(key).to_variant()])
            .to::<i64>()
    });
    let toys = if flag(game, "authoritative") {
        obj(game, "map").and_then(|map| obj(&map, "toys"))
    } else {
        None
    };
    let hunters = all.bind().triggers(players(game)).upcast_any_array();
    turn.bind().run_seek(
        game.clone(),
        hunters,
        toys,
        mask,
        flag(game, "_own_command"),
    );
}
fn toys(game: &mut Obj, delta: f64) {
    let Some(mut toys) = obj(game, "map").and_then(|map| obj(&map, "toys")) else {
        return;
    };
    if toys.call("count", &[]).to::<i64>() == 0 {
        return;
    }
    if let Some(all) = all(game) {
        all.bind().toys(players(game), toys.clone());
    }
    #[cfg(feature = "present")]
    crate::toy_box::advance(&mut toys, delta);
}
fn reveal(game: &mut Obj, delta: f64) {
    let (Some(all), Some(rules)) = (all(game), obj(game, "rules")) else {
        return;
    };
    let pay = Vector2::new(
        num(&rules, "reveal_paid_seconds") as f32,
        num(&rules, "reveal_points_per_second") as f32,
    );
    all.bind()
        .reveals(players(game), sides(game), 1, now(game), delta, pay);
}
fn taunts(game: &mut Obj) {
    if whole(game, "phase") != 2 {
        return;
    }
    let (Some(all), Some(taunts), Some(config)) =
        (all(game), obj(game, "taunts"), obj(game, "config"))
    else {
        return;
    };
    let now = now(game);
    let due = all.bind().taunts(
        players(game),
        sides(game),
        1,
        taunts,
        now,
        flag(&config, "show_taunt_meter"),
    );
    for id in due.iter_shared() {
        crate::round_use::controls::taunt(
            game,
            &id.to::<StringName>(),
            &StringName::new(),
            true,
            now,
        );
    }
}
fn beacons(game: &mut Obj) {
    let (Some(all), Some(config)) = (all(game), obj(game, "config")) else {
        return;
    };
    let limit = if GAME.own(game) & 8192 != 0 {
        game.call("round_limit", &[]).to::<f64>()
    } else {
        let asked = if game
            .get("start_changes")
            .to::<AnyDictionary>()
            .contains_key("ph_round_seconds")
        {
            0.
        } else {
            game.get("map_doc")
                .to::<AnyDictionary>()
                .get("round_seconds")
                .and_then(|v| v.try_to::<f64>().ok())
                .unwrap_or_default()
        };
        let configured = num(&config, "round_seconds");
        if asked > 0. {
            asked.min(configured)
        } else {
            configured
        }
    };
    all.bind().give_away(
        players(game),
        sides(game),
        1,
        whole(game, "phase") == 2,
        limit - num(game, "seek_elapsed"),
        num(&config, "beacon_seconds_left"),
        whole(&config, "beacon_props_left"),
        if flag(game, "authoritative") {
            -1
        } else {
            whole(game, "remote_props")
        },
    );
}
fn step(game: &mut Obj, delta: f64) {
    let own = GAME.own(game);
    #[cfg(feature = "survivors")]
    if !game.get("_clock").is_nil() {
        crate::round_clock::GSSimRoundClock::prop_hunt(game.clone(), delta);
    }
    if own & 2 != 0 {
        game.call("_run_pending_hide", &[]);
    } else {
        pending(game);
    }
    if own & 4 != 0 {
        game.call("_drive_bots", &[]);
    } else {
        bots(game);
    }
    move_players(game, delta);
    if own & 8 != 0 {
        game.call("_advance_weapons", &[]);
    } else {
        weapons(game);
    }
    let authority = flag(game, "authoritative");
    if authority {
        if let Some(mut shots) = obj(game, "projectiles") {
            projectiles(&mut shots, delta);
        }
        if own & 16 != 0 {
            game.call("_advance_toys", &[delta.to_variant()]);
        } else {
            toys(game, delta);
        }
    }
    if whole(game, "phase") != 0 || own & 32 != 0 {
        game.call("_watch_world", &[]);
    }
    if own & 64 != 0 {
        game.call("_advance_reveals", &[delta.to_variant()]);
    } else {
        reveal(game, delta);
    }
    if own & 128 != 0 {
        game.call("_advance_taunts", &[]);
    } else {
        taunts(game);
    }
    if own & 256 != 0 {
        game.call("_advance_beacons", &[]);
    } else {
        beacons(game);
    }
    let mut lights = own & 512 != 0;
    #[cfg(all(feature = "doors", feature = "crowd"))]
    if authority
        && let Ok(native) = game
            .get("_lights")
            .try_to::<Gd<crate::murder::tick::GSSimMurderTick>>()
    {
        lights |= native.bind().unlit(players(game), false);
    }
    if lights {
        game.call("_advance_flashlights", &[]);
    }
    let tick = whole(game, "_tick");
    if let Some(mut combat) = obj(game, "combat") {
        combat.call("tick", &[tick.to_variant(), delta.to_variant()]);
    }
    if let Some(mut spectate) = obj(game, "spectate") {
        crate::spectate_camera::host::controls::step_host(&mut spectate, tick);
    }
    let playable = if own & 4096 != 0 {
        game.call("sides_are_playable", &[]).booleanize()
    } else if authority {
        players(game).len() >= 2
    } else {
        flag(game, "remote_playable")
    };
    if !playable && whole(game, "phase") == 0 {
        return;
    }
    if let Some(mut matched) = obj(game, "match_node") {
        #[cfg(feature = "rank")]
        crate::match_tick::tick(&matched, tick);
        #[cfg(not(feature = "rank"))]
        matched.call("tick", &[tick.to_variant()]);
    }
}
fn turn(game: &mut Obj, tick: i64, delta: f64) {
    game.set("_tick", &tick.to_variant());
    game.get("_rosters").to::<AnyDictionary>().clear();
    let kept = game.get("keep_rosters");
    game.set("_rosters_kept", &kept);
    if GAME.own(game) & 1 != 0 {
        game.call("_step", &[delta.to_variant()]);
    } else {
        step(game, delta);
    }
    game.set("_rosters_kept", &false.to_variant());
    game.get("_rosters").to::<AnyDictionary>().clear();
}
pub(crate) fn tick_once(game: &mut Obj, tick: i64) {
    if obj(game, "match_node").is_none() {
        return;
    }
    let delta = if GAME.own(game) & 2048 != 0 {
        game.call("delta_for_tick", &[]).to::<f64>()
    } else {
        interval(game)
    };
    turn(game, tick, delta);
}
#[godot_api]
impl INode3D for GSSimPhGame {
    fn physics_process(&mut self, delta: f64) {
        let mut game = self.to_gd().upcast::<Object>();
        if !flag(&game, "authoritative")
            || obj(&game, "match_node").is_none()
            || flag(&game, "external_tick")
        {
            return;
        }
        if GAME.own(&game) & 1024 != 0 {
            game.call("simulate", &[delta.to_variant()]);
            return;
        }
        let tick = whole(&game, "_tick") + 1;
        turn(&mut game, tick, delta);
    }
}
#[godot_api]
impl GSSimPhGame {
    #[func(gd_self)]
    fn simulate(this: Gd<Self>, delta: f64) {
        let mut game = this.upcast::<Object>();
        let tick = whole(&game, "_tick") + 1;
        turn(&mut game, tick, delta);
    }
    #[func(gd_self)]
    fn tick_once(this: Gd<Self>, tick: i64) {
        tick_once(&mut this.upcast(), tick);
    }
    #[func(gd_self)]
    fn _step(this: Gd<Self>, delta: f64) {
        step(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _run_pending_hide(this: Gd<Self>) {
        pending(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _drive_bots(this: Gd<Self>) {
        bots(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _advance_weapons(this: Gd<Self>) {
        weapons(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _advance_toys(this: Gd<Self>, delta: f64) {
        toys(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_reveals(this: Gd<Self>, delta: f64) {
        reveal(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_taunts(this: Gd<Self>) {
        taunts(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _advance_beacons(this: Gd<Self>) {
        beacons(&mut this.upcast());
    }
}
