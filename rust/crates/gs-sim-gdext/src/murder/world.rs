//! The match's one authority turn, including input edges, movement, unlag,
//! gun pickups and the rules that may end a round.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::tick::GSSimMurderTick;
use crate::game_frame::{num, obj, rows_ready};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{INode3D, Node3D};
use godot::prelude::*;
type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "mm_game.gd",
    &[
        "_step",
        "simulate",
        "_advance_holds",
        "_drive_bots",
        "_advance_use",
        "_advance_doors",
        "_move_players",
        "_resolve_stomps",
        "_record_trail",
        "_advance_toys",
        "_advance_flashlights",
        "_watch_world",
        "_advance_weapons",
        "_advance_pickups",
        "sides_are_playable",
        "delta_for_tick",
    ],
);
static ROWS: Stock = Stock::new("mm_rows.gd", &["ready", "tick"]);
static STEP: Stock = Stock::new("mm_game.gd", &["step_against_view"]);
static MAP: Stock = Stock::new("gs_map_box_world.gd", &["kill_height"]);
static BOTS: Stock = Stock::new("mm_bots.gd", &["drive"]);
pub(super) fn whole(o: &Obj, key: &str) -> i64 {
    o.get(key).to::<i64>()
}
pub(super) fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
pub(super) fn players(o: &Obj) -> AnyDictionary {
    o.get("players").to::<AnyDictionary>()
}
pub(super) fn sides(o: &Obj) -> AnyDictionary {
    o.get("sides").to::<AnyDictionary>()
}
pub(super) fn native(o: &Obj) -> Option<Gd<GSSimMurderTick>> {
    o.get("_native_tick").try_to().ok()
}
pub(super) fn now(game: &Obj) -> f64 {
    whole(game, "_tick") as f64 / whole(game, "tick_rate").max(1) as f64
}
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimMmGame {
    base: Base<Node3D>,
}

fn holds(game: &Obj) {
    if let Some(native) = native(game) {
        native
            .bind()
            .holds(players(game), now(game), StringName::from("mm_hold"));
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
            .try_to::<Gd<super::minds::GSSimMurderMinds>>(),
        bots.get("_sight")
            .try_to::<Gd<crate::sight::GSSimSightRay>>(),
    ) else {
        return;
    };
    super::minds::GSSimMurderMinds::run(minds, bots, ray, 64);
}
fn uses(game: &mut Obj) {
    let Some(native) = native(game) else {
        return;
    };
    let pressed = native
        .bind()
        .uses(players(game), StringName::from("mm_hold"));
    crate::round_use::uses(game, pressed, false);
}
fn movement(game: &mut Obj, delta: f64) {
    #[cfg(feature = "deathrun")]
    if let Some(mut rows) = obj(game, "_rows")
        && let Some(mut walk) = obj(&rows, "_rows")
        && let Ok(round) = rows
            .get("_gather")
            .try_to::<Gd<crate::hide_seek_port::rounds::GSSimHideRound>>()
    {
        let own = ROWS.own(&rows);
        let roster = players(game);
        if flag(&rows, "_stale") || rows.get("_seated").to::<AnyArray>().len() != roster.len() {
            rows.call("_on_roster_changed", &[roster.to_variant()]);
        }
        // A subclass's own `ready` or `tick` is asked.
        let walk_all = |game: &mut Obj, rows: &mut Obj, walk: Obj| {
            let falls = game.get("_pre_vy");
            if own & 2 != 0 {
                rows.call("tick", vslice![game.get("_tick"), delta, falls]);
                return;
            }
            round.bind().step_rows(
                game.clone(),
                walk,
                rows.get("_seated").to::<AnyArray>(),
                rows.get("_ids").to::<AnyArray>(),
                whole(game, "_tick"),
                delta,
                falls.to::<AnyDictionary>(),
                flag(rows, "_own_launch"),
            );
        };
        if own & 1 != 0 {
            if rows.call("ready", vslice![roster]).booleanize() {
                walk_all(game, &mut rows, walk);
            } else {
                walk_each(game, delta);
            }
            return;
        }
        let view = obj(game, "hull_view").and_then(|hulls| obj(&hulls, "view"));
        let rules = obj(game, "body_rules");
        let client_view = rules
            .as_ref()
            .is_some_and(|rules| flag(rules, "solid") && flag(rules, "unlag"))
            && view.as_ref().is_some_and(|view| !flag(view, "is_server"));
        if flag(&rows, "_usable")
            && !client_view
            && obj(game, "config").is_some_and(|cfg| flag(&cfg, "native_player_walk"))
        {
            walk.set("rules", &rules.to_variant());
            walk.set("view", &view.to_variant());
            walk.set("bodies", &roster.to_variant());
            if rows_ready(&walk) {
                walk_all(game, &mut rows, walk);
                return;
            }
        }
    }
    walk_each(game, delta);
}

/// Everybody alive and in play, one after another: where the rows cannot take them (somebody's own step or controller, a
/// client's own hulls).
fn walk_each(game: &mut Obj, delta: f64) {
    let tick = whole(game, "_tick");
    let least = obj(game, "stomp")
        .and_then(|stomp| obj(&stomp, "rules"))
        .filter(|rules| flag(rules, "enabled"))
        .map(|rules| num(&rules, "min_speed"));
    let own_step = STEP.own(game) != 0;
    let falls = game.get("_pre_vy").to::<AnyDictionary>();
    let args = [tick.to_variant(), delta.to_variant()];
    for (id, player) in players(game).iter_shared() {
        let Ok(mut player) = player.try_to::<Obj>() else {
            continue;
        };
        if !super::body::alive(&mut player) || flag(&player, "watching") {
            continue;
        }
        if let Some(least) = least
            && let Some(state) = obj(&player, "controller").and_then(|c| obj(&c, "state"))
        {
            // Only a fall that can stomp is kept: nothing to resolve on other ticks.
            let rise = f64::from(state.get("velocity").to::<Vector3>().y);
            if -rise >= least {
                crate::any_dict::edit(falls.clone(), |falls| {
                    falls.set(&id, &rise.to_variant());
                });
            }
        }
        if own_step {
            let work = Callable::from_object_method(&player, "simulate").bind(&args);
            game.call("step_against_view", vslice![id, tick, work]);
        } else {
            crate::hull_step::against(game, &id, tick, || {
                player.call("simulate", &args);
            });
        }
    }
}

/// Somebody below the map has fallen. A height test, not a trigger volume: something falling fast crosses a thin trigger
/// between two ticks without ever being inside it.
fn watch(game: &Obj) {
    let (Some(all), Some(mut map), Some(mut combat)) =
        (native(game), obj(game, "map"), obj(game, "combat"))
    else {
        return;
    };
    let doc = map.get("doc").to::<AnyDictionary>();
    if doc.is_empty() {
        return;
    }
    let floor = if MAP.extends(&map) && MAP.own(&map) == 0 {
        doc.get(&"kill_y".to_variant())
            .map_or(-30.0, |y| crate::game_frame::float(&y))
    } else {
        map.call("kill_height", &[]).to::<f64>()
    };
    let people = players(game);
    let fallen = all.bind().fallen(people.clone(), floor);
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

/// A new map sets everybody's light by the map (dark ones start lit), and a joiner gets it too. The server's.
fn flashlights(game: &mut Obj) {
    if !flag(game, "authoritative") {
        return;
    }
    let Some(all) = native(game) else {
        return;
    };
    let id = game
        .get("map_doc")
        .to::<AnyDictionary>()
        .get(&"id".to_variant())
        .map_or_else(GString::new, |id| id.stringify());
    let anew = id != game.get("_flashlight_map").stringify();
    if anew {
        game.set("_flashlight_map", &id.to_variant());
    }
    if all.bind().unlit(players(game), anew) {
        let on = game.call("_flashlight_start", &[]).booleanize();
        all.bind().light(players(game), on);
    }
}
fn toy_box(game: &Obj) -> Option<Obj> {
    obj(game, "map").and_then(|map| obj(&map, "toys"))
}
fn stomps(game: &Obj) {
    let falls = game.get("_pre_vy").to::<AnyDictionary>();
    if falls.is_empty() {
        return;
    }
    #[cfg(feature = "deathrun")]
    if let Ok(round) = game
        .get("_landed")
        .try_to::<Gd<crate::hide_seek_port::rounds::GSSimHideRound>>()
    {
        round.bind().resolve_stomps(
            game.clone(),
            falls,
            game.get("MmPlayer").try_to().ok(),
            game.get("StompScript").try_to().ok(),
        );
    }
}
fn record(game: &Obj) {
    #[cfg(feature = "unlag")]
    if let Ok(mut trail) = game
        .get("_trail_ring")
        .try_to::<Gd<crate::unlag::GSSimUnlagRing>>()
    {
        trail
            .bind_mut()
            .record_seated(whole(game, "_tick"), players(game), 10.);
    }
}
fn toys(game: &Obj, delta: f64) {
    if !flag(game, "authoritative") {
        return;
    }
    let Some(mut toys) = obj(game, "map").and_then(|map| obj(&map, "toys")) else {
        return;
    };
    if let Some(mut native) = native(game) {
        native.bind_mut().toys(players(game), toys.clone(), 70.);
    }
    #[cfg(feature = "present")]
    crate::toy_box::advance(&mut toys, delta);
}
fn pickups(game: &mut Obj) {
    let drops = game.get("gun_drops").to::<AnyDictionary>();
    if drops.is_empty() {
        return;
    }
    let (Some(native), Some(config)) = (native(game), obj(game, "config")) else {
        return;
    };
    let taken = native.bind().pickups(
        players(game),
        sides(game),
        drops.clone(),
        num(&config, "pickup_range"),
    );
    let ready = now(game) + 0.5;
    for at in (0..taken.len()).step_by(2) {
        let drop_id = taken.at(at);
        let id = taken.at(at + 1);
        let Some(mut player) = players(game).get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        drops
            .to_variant()
            .call("erase", std::slice::from_ref(&drop_id));
        player.set("has_gun", &true.to_variant());
        let time = num(&player, "ready_at").max(ready);
        player.set("ready_at", &time.to_variant());
        game.emit_signal("gun_taken", &[drop_id, id.clone()]);
        if let Some(mut progress) = obj(game, "progress") {
            progress.call("on_picked_up", &[id]);
        }
    }
}
fn weapons(game: &mut Obj) {
    if !flag(game, "authoritative") {
        return;
    }
    let Some(native) = native(game) else {
        return;
    };
    let pressed = native.bind().weapons(
        players(game),
        sides(game),
        now(game),
        whole(game, "phase") != 0,
    );
    for at in (0..pressed.len()).step_by(2) {
        let id = pressed.at(at);
        let marks = pressed.at(at + 1).to::<i64>();
        let Some(player) = players(game).get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        if marks & 1 != 0 {
            super::attack::draw(game, &id, !flag(&player, "weapon_drawn"));
        }
        if marks & 2 != 0 {
            super::attack::attack(game, &id);
        }
    }
    if GAME.own(game) & 8192 != 0 {
        game.call("_advance_pickups", &[]);
    } else {
        pickups(game);
    }
}

fn step(game: &mut Obj, delta: f64) {
    let own = GAME.own(game);
    if !game.get("_to_respawn").to::<AnyArray>().is_empty() {
        game.call("_respawn_the_fallen", &[]);
    }
    #[cfg(feature = "survivors")]
    if !game.get("_clock").is_nil() {
        crate::round_clock::GSSimRoundClock::mystery(game.clone(), delta, obj(game, "_who"));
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
        crate::round_use::pose(game, false);
    }
    game.get("_pre_vy").to::<AnyDictionary>().clear();
    if own & 64 != 0 {
        game.call("_move_players", &[delta.to_variant()]);
    } else {
        movement(game, delta);
    }
    if own & 128 != 0 {
        game.call("_resolve_stomps", &[]);
    } else {
        stomps(game);
    }
    if flag(game, "authoritative") {
        if own & 256 != 0 {
            game.call("_record_trail", &[]);
        } else {
            record(game);
        }
    }
    if own & 512 != 0 {
        game.call("_advance_toys", &[delta.to_variant()]);
    } else {
        toys(game, delta);
    }
    if own & 1024 != 0 {
        game.call("_advance_flashlights", &[]);
    } else {
        flashlights(game);
    }
    if own & 2048 != 0 {
        game.call("_watch_world", &[]);
    } else {
        watch(game);
    }
    if own & 4096 != 0 {
        game.call("_advance_weapons", &[]);
    } else {
        weapons(game);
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
impl INode3D for GSSimMmGame {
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
impl GSSimMmGame {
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
    fn _advance_doors(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_advance_doors");
        crate::round_use::pose(&mut this.upcast(), false);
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
    fn _advance_use(this: Gd<Self>) {
        uses(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _resolve_stomps(this: Gd<Self>) {
        stomps(&this.upcast());
    }
    #[func(gd_self)]
    fn _record_trail(this: Gd<Self>) {
        record(&this.upcast());
    }
    #[func(gd_self)]
    fn _advance_toys(this: Gd<Self>, delta: f64) {
        toys(&this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _advance_weapons(this: Gd<Self>) {
        weapons(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _advance_pickups(this: Gd<Self>) {
        pickups(&mut this.upcast());
    }
}

#[godot_api(secondary)]
impl GSSimMmGame {
    #[func(gd_self)]
    fn toy_aimed(this: Gd<Self>, player: Option<Obj>) -> i64 {
        crate::round_use::aimed(&this.upcast(), player, false)
    }

    #[func(gd_self)]
    fn use_door(this: Gd<Self>, index: i64, by: StringName) -> bool {
        crate::round_use::use_door(&mut this.upcast(), index, by, false)
    }
    #[func(gd_self)]
    fn use_toy(this: Gd<Self>, index: i64, by: StringName) -> bool {
        crate::round_use::use_toy(&this.upcast(), index, by, false)
    }
}
#[godot_api(secondary)]
impl GSSimMmGame {
    #[func(gd_self)]
    fn _move_players(this: Gd<Self>, delta: f64) {
        movement(&mut this.upcast(), delta);
    }
    /// Runs `work` (a mover's step, at `tick`) against the hulls where the mover's own view drew them when the rules ask
    /// (mp_solidplayers_unlag), else as it is.
    #[func(gd_self)]
    fn step_against_view(this: Gd<Self>, id: StringName, tick: i64, work: Callable) {
        crate::hull_step::against(&this.upcast(), &id.to_variant(), tick, || {
            work.call(&[]);
        });
    }
    #[func(gd_self)]
    fn _watch_world(this: Gd<Self>) {
        watch(&this.upcast());
    }
    #[func(gd_self)]
    fn _advance_flashlights(this: Gd<Self>) {
        flashlights(&mut this.upcast());
    }
    /// The trampolines and bounce pads, for every player's movement on both ends: `{velocity, index}` or empty.
    #[func(gd_self)]
    fn _launch(this: Gd<Self>, feet: Vector3, velocity: Vector3) -> VarDictionary {
        toy_box(&this.upcast())
            .map(|mut toys| {
                crate::any_dict::element(&toys.call("launch_for", vslice![feet, velocity]))
            })
            .unwrap_or_default()
    }
    /// A turning roundabout under a person, for their movement on both ends: `{offset, yaw, index}` or empty.
    #[func(gd_self)]
    fn _carry(this: Gd<Self>, feet: Vector3, delta: f64, ground_id: i64) -> VarDictionary {
        toy_box(&this.upcast())
            .map(|mut toys| {
                crate::any_dict::element(&toys.call("carry_for", vslice![feet, delta, ground_id]))
            })
            .unwrap_or_default()
    }
    #[func(gd_self)]
    fn toggle_flashlight(this: Gd<Self>, id: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "toggle_flashlight");
        crate::round_use::controls::light(&mut this.upcast(), &id)
    }
}
