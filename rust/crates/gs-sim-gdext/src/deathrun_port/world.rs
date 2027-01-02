//! Deathrun's round clock, course and roster share a single fixed step. A cover suspends
//! the round but still moves the bodies. The bridge supplies the tick number online.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    Names, Obj, RUNNERS, drive::GSSimDeathrunDrive, side_of, tick::GSSimDeathrunTick,
    watch::GSSimDeathrunWatch,
};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{GeometryInstance3D, INode3D, MeshInstance3D, Node3D};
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
    &[
        "pose_at",
        "pose_at_time",
        "button_for",
        "kill_height",
        "_draw_trap",
    ],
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
        let _entered = crate::stock::entered(&this, "tick_once");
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
        let _entered = crate::stock::entered(&this, "_step");
        step(this.upcast(), delta);
    }
}

#[godot_api(secondary)]
impl GSSimDeathrunTick {
    /// Poses every moving piece of the course `stage` (a `DrCourse`) at `tick`, unless it stands there already.
    #[func]
    fn pose_course(&self, mut stage: Gd<Object>, tick: i64) {
        pose_tick(&mut stage, tick);
    }

    /// The same at `seconds`, between two ticks.
    #[func]
    fn pose_course_at(&self, mut stage: Gd<Object>, seconds: f64) {
        pose_seconds(&mut stage, seconds);
    }

    /// The trap of `stage` whose button is in reach of `eyes` looking along `aim`, or -1.
    #[func]
    fn button_for(
        &self,
        stage: Gd<Object>,
        eyes: Vector3,
        aim: Vector3,
        reach: f64,
        cone: f64,
    ) -> i64 {
        nearest_button(&stage, eyes, aim.normalized_or_zero(), reach, cone).unwrap_or(-1)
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
    let _ = (game, tick, delta);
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
    pose_tick(stage, tick);
}

/// `DrCourse.pose_at`'s own body, for an override that calls its base.
pub(super) fn pose_tick(stage: &mut Obj, tick: i64) {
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
    pose_seconds(stage, seconds);
}

/// `DrCourse.pose_at_time`'s own body: every moving part is posed, and a trap whose tell or readiness changed redrawn.
pub(super) fn pose_seconds(stage: &mut Obj, seconds: f64) {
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
    if changed.is_empty() {
        return;
    }
    let own = COURSE.own(stage) & 16 != 0;
    let traps = stage.get("traps").to::<AnyArray>();
    for row in changed.as_slice().as_chunks::<2>().0 {
        let (lit, ready) = (row[1] & 1 != 0, row[1] & 2 != 0);
        if own {
            stage.call("_draw_trap", vslice![row[0], lit, ready]);
        } else if let Some(trap) = traps.get(row[0] as usize) {
            draw_trap(stage, &mut trap.to(), lit, ready);
        }
    }
}

/// A trap's tell, lit or not, laid over every part of it, and its button's cap in the colour of ready or not. The tell is
/// drawing only, never the parts' poses: a trapdoor that shook would carry whoever stood on it.
fn draw_trap(stage: &Obj, trap: &mut AnyDictionary, lit: bool, ready: bool) {
    let meshes = match trap.get("meshes") {
        Some(known) => known.to::<AnyArray>(),
        None => {
            let mut found = VarArray::new();
            let parts = trap
                .get("parts")
                .map_or_else(crate::any_dict::no_array, |v| v.to::<AnyArray>());
            for part in parts.iter_shared() {
                let Some(node) = part
                    .to::<AnyDictionary>()
                    .get("node")
                    .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
                    .filter(|node| node.is_instance_valid())
                else {
                    continue;
                };
                for mesh in node
                    .find_children_ex("*")
                    .type_("GeometryInstance3D")
                    .owned(false)
                    .done()
                    .iter_shared()
                {
                    found.push(&mesh.to_variant());
                }
                if node.is_class("GeometryInstance3D") {
                    found.push(&node.to_variant());
                }
            }
            put(trap, "meshes", &found.to_variant());
            found.upcast_any_array()
        }
    };
    let overlay = if lit {
        stage.get("_tell_overlay")
    } else {
        Variant::nil()
    };
    for mesh in meshes.iter_shared() {
        if let Ok(mut mesh) = mesh.try_to::<Gd<GeometryInstance3D>>() {
            mesh.set("material_overlay", &overlay);
        }
    }
    let cap = match trap.get("cap") {
        Some(known) => known,
        None => {
            let found = trap
                .get("button")
                .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
                .and_then(|button| button.get_node_or_null("Cap"))
                .to_variant();
            put(trap, "cap", &found);
            found
        }
    };
    if let Ok(mut cap) = cap.try_to::<Gd<MeshInstance3D>>() {
        cap.set(
            "material_override",
            &stage.get(if ready { "_cap_ready" } else { "_cap_spent" }),
        );
    }
}

fn put(trap: &mut AnyDictionary, key: &str, value: &Variant) {
    if let Ok(mut trap) = trap.to_variant().try_to::<VarDictionary>() {
        trap.set(key, value);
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
                .unwrap_or_else(|| crate::any_dict::no_array().to_variant());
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
                crate::fps_state::value::<f64>(&state, "yaw").to_radians() as f32,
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
                .call("button_for", vslice![eyes, aim, reach, cone])
                .to(),
        );
    }
    nearest_button(stage, eyes, aim, reach, cone)
}

/// The trap whose button a player at `eyes` looking along `aim` may press, or -1: the nearest in reach and in the cone.
pub(super) fn nearest_button(
    stage: &Obj,
    eyes: Vector3,
    aim: Vector3,
    reach: f64,
    cone: f64,
) -> Option<i64> {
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
    for row in seen.as_slice().as_chunks::<3>().0 {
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
                game.call("_kill", vslice![player, trap, StringName::from(why)]);
            }
            1 => {
                sent(game, &doc, &id, player, side_of(sides, &id) == RUNNERS);
            }
            4 if whole(game, "phase") >= 2 => {
                game.call("_finish", &[player.to_variant()]);
            }
            5 => {
                let runs = side_of(sides, &id) == RUNNERS;
                asked(
                    game,
                    stage,
                    watch,
                    player,
                    runs,
                    Vector2i::new(tick as i32, window as i32),
                );
            }
            _ => {}
        }
    }
}

/// A teleport already moved them inside their own tick; what is left for the server is a stand-in, which carries on from
/// the point nearest where it landed, never one it has already passed.
fn sent(game: &mut Obj, doc: &AnyDictionary, id: &Variant, mut player: Obj, runs: bool) {
    player.set("teleported", &false.to_variant());
    if !flag(&player, "is_bot") {
        return;
    }
    let names = Names::new();
    let Some(mut drive) = obj(game, "_bot_table")
        .or_else(|| game.call("_bot_native", &[]).try_to().ok())
        .and_then(|table| table.get("_drive").try_to::<Gd<GSSimDeathrunDrive>>().ok())
    else {
        return;
    };
    let Some(feet) = names
        .state(&player)
        .map(|state| state.get("position").to::<Vector3>())
    else {
        godot_error!("deathrun: a stand-in sent on has no state: {id}");
        return;
    };
    let entity = names.entity(&player);
    let from = if runs {
        drive.bind().goal(entity)
    } else {
        drive.bind().here(entity)
    };
    let points = doc
        .get(if runs { "route" } else { "walkway" })
        .map_or_else(crate::any_dict::no_array, |v| v.to::<AnyArray>());
    let mut best = from;
    let mut nearest = f32::INFINITY;
    for index in from.max(0) as usize..points.len() {
        let Some(at) = points.at(index).to::<AnyDictionary>().get("at") else {
            continue;
        };
        let distance = at.to::<Vector3>().distance_to(feet);
        if distance < nearest {
            nearest = distance;
            best = index as i64;
        }
    }
    if runs {
        drive.bind_mut().set_goal(entity, best);
    } else {
        drive.bind_mut().set_here(entity, best);
    }
}

/// What a course whose own script answers (`lethal_at`, `trap_around`, `in_finish`) does to `player`. `when` is the tick
/// and how many ticks a trap keeps the credit for a fall.
fn asked(
    game: &mut Obj,
    stage: &mut Obj,
    watch: &mut Watch,
    player: Obj,
    runs: bool,
    when: Vector2i,
) {
    let names = Names::new();
    let Some(mut state) = names.state(&player) else {
        return;
    };
    let tick = i64::from(when.x);
    let entity = names.entity(&player);
    let at = state.get("position");
    let near: i64 = stage.call("trap_around", vslice![at, tick]).to();
    if near >= 0 {
        watch.bind_mut().note(entity, near as i32, tick);
    }
    let crouched = state.call("is_crouched", &[]);
    let lethal: i64 = stage.call("lethal_at", vslice![at, crouched, tick]).to();
    // DrCourse.KILLED_BY_COURSE.
    if lethal >= 0 {
        game.call("_kill", vslice![player, lethal, StringName::from("trap")]);
    } else if lethal == -2 {
        let trap = watch.bind().credited(entity, tick, i64::from(when.y));
        game.call("_kill", vslice![player, trap, StringName::from("pit")]);
    } else if runs && stage.call("in_finish", &[at]).booleanize() && whole(game, "phase") >= 2 {
        game.call("_finish", &[player.to_variant()]);
    }
}

fn weapons(game: &mut Obj, stage: Option<&Obj>, players: &AnyDictionary) {
    crate::round_clock::GSSimRoundClock::grace(game.clone());
    if game.get("combat").is_nil() || whole(game, "phase") < 2 {
        return;
    }
    if let Some(mut layer) = obj(game, "weapon_layer") {
        #[cfg(feature = "weapon")]
        crate::weapon_ticks::arena::tick(&mut layer);
        #[cfg(not(feature = "weapon"))]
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
    if let Some(mut host) = obj(&game, "spectate") {
        crate::spectate_camera::host::controls::step_host(&mut host, tick);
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

#[godot_api(secondary)]
impl GSSimDeathrunGameNode {
    #[func(gd_self)]
    fn toggle_flashlight(this: Gd<Self>, id: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "toggle_flashlight");
        crate::round_use::controls::light(&mut this.upcast(), &id)
    }
}
