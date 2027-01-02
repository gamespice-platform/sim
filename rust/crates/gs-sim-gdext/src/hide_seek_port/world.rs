//! Hide and Seek's round, collision and movement order, for offline play
//! and the authoritative network turn.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{brain::GSSimHideBrain, rounds::GSSimHideRound};
use crate::catching::GSSimCatching;
use crate::game_frame::{num, obj, rows_ready};
use crate::gs_npc_ai::annotate::survey::Survey;
use crate::port_gs_props::toys as toy_rules;
use crate::sight::GSSimSightRay;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{INode3D, Node3D, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "hs_game.gd",
    &[
        "_step",
        "simulate",
        "_advance_holds",
        "_drive_bots",
        "_advance_use",
        "_advance_doors",
        "_move_players",
        "_resolve_stomps",
        "_advance_toys",
        "_watch_world",
        "_advance_catching",
        "_advance_taunts",
        "_advance_beacons",
        "_advance_flashlights",
        "sides_are_playable",
        "delta_for_tick",
        "round_limit",
    ],
);
static BOTS: Stock = Stock::new("hs_bots.gd", &["drive"]);
static SURVEY: Survey = Survey {
    script: Stock::new("hs_bots.gd", &["_prepare"]),
    begun: "_baked",
    ms: "annotate_ms",
    steps: Some("_job_steps"),
    slices: 6,
    heavy: 1,
    ahead: false,
};
static STEP: Stock = Stock::new("hs_game.gd", &["step_against_view"]);
static CATCH: Stock = Stock::new("hs_game.gd", &["_toucher", "_watcher"]);
static PLAYER: Stock = Stock::new("hs_player.gd", &["is_alive"]);
static MAP: Stock = Stock::new("gs_map_box_world.gd", &["kill_height"]);
static TAUNTS: Stock = Stock::new("gs_prop_taunts.gd", &[]);
fn whole(o: &Obj, key: &str) -> i64 {
    o.get(key).to::<i64>()
}
fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
fn players(o: &Obj) -> AnyDictionary {
    o.get("players").to::<AnyDictionary>()
}
fn sides(o: &Obj) -> AnyDictionary {
    o.get("sides").to::<AnyDictionary>()
}
fn round(o: &Obj) -> Option<Gd<GSSimHideRound>> {
    o.get("_round").try_to().ok()
}
pub(super) fn now(game: &Obj) -> f64 {
    whole(game, "_tick") as f64 / whole(game, "tick_rate").max(1) as f64
}
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimHsGame {
    base: Base<Node3D>,
}

fn holds(game: &Obj) {
    if let Some(round) = round(game) {
        round.bind().holds(
            players(game),
            sides(game),
            now(game),
            whole(game, "phase") == 1,
            StringName::from("hs_hold"),
        );
    }
}
fn bots(game: &mut Obj) {
    let Some(mut bots) = obj(game, "bots") else {
        return;
    };
    let own = BOTS.own(&bots);
    if own & 1 != 0 {
        bots.call("drive", &[]);
        return;
    }
    if !players(game).iter_shared().any(|(_, player)| {
        player
            .try_to::<Obj>()
            .is_ok_and(|player| flag(&player, "is_bot"))
    }) {
        return;
    }
    if whole(game, "phase") != 0 {
        SURVEY.run(game, &mut bots);
    }
    if bots.get("_brain").is_nil() && !bots.call("_setup_brain", &[]).booleanize() {
        return;
    }
    if !flag(&bots, "_placed")
        || [
            ("_placed_survey", "_surveyed"),
            ("_placed_bake", "_baked"),
            ("_placed_legacy", "legacy"),
        ]
        .into_iter()
        .any(|(a, b)| bots.get(a) != bots.get(b))
    {
        bots.call("_setup_places", &[]);
    }
    let Ok(brain) = bots.get("_brain").try_to::<Gd<GSSimHideBrain>>() else {
        return;
    };
    let moved = GSSimHideBrain::tick(brain, bots.clone());
    for item in moved.iter_shared() {
        let row = item.to::<AnyArray>();
        bots.call("_on_moved_out", &[row.at(0), row.at(1)]);
    }
}

/// Everybody alive and in play moves: the roster rows in one loop, or each in turn where a
/// subclass keeps a step of its own or the hulls come from a client's interpolator.
fn move_players(game: &mut Obj, delta: f64) {
    if !move_rows(game, delta) {
        walk_each(game, delta);
    }
}

fn move_rows(game: &Obj, delta: f64) -> bool {
    let (Some(round), Some(mut rows)) = (round(game), obj(game, "_rows")) else {
        return false;
    };
    let Some(mut walk) = obj(&rows, "_rows") else {
        return false;
    };
    let roster = players(game);
    if flag(&rows, "_stale") || rows.get("_seated").to::<AnyArray>().len() != roster.len() {
        rows.call("_seat", &[roster.to_variant()]);
    }
    let view = obj(game, "hull_view").and_then(|hulls| obj(&hulls, "view"));
    let rules = obj(game, "body_rules");
    let client_view = rules
        .as_ref()
        .is_some_and(|rules| flag(rules, "solid") && flag(rules, "unlag"))
        && view.as_ref().is_some_and(|view| !flag(view, "is_server"));
    if !flag(&rows, "_usable")
        || client_view
        || !obj(game, "config").is_some_and(|cfg| flag(&cfg, "native_player_walk"))
    {
        return false;
    }
    walk.set("rules", &rules.to_variant());
    walk.set("view", &view.to_variant());
    walk.set("bodies", &roster.to_variant());
    if !rows_ready(&walk) {
        return false;
    }
    round.bind().step_rows(
        game.clone(),
        walk,
        rows.get("_seated").to::<AnyArray>(),
        rows.get("_ids").to::<AnyArray>(),
        whole(game, "_tick"),
        delta,
        game.get("_pre_vy").to::<AnyDictionary>(),
        flag(&rows, "_own_launch"),
    );
    true
}

fn walk_each(game: &mut Obj, delta: f64) {
    let tick = whole(game, "_tick");
    let rules = obj(game, "stomp").and_then(|stomp| obj(&stomp, "rules"));
    // Only a fall that can stomp is kept: nothing to resolve on other ticks.
    let least = rules
        .filter(|rules| flag(rules, "enabled"))
        .map(|rules| num(&rules, "min_speed"));
    let own_step = STEP.own(game) != 0;
    let falls = game.get("_pre_vy").to::<AnyDictionary>();
    for (id, player) in players(game).iter_shared() {
        let Ok(mut player) = player.try_to::<Obj>() else {
            continue;
        };
        let alive = if PLAYER.own(&player) != 0 {
            player.call("is_alive", &[]).booleanize()
        } else {
            obj(&player, "health").is_none_or(|health| flag(&health, "alive"))
        };
        if !alive || flag(&player, "watching") {
            continue;
        }
        if let Some(least) = least
            && let Some(state) = obj(&player, "controller").and_then(|c| obj(&c, "state"))
        {
            let rise = f64::from(state.get("velocity").to::<Vector3>().y);
            if -rise >= least {
                crate::any_dict::edit(falls.clone(), |falls| {
                    falls.set(&id, &rise.to_variant());
                });
            }
        }
        let args = [tick.to_variant(), delta.to_variant()];
        if own_step {
            let work = Callable::from_object_method(&player, "simulate").bind(&args);
            game.call(
                "step_against_view",
                &[id, args[0].clone(), work.to_variant()],
            );
        } else {
            crate::hull_step::against(game, &id, tick, || {
                player.call("simulate", &args);
            });
        }
    }
}

/// Somebody below the map has fallen. A height test, not a trigger volume: something falling fast
/// crosses a thin trigger between two ticks without ever being inside it.
fn watch(game: &Obj) {
    let (Some(round), Some(mut map), Some(mut combat)) =
        (round(game), obj(game, "map"), obj(game, "combat"))
    else {
        return;
    };
    let doc = map.get("doc").to::<AnyDictionary>();
    if doc.is_empty() {
        return;
    }
    let floor = if MAP.extends(&map) && MAP.own(&map) == 0 {
        doc.get(&"kill_y".to_variant()).map_or(-30.0, |y| {
            y.try_to::<f64>()
                .unwrap_or_else(|_| y.try_to::<i64>().map_or(-30.0, |y| y as f64))
        })
    } else {
        map.call("kill_height", &[]).to::<f64>()
    };
    let people = players(game);
    // Read first: a death heard by the round may write to it.
    let fallen = round.bind().fallen(people.clone(), floor);
    for id in fallen.iter_shared() {
        let Some(player) = people.get(&id).and_then(|p| p.try_to::<Obj>().ok()) else {
            continue;
        };
        let most = obj(&player, "health").map_or(0.0, |health| num(&health, "max_health"));
        let to = whole(&player, "entity_id");
        let Some(mut fall) = crate::gs_combat::direct::make(0, to, most * 10.0, Variant::nil())
        else {
            continue;
        };
        let mut why = VarDictionary::new();
        why.set("why", &StringName::from("fell"));
        fall.set("tick", &game.get("_tick"));
        fall.set("context", &why.to_variant());
        crate::gs_combat::direct::apply(&mut combat, fall);
    }
}

fn stomps(game: &Obj) {
    let falls = game.get("_pre_vy").to::<AnyDictionary>();
    if falls.is_empty() {
        return;
    }
    if let Some(round) = round(game) {
        round.bind().resolve_stomps(
            game.clone(),
            falls,
            game.get("HsPlayer").try_to::<Gd<Script>>().ok(),
            game.get("StompScript").try_to::<Gd<Script>>().ok(),
        );
    }
}
/// `HsGame.TAG_HEIGHT`.
const TAG_HEIGHT: f64 = 1.6;

/// The catch table and its two rays, made once, with this tick's space and rules in them.
fn bind_catching(game: &mut Obj, config: &Obj) -> bool {
    if game.get("_player_rows").is_nil() {
        return false;
    }
    let held = (
        game.get("_catch_table").try_to::<Gd<GSSimCatching>>(),
        game.get("_catch_walls").try_to::<Gd<GSSimSightRay>>(),
        game.get("_catch_solid").try_to::<Gd<GSSimSightRay>>(),
    );
    let (mut table, mut walls, mut solid) = if let (Ok(table), Ok(walls), Ok(solid)) = held {
        (table, walls, solid)
    } else {
        let (walls, solid) = (GSSimSightRay::new_gd(), GSSimSightRay::new_gd());
        let mut table = GSSimCatching::new_gd();
        table
            .bind_mut()
            .set_sights(Some(walls.clone()), Some(solid.clone()));
        game.set("_catch_walls", &walls.to_variant());
        game.set("_catch_solid", &solid.to_variant());
        game.set("_catch_table", &table.to_variant());
        (table, walls, solid)
    };
    let space = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
        .and_then(|world| world.get_direct_space_state());
    let (mut wall_mask, mut solid_mask) = (1, 1);
    if let Some(mut physics) = obj(game, "physics") {
        let mut layer = |name: &str| {
            physics
                .call("layer_mask", &[StringName::from(name).to_variant()])
                .to::<i64>()
        };
        wall_mask = layer("world");
        solid_mask = wall_mask | layer("prop") | layer("toy");
    }
    for (ray, mask) in [(&mut walls, wall_mask), (&mut solid, solid_mask)] {
        ray.bind_mut().bind(
            space.clone(),
            mask,
            Array::new(),
            None,
            None,
            0,
            Vector3::ZERO,
            0.0,
            0.0,
        );
    }
    let mode = whole(config, "catch_mode");
    table.bind_mut().set_rules(
        mode != 1,
        mode != 0,
        num(config, "tag_range"),
        TAG_HEIGHT,
        num(config, "sight_range"),
        (num(config, "sight_fov") * 0.5).to_radians(),
    );
    true
}

fn catching(game: &mut Obj, delta: f64) {
    if whole(game, "phase") != 2 {
        return;
    }
    let (Some(round), Some(config)) = (round(game), obj(game, "config")) else {
        return;
    };
    let bound = bind_catching(game, &config);
    let own = CATCH.own(game);
    let mode = whole(&config, "catch_mode");
    let mut flags = 0;
    if mode != 1 {
        flags |= 1 | if own & 1 != 0 { 4 } else { 0 };
    }
    if mode != 0 {
        flags |= 2 | if own & 2 != 0 { 8 } else { 0 };
    }
    let rows = if bound {
        game.get("_player_rows").try_to().ok()
    } else {
        None
    };
    let table = if bound {
        game.get("_catch_table").try_to().ok()
    } else {
        None
    };
    round.bind().catching(
        game.clone(),
        rows,
        table,
        players(game),
        sides(game),
        game.get("HsPlayer").try_to().ok(),
        game.get("loading_fn").to::<Callable>(),
        flags,
        delta / num(&config, "sight_seconds").max(0.05),
        delta * num(&config, "sight_decay"),
    );
}
fn taunts(game: &mut Obj) {
    if whole(game, "phase") != 2 {
        return;
    }
    let (Some(round), Some(taunts), Some(config)) =
        (round(game), obj(game, "taunts"), obj(game, "config"))
    else {
        return;
    };
    let due = round.bind().taunts(
        players(game),
        sides(game),
        taunts.clone(),
        now(game),
        flag(&config, "show_taunt_meter"),
        TAUNTS.extends(&taunts),
    );
    for id in due.iter_shared() {
        let time = now(game);
        crate::round_use::controls::taunt(
            game,
            &id.to::<StringName>(),
            &StringName::default(),
            true,
            time,
        );
    }
}
fn beacons(game: &mut Obj) {
    let (Some(round), Some(config)) = (round(game), obj(game, "config")) else {
        return;
    };
    let left = if flag(game, "authoritative") || whole(game, "remote_hiders") < 0 {
        round.bind().left(players(game), sides(game), 1)
    } else {
        whole(game, "remote_hiders")
    };
    let elapsed = num(game, "seek_elapsed");
    #[cfg(feature = "survivors")]
    let limit = if GAME.own(game) & 65536 != 0 {
        game.call("round_limit", &[]).to::<f64>()
    } else {
        crate::round_clock::hide_seek_limit(game, &game.get("MAP_TUNING").to::<VarDictionary>())
    };
    #[cfg(not(feature = "survivors"))]
    let limit = game.call("round_limit", &[]).to::<f64>();
    let mut on = whole(game, "phase") == 2
        && left > 0
        && ((whole(&config, "beacon_hiders_left") > 0
            && left <= whole(&config, "beacon_hiders_left"))
            || (num(&config, "beacon_seconds_left") > 0.
                && limit - elapsed <= num(&config, "beacon_seconds_left")));
    let cycle = num(&config, "beacon_every");
    if !on {
        game.set("_beacon_since", &(-1.0f64).to_variant());
    } else if cycle > 0. {
        let mut start = num(game, "_beacon_since");
        if start < 0. {
            start = elapsed;
            game.set("_beacon_since", &start.to_variant());
        }
        on = (elapsed - start) % cycle < num(&config, "beacon_reveal");
    }
    round.bind().mark(players(game), sides(game), on);
}
fn light(game: &Obj) {
    if flag(game, "authoritative")
        && let Some(round) = round(game)
    {
        round.bind().light_up(game.clone(), players(game));
    }
}
fn uses(game: &mut Obj) {
    let Some(round) = round(game) else {
        return;
    };
    let pressed = round
        .bind()
        .presses(players(game), StringName::from("hs_hold"));
    crate::round_use::uses(game, pressed, true);
}
fn toys(game: &Obj, delta: f64) {
    if !flag(game, "authoritative") {
        return;
    }
    let Some(mut toys) = obj(game, "map").and_then(|m| obj(&m, "toys")) else {
        return;
    };
    #[cfg(feature = "present")]
    {
        if let Ok(rows) = game
            .get("_player_rows")
            .try_to::<Gd<crate::player_rows::GSSimPlayerRows>>()
        {
            let script = crate::stock::constant(game, "HsPlayer")
                .and_then(|v| v.try_to::<Gd<Script>>().ok());
            let rows = rows.bind().walkers(players(game), script, 0, false);
            crate::toy_box::stand_all(&mut toys, &rows.at(4).to(), 70.);
            crate::toy_box::push_all(
                &mut toys,
                &rows.at(0).to(),
                &rows.at(1).to(),
                &rows.at(2).to(),
                &rows.at(3).to(),
            );
        }
        crate::toy_box::advance(&mut toys, delta);
    }
}
fn step(game: &mut Obj, delta: f64) {
    let own = GAME.own(game);
    if !game.get("_to_respawn").to::<AnyArray>().is_empty() {
        game.call("_respawn_the_fallen", &[]);
    }
    #[cfg(feature = "survivors")]
    if !game.get("_clock").is_nil() {
        crate::round_clock::GSSimRoundClock::hide_seek(
            game.clone(),
            delta,
            obj(game, "_round"),
            game.get("MAP_TUNING").to::<VarDictionary>(),
        );
    }
    if own & 4 != 0 {
        game.call("_advance_holds", &[]);
    } else {
        holds(game);
    }
    if own & 8 != 0 {
        game.call("_drive_bots", &[]);
    } else {
        bots(game);
    }
    if own & 16 != 0 {
        game.call("_advance_use", &[]);
    } else {
        uses(game);
    }
    if own & 32 != 0 {
        game.call("_advance_doors", &[]);
    } else {
        crate::round_use::pose(game, true);
    }
    if own & 64 != 0 {
        game.call("_move_players", &[delta.to_variant()]);
    } else {
        move_players(game, delta);
    }
    if own & 128 != 0 {
        game.call("_resolve_stomps", &[]);
    } else {
        stomps(game);
    }
    if own & 256 != 0 {
        game.call("_advance_toys", vslice![delta]);
    } else {
        toys(game, delta);
    }
    if own & 512 != 0 {
        game.call("_watch_world", &[]);
    } else {
        watch(game);
    }
    if own & 1024 != 0 {
        game.call("_advance_catching", &[delta.to_variant()]);
    } else {
        catching(game, delta);
    }
    if own & 2048 != 0 {
        game.call("_advance_taunts", &[]);
    } else {
        taunts(game);
    }
    if own & 4096 != 0 {
        game.call("_advance_beacons", &[]);
    } else {
        beacons(game);
    }
    if own & 8192 != 0 {
        game.call("_advance_flashlights", &[]);
    } else {
        light(game);
    }
    let tick = whole(game, "_tick");
    if let Some(mut combat) = obj(game, "combat") {
        crate::gs_combat::healths::tick_manager(&mut combat, tick, delta);
    }
    if let Some(mut spectate) = obj(game, "spectate") {
        crate::spectate_camera::host::controls::step_host(&mut spectate, tick);
    }
    let playable = if own & 16384 != 0 {
        game.call("sides_are_playable", &[]).booleanize()
    } else if flag(game, "authoritative") {
        players(game).len() >= 2
    } else {
        flag(game, "remote_playable")
    };
    if (playable || whole(game, "phase") != 0)
        && let Some(matched) = obj(game, "match_node")
    {
        #[cfg(feature = "rank")]
        crate::match_tick::tick(&matched, tick);
        #[cfg(not(feature = "rank"))]
        matched.call("tick", &[tick.to_variant()]);
    }
}

fn turn(game: &mut Obj, tick: i64, delta: f64) {
    game.set("_tick", &tick.to_variant());
    if GAME.own(game) & 1 != 0 {
        game.call("_step", &[delta.to_variant()]);
    } else {
        step(game, delta);
    }
}
pub(crate) fn tick_once(game: &mut Obj, tick: i64) {
    if obj(game, "match_node").is_none() {
        return;
    }
    let delta = if GAME.own(game) & 32768 != 0 {
        game.call("delta_for_tick", &[]).to::<f64>()
    } else {
        1. / whole(game, "tick_rate").max(1) as f64
    };
    turn(game, tick, delta);
}
#[godot_api]
impl INode3D for GSSimHsGame {
    fn physics_process(&mut self, delta: f64) {
        let mut game = self.to_gd().upcast::<Object>();
        if !flag(&game, "authoritative")
            || flag(&game, "external_tick")
            || obj(&game, "match_node").is_none()
        {
            return;
        }
        if GAME.own(&game) & 2 != 0 {
            game.call("simulate", &[delta.to_variant()]);
            return;
        }
        let tick = whole(&game, "_tick") + 1;
        turn(&mut game, tick, delta);
    }
}
#[godot_api]
impl GSSimHsGame {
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
    fn _advance_use(this: Gd<Self>) {
        uses(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _advance_toys(this: Gd<Self>, delta: f64) {
        toys(&this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_doors(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_advance_doors");
        crate::round_use::pose(&mut this.upcast(), true);
    }
    #[func(gd_self)]
    fn _advance_holds(this: Gd<Self>) {
        holds(&this.upcast());
    }
    #[func(gd_self)]
    fn _drive_bots(this: Gd<Self>) {
        bots(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _move_players(this: Gd<Self>, delta: f64) {
        move_players(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _watch_world(this: Gd<Self>) {
        watch(&this.upcast());
    }
    #[func(gd_self)]
    fn _resolve_stomps(this: Gd<Self>) {
        stomps(&this.upcast());
    }
    #[func(gd_self)]
    fn _advance_catching(this: Gd<Self>, delta: f64) {
        catching(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_taunts(this: Gd<Self>) {
        taunts(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _advance_beacons(this: Gd<Self>) {
        beacons(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _advance_flashlights(this: Gd<Self>) {
        light(&this.upcast());
    }
}

#[godot_api(secondary)]
impl GSSimHsGame {
    #[func(gd_self)]
    fn toy_aimed(this: Gd<Self>, player: Option<Obj>) -> i64 {
        crate::round_use::aimed(&this.upcast(), player, true)
    }

    #[func(gd_self)]
    fn use_door(this: Gd<Self>, index: i64, by: StringName) -> bool {
        crate::round_use::use_door(&mut this.upcast(), index, by, true)
    }
    #[func(gd_self)]
    fn use_toy(this: Gd<Self>, index: i64, by: StringName) -> bool {
        crate::round_use::use_toy(&this.upcast(), index, by, true)
    }
}
#[godot_api(secondary)]
impl GSSimHsGame {
    #[func(gd_self)]
    fn _on_taunt_due(this: Gd<Self>, id: StringName, now: f64) {
        let _entered = crate::stock::entered(&this, "_on_taunt_due");
        crate::round_use::controls::taunt(
            &mut this.upcast(),
            &id,
            &StringName::default(),
            true,
            now,
        );
    }
    #[func(gd_self)]
    fn taunt(
        this: Gd<Self>,
        id: StringName,
        #[opt(default=&StringName::default())] taunt_id: StringName,
    ) -> bool {
        let _entered = crate::stock::entered(&this, "taunt");
        let mut game = this.upcast();
        let time = now(&game);
        crate::round_use::controls::taunt(&mut game, &id, &taunt_id, false, time)
    }
    #[func(gd_self)]
    fn toggle_flashlight(this: Gd<Self>, id: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "toggle_flashlight");
        crate::round_use::controls::light(&mut this.upcast(), &id)
    }
}

/// The toys of the map, for every player's movement on both ends (`walk_hooks.rs` asks them itself unless one of these
/// is overridden).
#[godot_api(secondary)]
impl GSSimHsGame {
    /// The trampolines and bounce pads: `{velocity, index}` or empty.
    #[func(gd_self)]
    fn _launch(this: Gd<Self>, feet: Vector3, velocity: Vector3) -> VarDictionary {
        toy_box(&this.upcast())
            .and_then(|mut toys| toy_rules::launch_for(&mut toys, feet, velocity))
            .map_or_else(
                VarDictionary::new,
                |(out, index)| vdict! { "velocity" => out, "index" => index },
            )
    }
    /// A turning roundabout under a person: `{offset, yaw, index}` or empty.
    #[func(gd_self)]
    fn _carry(this: Gd<Self>, feet: Vector3, delta: f64, ground_id: i64) -> VarDictionary {
        toy_box(&this.upcast())
            .map(|mut toys| toy_rules::carry_for(&mut toys, feet, delta, ground_id))
            .unwrap_or_default()
    }
}

fn toy_box(game: &Obj) -> Option<Obj> {
    obj(game, "map").and_then(|map| obj(&map, "toys"))
}
