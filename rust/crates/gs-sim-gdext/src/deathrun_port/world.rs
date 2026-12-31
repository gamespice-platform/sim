//! Deathrun's round clock, course and roster share a single fixed step. A cover suspends
//! the round but still moves the bodies. The bridge supplies the tick number online.
use super::{
    Names, Obj, drive::GSSimDeathrunDrive, tick::GSSimDeathrunTick, watch::GSSimDeathrunWatch,
};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{INode3D, Node3D};
use godot::prelude::*;
type Watch = Gd<GSSimDeathrunWatch>;
static GAME: Stock = Stock::new(
    "dr_game.gd",
    &[
        "_step",
        "_step_bodies_only",
        "_drive_bots",
        "_advance_buttons",
        "_watch_course",
        "_advance_weapons",
        "_advance_flashlights",
        "_advance_toys",
        "tick_once",
        "simulate",
    ],
);
static COURSE: Stock = Stock::new(
    "dr_course.gd",
    &["pose_at", "pose_at_time", "button_for", "kill_height"],
);
static PLAYER: Stock = Stock::new("dr_player.gd", &["eye_position", "aim_direction"]);

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimDeathrunGameNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimDeathrunGameNode {
    fn physics_process(&mut self, delta: f64) {
        let mut game = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if !flag(&game, "authoritative")
            || game.get("match_node").is_nil()
            || flag(&game, "external_tick")
        {
            return;
        }
        if GAME.own(&game) & 512 != 0 {
            game.call("simulate", &[delta.to_variant()]);
        } else {
            simulate(game, delta);
        }
    }
}

#[godot_api]
impl GSSimDeathrunGameNode {
    #[func(gd_self)]
    fn simulate(this: Gd<Self>, delta: f64) {
        simulate(this.upcast(), delta);
    }
    #[func(gd_self)]
    fn tick_once(this: Gd<Self>, tick: i64) {
        tick_once(this.upcast(), tick);
    }
    #[func(gd_self)]
    fn _advance_toys(this: Gd<Self>, delta: f64) {
        let mut game = this.upcast::<Object>();
        let players = game.get("players").to();
        let watch =
            obj(&game, "_watch").and_then(|wrapper| wrapper.get("_native").try_to::<Watch>().ok());
        toys(&mut game, &players, watch, delta);
    }
    #[func(gd_self)]
    fn _step(this: Gd<Self>, delta: f64) {
        step(this.upcast(), delta);
    }
}

fn simulate(mut game: Obj, delta: f64) {
    let tick = whole(&game, "_tick") + 1;
    game.set("_tick", &tick.to_variant());
    let hold = game.get("hold_clock").to::<Callable>();
    if hold.is_valid() && hold.callv(&VarArray::new()).booleanize() {
        if GAME.own(&game) & 2 != 0 {
            game.call("_step_bodies_only", &[delta.to_variant()]);
        } else {
            walk(&mut game, tick, delta);
        }
    } else {
        step(game, delta);
    }
}

pub(crate) fn tick_once(mut game: Obj, tick: i64) {
    if GAME.own(&game) & 256 != 0 {
        game.call("tick_once", &[tick.to_variant()]);
        return;
    }
    if game.get("match_node").is_nil() {
        return;
    }
    game.set("_tick", &tick.to_variant());
    let delta = 1.0 / whole(&game, "tick_rate").max(1) as f64;
    step(game, delta);
}

fn singles(game: &mut Obj, tick: i64, delta: f64) {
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
    super::player::singles(game, tick, delta);
    #[cfg(not(all(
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
    )))]
    game.call("_on_walks_asked", &[delta.to_variant()]);
}
fn walk(game: &mut Obj, tick: i64, delta: f64) {
    let Some(mut seats) = obj(game, "_rows") else {
        return;
    };
    let players = game.get("players");
    if flag(&seats, "_stale")
        || seats.get("_seated").to::<AnyArray>().len() != players.to::<AnyDictionary>().len()
    {
        seats.call("_setup_seats", &[players]);
    }
    let Some(rows) = obj(&seats, "_rows") else {
        singles(game, tick, delta);
        return;
    };
    let Ok(ticker) = game.get("_movement").try_to::<Gd<GSSimDeathrunTick>>() else {
        return;
    };
    let able = flag(&seats, "_usable") && ticker.bind().can_step(game.clone(), rows.clone());
    if able != flag(&seats, "_taken") {
        seats.call("_on_taken", &[able.to_variant()]);
    }
    if able {
        GSSimDeathrunTick::step_rows(
            ticker,
            game.clone(),
            rows,
            seats.get("_ids").to(),
            tick,
            delta,
        );
    } else {
        singles(game, tick, delta);
    }
}

pub(crate) fn pose(stage: &mut Obj, tick: i64) {
    if COURSE.own(stage) & 1 != 0 {
        stage.call("pose_at", &[tick.to_variant()]);
        return;
    }
    if whole(stage, "_posed_tick") == tick {
        return;
    }
    let seconds = tick as f64 / whole(stage, "tick_rate").max(1) as f64;
    pose_at_time(stage, seconds);
    stage.set("_posed_tick", &tick.to_variant());
}

pub(crate) fn pose_at_time(stage: &mut Obj, seconds: f64) {
    if COURSE.own(stage) & 2 != 0 {
        stage.call("pose_at_time", &[seconds.to_variant()]);
        return;
    }
    stage.set("_posed_time", &seconds.to_variant());
    stage.set("_posed_tick", &i32::MIN.to_variant());
    let size = Vector2i::new(
        stage.get("pieces").to::<AnyArray>().len() as i32,
        stage.get("traps").to::<AnyArray>().len() as i32,
    );
    if stage.get("_tables_for").to::<Vector2i>() != size {
        stage.call("_write_tables", &[]);
    }
    let Ok(mut table) = stage
        .get("_pose_table")
        .try_to::<Gd<crate::deathrun::GSSimCoursePose>>()
    else {
        return;
    };
    let changed = table.bind_mut().pose(
        seconds,
        stage.get("fired").to(),
        whole(stage, "tick_rate").max(1),
    );
    for row in changed.as_slice().chunks_exact(2) {
        stage.call(
            "_draw_trap",
            &vslice![row[0], row[1] & 1 != 0, row[1] & 2 != 0],
        );
    }
}

fn bots(game: &mut Obj, stage: &Obj, tick: i64, players: &AnyDictionary, sides: &AnyDictionary) {
    let Some(mut table) =
        obj(game, "_bot_table").or_else(|| game.call("_bot_native", &[]).try_to().ok())
    else {
        return;
    };
    let Ok(mut drive) = table.get("_drive").try_to::<Gd<GSSimDeathrunDrive>>() else {
        return;
    };
    if whole(&table, "_begun") != tick {
        table.set("_begun", &tick.to_variant());
        if !godot::global::is_same(&stage.get("doc"), &table.get("_doc")) {
            let route = stage
                .get("doc")
                .to::<AnyDictionary>()
                .get("route")
                .unwrap_or_else(|| AnyArray::new().to_variant());
            table.call("_build_route", &[route]);
            table.call("_build_course", &[stage.to_variant()]);
        }
        if let Some(profile) = obj(game, "_dr_bot_profile")
            .or_else(|| game.call("_bind_bot_profile", &[]).try_to().ok())
        {
            drive.bind_mut().begin_for(
                game.clone().cast::<Node3D>(),
                profile,
                num(game, "_usual_reaction"),
                1.6,
                stage.get("_route_table").try_to().ok(),
                stage.get("fired").to(),
                whole(&table, "_mask"),
            );
        }
    }
    let when = whole(game, "phase").min(2);
    let left = drive
        .bind_mut()
        .drive(players.clone(), sides.clone(), when, whole(&table, "_own"));
    if left.is_empty() {
        return;
    }
    let ids = players.keys_array();
    for &index in left.as_slice() {
        let id = ids.at(index as usize);
        if let Some(player) = players.get(&id) {
            game.call("_on_bot_asked", &[id, player]);
        }
    }
}

pub(super) fn button(stage: &mut Obj, player: &Obj, config: &Obj) -> Option<i64> {
    let state = Names::new().state(player)?;
    let eyes = if PLAYER.own(player) & 1 != 0 {
        player.clone().call("eye_position", &[]).to()
    } else {
        state.get("position").to::<Vector3>() + Vector3::UP * 1.6
    };
    let aim = if PLAYER.own(player) & 2 != 0 {
        player.clone().call("aim_direction", &[]).to()
    } else {
        -Basis::from_euler(
            EulerOrder::YXZ,
            Vector3::new(
                num(&state, "pitch").to_radians() as f32,
                num(&state, "yaw").to_radians() as f32,
                0.0,
            ),
        )
        .col_c()
    };
    let reach = num(config, "button_reach");
    let cone = num(config, "button_cone");
    if COURSE.own(stage) & 4 != 0 {
        return Some(
            stage
                .call("button_for", &vslice![eyes, aim, reach, cone])
                .to(),
        );
    }
    let mut best = -1;
    let mut nearest = f32::INFINITY;
    for (index, row) in stage
        .get("traps")
        .to::<AnyArray>()
        .iter_shared()
        .enumerate()
    {
        let spec = row.to::<AnyDictionary>().get("spec")?.to::<AnyDictionary>();
        let at = spec
            .get("button")?
            .to::<AnyDictionary>()
            .get("at")?
            .to::<Vector3>();
        let to = at + Vector3::UP * 1.05 - eyes;
        let distance = to.length();
        if distance > reach as f32
            || distance >= nearest
            || (distance > 0.3 && aim.dot(to / distance) < cone as f32)
        {
            continue;
        }
        nearest = distance;
        best = index as i64;
    }
    Some(best)
}

fn buttons(
    game: &mut Obj,
    stage: &mut Obj,
    watch: &mut Watch,
    players: &AnyDictionary,
    sides: &AnyDictionary,
) {
    let pressing = watch.bind_mut().presses(players.clone(), sides.clone());
    if pressing.is_empty() {
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let ids = players.keys_array();
    for &seat in pressing.as_slice() {
        let id = ids.at(seat as usize);
        if let Some(player) = players.get(&id).and_then(|p| p.try_to::<Obj>().ok())
            && let Some(index) = button(stage, &player, &config).filter(|i| *i >= 0)
        {
            game.call("press", &[index.to_variant(), id]);
        }
    }
}

fn course(
    game: &mut Obj,
    stage: &mut Obj,
    watch: &mut Watch,
    tick: i64,
    players: &AnyDictionary,
    sides: &AnyDictionary,
) {
    let doc = stage.get("doc").to::<AnyDictionary>();
    if doc.is_empty() || whole(game, "phase") == 0 {
        return;
    }
    let height = if COURSE.own(stage) & 8 != 0 {
        stage.call("kill_height", &[]).to()
    } else {
        doc.get("kill_height")
            .map_or(-12.0, |v| crate::game_frame::float(&v))
    };
    let rate = whole(stage, "tick_rate").max(1) as i32;
    let seen = watch.bind_mut().look(
        players.clone(),
        sides.clone(),
        stage.get("_trap_table").try_to().ok(),
        stage.get("_zone_table").try_to().ok(),
        stage.get("fired").to(),
        Vector2i::new(tick as i32, rate),
        height,
        flag(stage, "_own_watch"),
    );
    if seen.is_empty() {
        return;
    }
    let ids = players.keys_array();
    let names = Names::new();
    let window = obj(game, "config").map_or(0, |config| {
        (num(&config, "credit_seconds") * whole(game, "tick_rate") as f64) as i64
    });
    for row in seen.as_slice().chunks_exact(3) {
        if whole(game, "phase") == 0 {
            return;
        }
        let id = ids.at(row[0] as usize);
        let Some(player) = players
            .get(&id)
            .and_then(|v| v.try_to::<Obj>().ok())
            .filter(|p| names.plays(p))
        else {
            continue;
        };
        match row[1] {
            0 | 2 | 3 => {
                let trap = if row[1] == 2 {
                    row[2]
                } else {
                    watch
                        .bind_mut()
                        .credited(names.entity(&player), tick, window)
                };
                let why = match row[1] {
                    0 => "fell",
                    2 => "trap",
                    _ => "pit",
                };
                game.call("_kill", &vslice![player, trap, StringName::from(why)]);
            }
            1 => {
                game.call("_on_sent", &vslice![id, player]);
            }
            4 if whole(game, "phase") >= 2 => {
                game.call("_finish", &[player.to_variant()]);
            }
            5 => {
                game.call("_on_course_asked", &vslice![id, player]);
            }
            _ => {}
        }
    }
}

fn weapons(game: &mut Obj, stage: Option<&Obj>, players: &AnyDictionary) {
    crate::round_clock::GSSimRoundClock::grace(game.clone());
    if game.get("combat").is_nil() || whole(game, "phase") < 2 {
        return;
    }
    if let Some(mut layer) = obj(game, "weapon_layer") {
        layer.call("tick", &[]);
    }
    let Some(mut physics) = obj(game, "physics") else {
        return;
    };
    let shooters = crate::sides::GSSimSides::new_gd()
        .bind()
        .armed(players.clone(), StringName::from("at_end"));
    let toys = stage
        .filter(|_| flag(game, "authoritative"))
        .and_then(|stage| obj(stage, "toys"));
    let mask = physics
        .call("layer_mask", &[StringName::from("world").to_variant()])
        .to();
    crate::armed_turn::GSSimArmedTurn {}.run(
        game.clone(),
        shooters.upcast_any_array(),
        toys,
        mask,
        flag(game, "_own_command"),
    );
}

fn toys(game: &mut Obj, players: &AnyDictionary, watch: Option<Watch>, delta: f64) {
    let Some(mut toys) = obj(game, "stage").and_then(|stage| obj(&stage, "toys")) else {
        return;
    };
    if toys.call("count", &[]).to::<i64>() == 0 {
        return;
    }
    if game.get("_toy_push").is_nil() {
        if let Some(watch) = watch {
            watch.bind().push_toys(players.clone(), toys.clone());
        }
    } else {
        game.call("_on_push_asked", &[]);
    }
    crate::toy_box::advance(&mut toys, delta);
}

fn step(mut game: Obj, delta: f64) {
    let own = GAME.own(&game);
    if own & 1 != 0 {
        game.call("_step", &[delta.to_variant()]);
        return;
    }
    let tick = whole(&game, "_tick");
    let players = game.get("players").to::<AnyDictionary>();
    let sides = game.get("sides").to::<AnyDictionary>();
    let who = crate::sides::GSSimSides::new_gd();
    crate::round_clock::GSSimRoundClock::deathrun(game.clone(), delta, Some(who.upcast()));
    let mut stage = obj(&game, "stage");
    if let Some(stage) = stage.as_mut() {
        pose(stage, tick);
        if own & 4 != 0 {
            game.call("_drive_bots", &[]);
        } else {
            bots(&mut game, stage, tick, &players, &sides);
        }
    }
    walk(&mut game, tick, delta);
    let mut watch =
        obj(&game, "_watch").and_then(|wrapper| wrapper.get("_native").try_to::<Watch>().ok());
    let authority = flag(&game, "authoritative");
    if authority {
        if own & 64 != 0 {
            game.call("_advance_flashlights", &[]);
        } else if let Some(watch) = watch.as_mut() {
            let id = game
                .get("course_doc")
                .to::<AnyDictionary>()
                .get("id")
                .map(|v| v.stringify())
                .unwrap_or_default();
            let again = game.get("_flashlight_course") != id.to_variant();
            if again || game.get("flashlight_config").is_nil() {
                game.call("_bind_course_light", &[id.to_variant()]);
            }
            watch
                .bind()
                .light(players.clone(), flag(&game, "_starts_lit"), again);
        }
    }
    if let (Some(stage), Some(watch)) = (stage.as_mut(), watch.as_mut()) {
        if own & 8 != 0 {
            game.call("_advance_buttons", &[]);
        } else {
            buttons(&mut game, stage, watch, &players, &sides);
        }
        if own & 16 != 0 {
            game.call("_watch_course", &[]);
        } else {
            course(&mut game, stage, watch, tick, &players, &sides);
        }
    }
    if own & 32 != 0 {
        game.call("_advance_weapons", &[]);
    } else {
        weapons(&mut game, stage.as_ref(), &players);
    }
    if authority {
        if own & 128 != 0 {
            game.call("_advance_toys", &[delta.to_variant()]);
        } else {
            toys(&mut game, &players, watch, delta);
        }
    }
    if let Some(combat) = obj(&game, "combat") {
        crate::gs_combat::healths::tick_all(combat.get("_healths").to(), tick, delta);
    }
    if let Some(host) = obj(&game, "spectate")
        && let Some(manager) = obj(&host, "manager")
        && let Some(mut native) = obj(&manager, "native")
    {
        let walk = if native.get("_walk").is_nil() {
            native.call("ready", &[])
        } else {
            native.get("_walk")
        };
        if let Ok(walk) = walk.try_to::<Gd<crate::spectate::GSSimSpectate>>() {
            crate::spectate::GSSimSpectate::advance(walk, manager, tick);
        }
    }
    let playable = if authority {
        players.len() >= 2
    } else {
        flag(&game, "remote_playable")
    };
    if (playable || whole(&game, "phase") != 0)
        && let Some(matched) = obj(&game, "match_node")
    {
        crate::match_tick::tick(&matched, tick);
    }
}
