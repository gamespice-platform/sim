//! How the stock AI brain moves its body: the path point it walks to, the crowd it keeps apart from, the turn of its view,
//! and the walk it keeps up between thoughts. A hook the brain's own class overrides is called; everything else is here.

use godot::classes::{Engine, Node, Node3D};
use godot::prelude::*;
use gs_sim_npcai::{chance, steer};

use super::avoid::GSSimNpcAiAvoid;
use super::sched::{self, GSSimNpcAiSched};
use super::{character, npc};
use crate::crowd::GSSimCrowdGrid;
use crate::gs_npc::director;
use crate::names::{alive, held, names, read, read_array, write};
use crate::npc_steer::{face_any, godot_vec, halt_any, math, step_any};
use crate::stock::Stock;

const NOWHERE: Vector3 = director::NOWHERE;

names!(Keys {
    all_npcs,
    armed_npcs,
    asked_goal = "_asked_goal",
    avoid_find = "_find_avoider",
    avoid_node = "_avoid_node",
    avoid_probe = "_avoid_probe",
    avoid_steer = "steer",
    cap_tier0_paths,
    character,
    config,
    context,
    crowd = "_crowd",
    crowd_director = "_director",
    crowd_for = "_crowd_for",
    cruise = "_cruise",
    cruise_between_thinks,
    cruise_dest = "_cruise_dest",
    cruise_on = "_cruise_on",
    cruise_speed = "_cruise_speed",
    cruise_to = "_cruise_to",
    cruising = "_cruising",
    delta,
    director,
    enabled,
    face,
    facing_at_tick = "_facing_at_tick",
    frame = "_frame",
    game,
    grid,
    halt,
    instance_id,
    live_crowd = "_live_crowd",
    los_cache_ticks,
    los_max_tier,
    los_to = "_los_to",
    los_until = "_los_until",
    los_val = "_los_val",
    native = "_native",
    neighbours,
    node,
    now,
    npc,
    npcs_near,
    path,
    path_cache_ticks,
    path_denied = "_path_denied",
    path_goal = "_path_goal",
    path_reuse_dev_m,
    path_reuse_goal_m,
    path_reuse_m,
    path_reuse_thoughts,
    path_toward,
    pg_goal = "_pg_goal",
    pg_to = "_pg_to",
    pg_until = "_pg_until",
    pr_at = "_pr_at",
    pr_from = "_pr_from",
    pr_goal = "_pr_goal",
    pr_index = "_pr_index",
    pr_left = "_pr_left",
    pr_to = "_pr_to",
    progress_at = "_progress_at",
    progress_since = "_progress_since",
    radius,
    scheduler,
    seed,
    separation,
    spaced_direction = "_spaced_direction",
    stamp = "_stamp",
    steer_along_path,
    steer_body = "_steer_body",
    steer_goal = "_steer_goal",
    steer_toward,
    steer_with_spacing,
    step_delta = "_step_delta",
    strafe_period = "_strafe_period",
    strafe_period_seed = "_strafe_period_seed",
    strafe_period_set = "_strafe_period_set",
    stuck_seconds,
    thinking = "_thinking",
    tick,
    timed = "_timed",
    walk = "_walk",
    watch_progress = "_watch_progress",
    waypoint = "_waypoint",
    world_now = "_world_now",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const CRUISE: u32 = 1;
const STEER_TOWARD: u32 = 1 << 1;
const STEER_ALONG_PATH: u32 = 1 << 2;
const STEER_WITH_SPACING: u32 = 1 << 3;
const FACE: u32 = 1 << 4;
const HALT: u32 = 1 << 5;
const SEPARATION: u32 = 1 << 6;
const SPACED_DIRECTION: u32 = 1 << 7;
const NEIGHBOURS: u32 = 1 << 8;
const PATH_GOAL: u32 = 1 << 9;
const ASKED_GOAL: u32 = 1 << 10;
const WORLD_NOW: u32 = 1 << 11;
const STEER_BODY: u32 = 1 << 12;
const WATCH_PROGRESS: u32 = 1 << 13;
const STEER_GOAL: u32 = 1 << 14;

/// Two spacings of the widest crowd that asks, so a query reads at most nine cells.
const CROWD_CELL: f64 = 4.0;

static ROSTER: Stock = Stock::new("gs_npc_spawner.gd", &["all_npcs"]);
/// The sandbox's director: its NPCs are props, listed in its game's `armed_npcs`.
static SANDBOX: Stock = Stock::new("playlot_npc_world.gd", &["npcs_near", "all_npcs"]);

static BRAIN: Stock = Stock::new(
    "gs_npc_ai_brain.gd",
    &[
        "_cruise",
        "steer_toward",
        "steer_along_path",
        "steer_with_spacing",
        "face",
        "halt",
        "separation",
        "_spaced_direction",
        "neighbours",
        "_path_goal",
        "_asked_goal",
        "_world_now",
        "_steer_body",
        "_watch_progress",
        "_steer_goal",
    ],
);

static AVOIDER: Stock = Stock::new("gs_npc_ai_avoidance.gd", &["steer"]);

fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
}

/// How far apart two points are on the floor.
pub(crate) fn flat_length(v: Vector3) -> f64 {
    f64::from(flat(v).length())
}

/// The brain's npc, while it lives.
fn living(k: &Keys, b: &Gd<Object>) -> Option<Gd<Object>> {
    held::<Object>(b, &k.npc).filter(npc::is_alive)
}

fn vector(v: Variant) -> Vector3 {
    v.try_to().unwrap_or(NOWHERE)
}

/// The right hand of a body facing `forward`, where a stacked pair is pushed to.
pub(crate) fn right_of(forward: Vector3) -> Vector3 {
    Vector3::new(-forward.z, 0.0, forward.x)
}

// The hooks: the class's own when it has one, the stock one here otherwise.

/// `_cruise(delta)`.
pub(crate) fn cruise(b: &Gd<Object>, delta: f64) {
    KEYS.with(|k| {
        if BRAIN.own(b) & CRUISE != 0 {
            b.clone().call(&k.cruise, &[delta.to_variant()]);
        } else {
            cruise_here(k, b, delta);
        }
    });
}

/// The thought starts: what it steers from here on is what is kept up after it.
pub(crate) fn stop_cruise(b: &Gd<Object>) {
    KEYS.with(|k| write(&mut b.clone(), &k.cruise_on, false));
}

/// `steer_toward(to, speed, delta)`.
pub(crate) fn steer_toward(b: &Gd<Object>, to: Vector3, speed: f64, delta: f64) {
    KEYS.with(|k| toward(k, b, to, speed, delta));
}

fn toward(k: &Keys, b: &Gd<Object>, to: Vector3, speed: f64, delta: f64) {
    if BRAIN.own(b) & STEER_TOWARD != 0 {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "crowd",
            feature = "brain",
            feature = "survivors",
            feature = "threat"
        ))]
        if crate::zz::pack_brain::steer_toward(b, to, speed) {
            return;
        }
        b.clone().call(
            &k.steer_toward,
            &[to.to_variant(), speed.to_variant(), delta.to_variant()],
        );
    } else {
        toward_here(k, b, to, speed, delta);
    }
}

/// `steer_along_path(to, speed, delta)`.
pub(crate) fn steer_along_path(b: &Gd<Object>, to: Vector3, speed: f64, delta: f64) {
    KEYS.with(|k| {
        if BRAIN.own(b) & STEER_ALONG_PATH != 0 {
            b.clone().call(
                &k.steer_along_path,
                &[to.to_variant(), speed.to_variant(), delta.to_variant()],
            );
        } else {
            along_path_here(k, b, to, speed, delta);
        }
    });
}

/// `steer_with_spacing(to, speed, delta, spacing)`.
pub(crate) fn steer_with_spacing(
    b: &Gd<Object>,
    to: Vector3,
    speed: f64,
    delta: f64,
    spacing: f64,
) {
    KEYS.with(|k| {
        if BRAIN.own(b) & STEER_WITH_SPACING != 0 {
            b.clone().call(
                &k.steer_with_spacing,
                &[
                    to.to_variant(),
                    speed.to_variant(),
                    delta.to_variant(),
                    spacing.to_variant(),
                ],
            );
        } else {
            spacing_here(k, b, to, speed, delta, spacing);
        }
    });
}

/// `face(direction)`.
pub(crate) fn face(b: &Gd<Object>, direction: Vector3) {
    KEYS.with(|k| turn_to(k, b, direction));
}

fn turn_to(k: &Keys, b: &Gd<Object>, direction: Vector3) {
    if BRAIN.own(b) & FACE != 0 {
        b.clone().call(&k.face, &[direction.to_variant()]);
    } else {
        face_here(k, b, direction);
    }
}

/// The next corner on the way to `to`, or `NOWHERE` while a path is owed.
pub(crate) fn goal_for(b: &Gd<Object>, to: Vector3) -> Vector3 {
    KEYS.with(|k| steer_goal(k, b, to))
}

/// The brain's obstacle avoider, when one is on.
pub(crate) fn avoider_of(b: &Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| avoider(k, b))
}

/// `halt()`.
pub(crate) fn halt(b: &Gd<Object>) {
    KEYS.with(|k| {
        if BRAIN.own(b) & HALT != 0 {
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "crowd",
                feature = "brain",
                feature = "survivors",
                feature = "threat"
            ))]
            if crate::zz::pack_brain::halt(b) {
                return;
            }
            b.clone().call(&k.halt, &[]);
        } else {
            halt_here(k, b);
        }
    });
}

/// `separation(here, spacing, right)`.
pub(crate) fn separation(b: &Gd<Object>, here: Vector3, spacing: f64, right: Vector3) -> Vector3 {
    KEYS.with(|k| apart(k, b, here, spacing, right))
}

fn apart(k: &Keys, b: &Gd<Object>, here: Vector3, spacing: f64, right: Vector3) -> Vector3 {
    if BRAIN.own(b) & SEPARATION != 0 {
        let args = [here.to_variant(), spacing.to_variant(), right.to_variant()];
        return b
            .clone()
            .call(&k.separation, &args)
            .try_to()
            .unwrap_or_default();
    }
    separation_here(k, b, here, spacing, right)
}

/// `_world_now()`: the director's clock, or the brain's own.
pub(crate) fn world_now(b: &Gd<Object>) -> f64 {
    KEYS.with(|k| {
        if BRAIN.own(b) & WORLD_NOW != 0 {
            return b
                .clone()
                .call(&k.world_now, &[])
                .try_to_relaxed()
                .unwrap_or(0.0);
        }
        world_now_here(k, b)
    })
}

fn world_now_here(k: &Keys, b: &Gd<Object>) -> f64 {
    held::<Object>(b, &k.director)
        .and_then(|d| director::now(&d))
        .or_else(|| held::<Object>(b, &k.context).map(|c| read(&c, &k.now)))
        .unwrap_or(0.0)
}

// The stock bodies.

fn cruise_here(k: &Keys, b: &Gd<Object>, delta: f64) {
    if !read::<bool>(b, &k.cruise_between_thinks) || !read::<bool>(b, &k.cruise_on) {
        return;
    }
    let Some(npc) = living(k, b) else {
        return;
    };
    let mut me = b.clone();
    let here = npc::position(&npc);
    let mut to: Vector3 = read(b, &k.cruise_to);
    let mut far = flat_length(to - here);
    let dest: Vector3 = read(b, &k.cruise_dest);
    if far < 1.0 && dest != NOWHERE && flat_length(dest - here) > 1.5 {
        let next = path_goal(k, b, dest);
        if next != NOWHERE {
            write(&mut me, &k.cruise_to, next);
            to = next;
            far = flat_length(to - here);
        }
    }
    if far < 0.3 {
        return;
    }
    write(&mut me, &k.cruising, true);
    toward(k, b, to, read(b, &k.cruise_speed), delta);
    write(&mut me, &k.cruising, false);
}

fn toward_here(k: &Keys, b: &Gd<Object>, to: Vector3, speed: f64, delta: f64) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains_move::toward(b, to, speed) {
        return;
    }
    let mut me = b.clone();
    let delta = if read::<bool>(b, &k.thinking) {
        read(b, &k.step_delta)
    } else {
        delta
    };
    if !read::<bool>(b, &k.cruising) {
        write(&mut me, &k.cruise_on, true);
        write(&mut me, &k.cruise_to, to);
        write(&mut me, &k.cruise_speed, speed);
        write(&mut me, &k.cruise_dest, NOWHERE);
    }
    let Some(npc) = living(k, b) else {
        return;
    };
    if BRAIN.own(b) & STEER_BODY != 0 {
        me.call(
            &k.steer_body,
            &[to.to_variant(), speed.to_variant(), delta.to_variant()],
        );
        return;
    }
    let Some(body) = held::<Node>(&npc, &k.node) else {
        return;
    };
    let way = step_any(body, to, speed, delta, false);
    if way != Vector3::ZERO {
        turn_to(k, b, way);
    }
}

fn along_path_here(k: &Keys, b: &Gd<Object>, to: Vector3, speed: f64, delta: f64) {
    if living(k, b).is_none() {
        return;
    }
    let mut me = b.clone();
    let goal = steer_goal(k, b, to);
    write(&mut me, &k.cruise_dest, to);
    if goal == NOWHERE {
        return;
    }
    toward(k, b, goal, speed, delta);
    write(&mut me, &k.cruise_dest, to);
}

fn spacing_here(k: &Keys, b: &Gd<Object>, to: Vector3, speed: f64, delta: f64, spacing: f64) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains_move::spacing(b, to, speed, spacing) {
        return;
    }
    let Some(npc) = living(k, b) else {
        return;
    };
    let mut me = b.clone();
    let goal = steer_goal(k, b, to);
    if goal == NOWHERE {
        write(&mut me, &k.cruise_dest, to);
        return;
    }
    let here = npc::position(&npc);
    let mut direction = spaced_direction(k, b, &npc, here, goal, spacing);
    if direction.length() < 0.001 {
        return;
    }
    if let Some(avoider) = avoider(k, b) {
        let safe = avoid(k, b, &avoider, &npc, direction.normalized() * speed as f32);
        if safe.length() > 0.001 {
            direction = safe.normalized();
        }
    }
    toward(k, b, here + direction * 4.0, speed, delta);
    write(&mut me, &k.cruise_to, goal);
    write(&mut me, &k.cruise_dest, to);
    watch_progress(k, b, here, to);
}

fn spaced_direction(
    k: &Keys,
    b: &Gd<Object>,
    npc: &Gd<Object>,
    here: Vector3,
    goal: Vector3,
    spacing: f64,
) -> Vector3 {
    if BRAIN.own(b) & SPACED_DIRECTION != 0 {
        let args = [here.to_variant(), goal.to_variant(), spacing.to_variant()];
        return b
            .clone()
            .call(&k.spaced_direction, &args)
            .try_to()
            .unwrap_or_default();
    }
    spaced_here(k, b, npc, here, goal, spacing)
}

fn spaced_here(
    k: &Keys,
    b: &Gd<Object>,
    npc: &Gd<Object>,
    here: Vector3,
    goal: Vector3,
    spacing: f64,
) -> Vector3 {
    let forward = npc::facing(npc);
    // A brain with a `separation` or `neighbours` of its own is spaced by that.
    if BRAIN.own(b) & (SEPARATION | NEIGHBOURS) == 0
        && let Some(grid) = crowd(k, b)
    {
        let found =
            grid.bind()
                .spaced_direction(read(npc, &k.instance_id), here, goal, spacing, forward);
        if found != NOWHERE {
            return found;
        }
    }
    let push = apart(k, b, here, spacing, right_of(forward));
    godot_vec(steer::spaced(math(here), math(goal), math(push)))
}

fn separation_here(
    k: &Keys,
    b: &Gd<Object>,
    here: Vector3,
    spacing: f64,
    right: Vector3,
) -> Vector3 {
    if BRAIN.own(b) & NEIGHBOURS == 0
        && let Some(npc) = living(k, b)
        && let Some(grid) = crowd(k, b)
    {
        let id = read(&npc, &k.instance_id);
        return grid
            .bind()
            .separation_of(id, here, spacing, spacing * 2.0, right);
    }
    let others = neighbours(k, b, spacing);
    let others = others.iter().map(|&v| math(v));
    godot_vec(steer::separate(math(here), others, spacing, math(right)))
}

fn neighbours(k: &Keys, b: &Gd<Object>, radius: f64) -> Vec<Vector3> {
    if BRAIN.own(b) & NEIGHBOURS != 0 {
        let found = b.clone().call(&k.neighbours, &[radius.to_variant()]);
        let found = found
            .try_to_relaxed::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        return found
            .iter_shared()
            .filter_map(|v| v.try_to().ok())
            .collect();
    }
    neighbours_here(k, b, radius)
}

fn neighbours_here(k: &Keys, b: &Gd<Object>, radius: f64) -> Vec<Vector3> {
    let (Some(npc), Some(mut director)) = (living(k, b), held::<Object>(b, &k.director)) else {
        return Vec::new();
    };
    if !director.has_method(&k.npcs_near) {
        return Vec::new();
    }
    static SPAWNER: Stock = Stock::new("gs_npc_spawner.gd", &["npcs_near"]);
    if SPAWNER.extends(&director) && SPAWNER.own(&director) == 0 {
        let here = npc::position(&npc);
        let me = read::<i64>(&npc, &k.instance_id);
        return npc::living(&director)
            .into_iter()
            .filter(|other| read::<i64>(other, &k.instance_id) != me)
            .map(|other| npc::position(&other))
            .filter(|at| f64::from(here.distance_to(*at)) <= radius * 2.)
            .collect();
    }
    if SANDBOX.extends(&director) && SANDBOX.own(&director) == 0 {
        let here = npc::position(&npc);
        let me = read::<i64>(&npc, &k.instance_id);
        return armed(k, &director)
            .into_iter()
            .filter(|(at, _)| f64::from(at.distance_to(here)) <= radius * 2.0)
            .filter(|(_, other)| read::<i64>(other, &k.instance_id) != me)
            .map(|(_, other)| npc::position(&other))
            .collect();
    }
    let args = [
        npc::position(&npc).to_variant(),
        (radius * 2.0).to_variant(),
    ];
    let Ok(found) = director
        .call(&k.npcs_near, &args)
        .try_to_relaxed::<AnyArray>()
    else {
        return Vec::new();
    };
    let me: i64 = read(&npc, &k.instance_id);
    found
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Object>>().ok())
        .filter(|o| read::<i64>(o, &k.instance_id) != me)
        .map(|o| npc::position(&o))
        .collect()
}

/// The armed NPCs of a sandbox director's game, each with where its entity stands.
fn armed(k: &Keys, director: &Gd<Object>) -> Vec<(Vector3, Gd<Object>)> {
    let Some(game) = held::<Object>(director, &k.game) else {
        return Vec::new();
    };
    read_array(&game, &k.armed_npcs)
        .iter_shared()
        .filter_map(|entity| entity.try_to::<Gd<Object>>().ok())
        .filter(Gd::is_instance_valid)
        .filter_map(|entity| entity.try_cast::<Node3D>().ok())
        .filter_map(|entity| Some((entity.get_global_position(), alive(&entity, &k.npc)?)))
        .collect()
}

/// The grid of everybody the brain's director runs, filled once a tick for all of them.
fn crowd(k: &Keys, b: &Gd<Object>) -> Option<Gd<GSSimCrowdGrid>> {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if let Some(grid) = crate::zz::brains_move::crowd(b) {
        return Some(grid);
    }
    let director = held::<Object>(b, &k.director);
    if director != held::<Object>(b, &k.crowd_for) {
        static MOTION: Stock = Stock::new("gs_npc_ai_brain_motion.gd", &["_live_crowd"]);
        if !MOTION.extends(b) || MOTION.own(b) != 0 {
            b.clone().call(&k.live_crowd, &[]);
        } else {
            let mut brain = b.clone();
            brain.set(&k.crowd_for, &director.to_variant());
            let crowd = director.as_ref().and_then(crowd_of);
            brain.set(&k.crowd, &crowd.to_variant());
        }
    }
    refilled(k, &held(b, &k.crowd)?)
}

fn crowd_of(director: &Gd<Object>) -> Option<Gd<Object>> {
    let mut director = director.clone();
    if director.has_meta("gs_npc_ai_crowd") {
        return director.get_meta("gs_npc_ai_crowd").try_to().ok();
    }
    if !director.has_method("all_npcs") {
        return None;
    }
    let mut class = crate::zz_tick::global("GSNpcAiCrowd")?;
    let mut crowd = class.call("new", &[]).try_to::<Gd<Object>>().ok()?;
    crowd.set("_director", &director.to_variant());
    crowd.set("_timed", &director.has_method("now").to_variant());
    director.set_meta("gs_npc_ai_crowd", &crowd.to_variant());
    Some(crowd)
}

pub(super) fn director_service(
    brain: &Gd<Object>,
    method: &'static str,
    meta: &'static str,
) -> Option<Gd<Object>> {
    static MOTION: Stock = Stock::new(
        "gs_npc_ai_brain_motion.gd",
        &["_find_sounds", "_find_heatmap"],
    );
    if !MOTION.extends(brain) || MOTION.own(brain) != 0 {
        return brain.clone().call(method, &[]).try_to().ok();
    }
    let director = crate::game_frame::obj(brain, "director")?;
    if !director.has_meta(meta) {
        return None;
    }
    director.get_meta(meta).try_to().ok()
}

/// `GSNpcAiCrowd`'s grid for this tick: filled at the first ask after its director's clock moves, or in a new physics
/// frame when it has none.
fn refilled(k: &Keys, crowd: &Gd<Object>) -> Option<Gd<GSSimCrowdGrid>> {
    let director = held::<Object>(crowd, &k.crowd_director)?;
    let grid = held::<GSSimCrowdGrid>(crowd, &k.grid);
    let mut me = crowd.clone();
    let fresh = if read::<bool>(crowd, &k.timed) {
        let now = director::now(&director).unwrap_or(0.0);
        let fresh = now == read::<f64>(crowd, &k.stamp);
        write(&mut me, &k.stamp, now);
        fresh
    } else {
        let frame = Engine::singleton().get_physics_frames() as i64;
        let fresh = frame == read::<i64>(crowd, &k.frame);
        write(&mut me, &k.frame, frame);
        fresh
    };
    let mut grid = match grid {
        Some(grid) if fresh => return Some(grid),
        Some(grid) => grid,
        None => {
            let mut made = GSSimCrowdGrid::new_gd();
            made.bind_mut().setup(CROWD_CELL);
            write(&mut me, &k.grid, made.clone());
            made
        }
    };
    let rows: Vec<(i64, Vector3)> = everyone(k, director)
        .iter()
        .map(|npc| (read(npc, &k.instance_id), npc::position(npc)))
        .collect();
    grid.bind_mut().refill(&rows);
    Some(grid)
}

/// The living NPCs `director` lists; one that is no stock spawner is asked.
fn everyone(k: &Keys, mut director: Gd<Object>) -> Vec<Gd<Object>> {
    if ROSTER.own(&director) == 0 {
        return npc::living(&director);
    }
    if SANDBOX.extends(&director) && SANDBOX.own(&director) == 0 {
        return armed(k, &director)
            .into_iter()
            .map(|(_, npc)| npc)
            .filter(npc::is_alive)
            .collect();
    }
    let all = director.call(&k.all_npcs, &[]);
    all.try_to::<AnyArray>()
        .unwrap_or_else(|_| crate::any_dict::no_array())
        .iter_shared()
        .filter_map(|npc| npc.try_to::<Gd<Object>>().ok())
        .filter(npc::is_alive)
        .collect()
}

/// The avoidance node, looked for now and then while there is none.
fn avoider(k: &Keys, b: &Gd<Object>) -> Option<Gd<Object>> {
    let on =
        |node: &Gd<Object>| held::<Object>(node, &k.config).is_some_and(|c| read(&c, &k.enabled));
    if let Some(node) = held::<Object>(b, &k.avoid_node) {
        return Some(node).filter(on);
    }
    let mut me = b.clone();
    let left = read::<i64>(b, &k.avoid_probe) - 1;
    if left > 0 {
        write(&mut me, &k.avoid_probe, left);
        return None;
    }
    write(&mut me, &k.avoid_probe, 60_i64);
    static FIND: Stock = Stock::new("gs_npc_ai_brain_motion.gd", &["_find_avoider"]);
    let found = if FIND.extends(b) && FIND.own(b) == 0 {
        super::think::service("npc_ai_avoidance", &AVOIDER)
    } else {
        me.call(&k.avoid_find, &[])
    };
    me.set(&k.avoid_node, &found);
    held::<Object>(b, &k.avoid_node).filter(on)
}

fn avoid(
    k: &Keys,
    b: &Gd<Object>,
    avoider: &Gd<Object>,
    npc: &Gd<Object>,
    want: Vector3,
) -> Vector3 {
    let tier = clockwork(k, b).map_or(0, |(_, _, gate)| {
        gate.map_or(0, |g| g.bind().tier_of(b.clone()))
    });
    let key = npc.get(&k.instance_id);
    if AVOIDER.own(avoider) == 0
        && let Some(native) = held::<GSSimNpcAiAvoid>(avoider, &k.native)
        && let Some(config) = held::<Object>(avoider, &k.config)
    {
        let (radius, tick) = (read(&config, &k.radius), read(avoider, &k.tick));
        return GSSimNpcAiAvoid::steer(native, key, npc.clone(), want, tier, radius, tick);
    }
    let args = [key, npc.to_variant(), want.to_variant(), tier.to_variant()];
    avoider
        .clone()
        .call(&k.avoid_steer, &args)
        .try_to()
        .unwrap_or(want)
}

type Clockwork = (Gd<Object>, Gd<Object>, Option<Gd<GSSimNpcAiSched>>);

/// The brain's scheduler, its config and its native half; none while it is switched off.
fn clockwork(k: &Keys, b: &Gd<Object>) -> Option<Clockwork> {
    let sched = held::<Object>(b, &k.scheduler)?;
    let config = held::<Object>(&sched, &k.config)?;
    if !read::<bool>(&config, &k.enabled) {
        return None;
    }
    let gate = held(&sched, &k.walk);
    Some((sched, config, gate))
}

/// Where to walk now to end up at `to`: the path's next point, `to` itself with no path, nowhere while a path is owed.
fn steer_goal(k: &Keys, b: &Gd<Object>, to: Vector3) -> Vector3 {
    if BRAIN.own(b) & STEER_GOAL != 0 {
        return vector(b.clone().call(&k.steer_goal, &[to.to_variant()]));
    }
    steer_goal_here(k, b, to)
}

fn steer_goal_here(k: &Keys, b: &Gd<Object>, to: Vector3) -> Vector3 {
    let goal = path_goal(k, b, to);
    if goal != NOWHERE {
        return goal;
    }
    if read::<bool>(b, &k.path_denied) {
        read(b, &k.waypoint)
    } else {
        to
    }
}

fn path_goal(k: &Keys, b: &Gd<Object>, to: Vector3) -> Vector3 {
    if BRAIN.own(b) & PATH_GOAL != 0 {
        return vector(b.clone().call(&k.path_goal, &[to.to_variant()]));
    }
    path_goal_here(k, b, to)
}

fn path_goal_here(k: &Keys, b: &Gd<Object>, to: Vector3) -> Vector3 {
    let mut me = b.clone();
    write(&mut me, &k.path_denied, false);
    let Some(director) = held::<Object>(b, &k.director) else {
        return NOWHERE;
    };
    if !director.has_method(&k.path_toward) {
        return NOWHERE;
    }
    let Some((sched, config, Some(gate))) = clockwork(k, b) else {
        return asked_goal(k, b, &director, to);
    };
    let tier = gate.bind().tier_of(b.clone());
    if tier == 0 && !read::<bool>(&config, &k.cap_tier0_paths) {
        return asked_goal(k, b, &director, to);
    }
    let tick: i64 = read(&sched, &k.tick);
    let reuse: f64 = read(&config, &k.path_reuse_m);
    let was: Vector3 = read(b, &k.pg_to);
    if tick < read(b, &k.pg_until) && f64::from(was.distance_squared_to(to)) <= reuse * reuse {
        sched::count(&sched, "cache_hits", 1);
        return read(b, &k.pg_goal);
    }
    if !gate.bind().take_path_slot() {
        write(&mut me, &k.path_denied, true);
        return NOWHERE;
    }
    let goal = ask(k, b, &director, to);
    if tier > 0 {
        write(&mut me, &k.pg_to, to);
        write(&mut me, &k.pg_goal, goal);
        write(
            &mut me,
            &k.pg_until,
            tick + read::<i64>(&config, &k.path_cache_ticks),
        );
    }
    goal
}

/// The director's answer, kept as the last waypoint.
fn ask(k: &Keys, b: &Gd<Object>, director: &Gd<Object>, to: Vector3) -> Vector3 {
    let (Some(npc), Some(path)) = (held::<Object>(b, &k.npc), held::<Object>(b, &k.path)) else {
        return NOWHERE;
    };
    let found = director::path_toward(director, &npc, &path, to).unwrap_or(NOWHERE);
    if found != NOWHERE {
        write(&mut b.clone(), &k.waypoint, found);
    }
    found
}

fn asked_goal(k: &Keys, b: &Gd<Object>, director: &Gd<Object>, to: Vector3) -> Vector3 {
    if BRAIN.own(b) & ASKED_GOAL != 0 {
        return vector(b.clone().call(&k.asked_goal, &[to.to_variant()]));
    }
    asked_here(k, b, director, to)
}

/// The same waypoint again for a few thoughts, while neither the goal nor the body moved off it.
fn asked_here(k: &Keys, b: &Gd<Object>, director: &Gd<Object>, to: Vector3) -> Vector3 {
    let thoughts: i64 = read(b, &k.path_reuse_thoughts);
    let (Some(npc), Some(path)) = (held::<Object>(b, &k.npc), held::<Object>(b, &k.path)) else {
        return NOWHERE;
    };
    if thoughts <= 0 {
        return ask(k, b, director, to);
    }
    let mut me = b.clone();
    let here = npc::position(&npc);
    let left: i64 = read(b, &k.pr_left);
    if left > 0 && !director::finished(&path) {
        let (index, at, arrive) = director::progress(&path);
        let goal: Vector3 = read(b, &k.pr_goal);
        let close = |key: &StringName, to: Vector3, most: &StringName| {
            f64::from(read::<Vector3>(b, key).distance_to(to)) <= read::<f64>(b, most)
        };
        if index == read::<i64>(b, &k.pr_index)
            && at == read::<f64>(b, &k.pr_at)
            && close(&k.pr_to, to, &k.path_reuse_goal_m)
            && close(&k.pr_from, here, &k.path_reuse_dev_m)
            && flat_length(goal - here) > arrive
        {
            write(&mut me, &k.pr_left, left - 1);
            write(&mut me, &k.waypoint, goal);
            return goal;
        }
    }
    let goal = ask(k, b, director, to);
    write(&mut me, &k.pr_left, 0_i64);
    if goal != NOWHERE && !director::finished(&path) {
        let (index, at, _) = director::progress(&path);
        write(&mut me, &k.pr_left, thoughts);
        write(&mut me, &k.pr_to, to);
        write(&mut me, &k.pr_from, here);
        write(&mut me, &k.pr_goal, goal);
        write(&mut me, &k.pr_index, index);
        write(&mut me, &k.pr_at, at);
    }
    goal
}

/// A body that has not moved for `stuck_seconds` on its way walks straight at the goal for a while.
fn watch_progress(k: &Keys, b: &Gd<Object>, here: Vector3, to: Vector3) {
    if BRAIN.own(b) & WATCH_PROGRESS != 0 {
        b.clone()
            .call(&k.watch_progress, &[here.to_variant(), to.to_variant()]);
    } else {
        watch_progress_here(k, b, here, to);
    }
}

fn watch_progress_here(k: &Keys, b: &Gd<Object>, here: Vector3, to: Vector3) {
    let mut me = b.clone();
    let now = world_now(b);
    let at: Vector3 = read(b, &k.progress_at);
    if at != NOWHERE && flat_length(here - at) <= 0.5 && flat_length(to - here) >= 2.0 {
        if now - read::<f64>(b, &k.progress_since) < read::<f64>(b, &k.stuck_seconds) {
            return;
        }
        if let Some(path) = held::<Object>(b, &k.path) {
            director::go_rough(&path, now + 4.0);
        }
    }
    write(&mut me, &k.progress_at, here);
    write(&mut me, &k.progress_since, now);
}

fn halt_here(k: &Keys, b: &Gd<Object>) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains_move::halt(b) {
        return;
    }
    write(&mut b.clone(), &k.cruise_on, false);
    if let Some(body) = living(k, b).and_then(|npc| held::<Node>(&npc, &k.node)) {
        halt_any(body);
    }
}

fn face_here(k: &Keys, b: &Gd<Object>, direction: Vector3) {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "crowd",
        feature = "brain",
        feature = "survivors",
        feature = "threat"
    ))]
    if crate::zz::brains_move::face(b, direction) {
        return;
    }
    let Some(npc) = living(k, b) else {
        return;
    };
    let Some(body) = held::<Node>(&npc, &k.node) else {
        return;
    };
    let delta = held::<Object>(b, &k.context).map_or(0.0, |c| read::<f64>(&c, &k.delta));
    let who = held::<Object>(b, &k.character).filter(|_| delta > 0.0);
    let Some(who) = who else {
        face_any(body, direction);
        return;
    };
    let wanted = flat(direction);
    if !wanted.is_finite() || wanted.length_squared() < 1e-6 {
        return;
    }
    let from: Vector3 = read(b, &k.facing_at_tick);
    let from = if from.length_squared() > 1e-4 {
        from
    } else {
        npc::facing(&npc)
    };
    face_any(
        body,
        character::turn_view(&who, from, wanted.normalized(), delta),
    );
}

/// `strafe_period()`: seconds one side of its strafe lasts, its own for each npc.
pub(crate) fn strafe_period(b: &Gd<Object>) -> f64 {
    KEYS.with(|k| {
        let seed: i64 = held::<Object>(b, &k.npc).map_or(0, |n| read(&n, &k.seed));
        if read::<bool>(b, &k.strafe_period_set) && read::<i64>(b, &k.strafe_period_seed) == seed {
            return read(b, &k.strafe_period);
        }
        let period = 2.5 + 2.0 * chance::unit(seed, 4421);
        let mut me = b.clone();
        write(&mut me, &k.strafe_period, period);
        write(&mut me, &k.strafe_period_seed, seed);
        write(&mut me, &k.strafe_period_set, true);
        period
    })
}

/// The stock movement of `GSNpcAiBrain`, for script: a brain's own hook reaches it through `super`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiMotion {}

#[godot_api]
impl GSSimNpcAiMotion {
    #[func]
    fn cruise(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNpcAiMotion.cruise");
        KEYS.with(|k| cruise_here(k, &brain, delta));
    }

    #[func]
    fn steer_toward(&self, brain: Gd<Object>, to: Vector3, speed: f64, delta: f64) {
        crate::calls::hit("GSSimNpcAiMotion.steer_toward");
        KEYS.with(|k| toward_here(k, &brain, to, speed, delta));
    }

    #[func]
    fn steer_along_path(&self, brain: Gd<Object>, to: Vector3, speed: f64, delta: f64) {
        crate::calls::hit("GSSimNpcAiMotion.steer_along_path");
        KEYS.with(|k| along_path_here(k, &brain, to, speed, delta));
    }

    #[func]
    fn steer_with_spacing(
        &self,
        brain: Gd<Object>,
        to: Vector3,
        speed: f64,
        delta: f64,
        spacing: f64,
    ) {
        crate::calls::hit("GSSimNpcAiMotion.steer_with_spacing");
        KEYS.with(|k| spacing_here(k, &brain, to, speed, delta, spacing));
    }

    #[func]
    fn spaced_direction(
        &self,
        brain: Gd<Object>,
        here: Vector3,
        goal: Vector3,
        spacing: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcAiMotion.spaced_direction");
        KEYS.with(|k| {
            held::<Object>(&brain, &k.npc).map_or(Vector3::ZERO, |npc| {
                spaced_here(k, &brain, &npc, here, goal, spacing)
            })
        })
    }

    #[func]
    fn separation(
        &self,
        brain: Gd<Object>,
        here: Vector3,
        spacing: f64,
        right: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcAiMotion.separation");
        KEYS.with(|k| separation_here(k, &brain, here, spacing, right))
    }

    /// `GSNpcAiCrowd.separation`; zero while its director is gone.
    #[func]
    fn crowd_separation(
        &self,
        crowd: Gd<Object>,
        id: i64,
        here: Vector3,
        spacing: f64,
        right: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcAiMotion.crowd_separation");
        KEYS.with(|k| refilled(k, &crowd))
            .map_or(Vector3::ZERO, |grid| {
                grid.bind()
                    .separation_of(id, here, spacing, spacing * 2.0, right)
            })
    }

    /// `GSNpcAiCrowd.spaced_direction`; `Vector3.INF` while its director is gone.
    #[func]
    fn crowd_spaced(
        &self,
        crowd: Gd<Object>,
        id: i64,
        here: Vector3,
        goal: Vector3,
        spacing: f64,
        forward: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcAiMotion.crowd_spaced");
        KEYS.with(|k| refilled(k, &crowd)).map_or(NOWHERE, |grid| {
            grid.bind()
                .spaced_direction(id, here, goal, spacing, forward)
        })
    }

    #[func]
    fn neighbours(&self, brain: Gd<Object>, radius: f64) -> VarArray {
        crate::calls::hit("GSSimNpcAiMotion.neighbours");
        KEYS.with(|k| {
            neighbours_here(k, &brain, radius)
                .iter()
                .map(|v| v.to_variant())
                .collect()
        })
    }

    #[func]
    fn path_goal(&self, brain: Gd<Object>, to: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcAiMotion.path_goal");
        KEYS.with(|k| path_goal_here(k, &brain, to))
    }

    #[func]
    fn asked_goal(&self, brain: Gd<Object>, to: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcAiMotion.asked_goal");
        KEYS.with(|k| {
            held::<Object>(&brain, &k.director).map_or(NOWHERE, |d| asked_here(k, &brain, &d, to))
        })
    }

    #[func]
    fn world_now(&self, brain: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimNpcAiMotion.world_now");
        KEYS.with(|k| world_now_here(k, &brain))
    }

    #[func]
    fn face(&self, brain: Gd<Object>, direction: Vector3) {
        crate::calls::hit("GSSimNpcAiMotion.face");
        KEYS.with(|k| face_here(k, &brain, direction));
    }

    #[func]
    fn halt(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimNpcAiMotion.halt");
        KEYS.with(|k| halt_here(k, &brain));
    }

    /// `_steer_goal`.
    #[func]
    fn steer_goal(&self, brain: Gd<Object>, to: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcAiMotion.steer_goal");
        KEYS.with(|k| steer_goal_here(k, &brain, to))
    }

    /// `_watch_progress`.
    #[func]
    fn watch_progress(&self, brain: Gd<Object>, here: Vector3, to: Vector3) {
        crate::calls::hit("GSSimNpcAiMotion.watch_progress");
        KEYS.with(|k| watch_progress_here(k, &brain, here, to));
    }

    /// `_avoider`: the avoidance node while it is switched on.
    #[func]
    fn avoider(&self, brain: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimNpcAiMotion.avoider");
        KEYS.with(|k| avoider(k, &brain))
    }

    #[func]
    fn strafe_period(&self, brain: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimNpcAiMotion.strafe_period");
        strafe_period(&brain)
    }

    /// `line_clear`: the last answer for a few ticks, no for a brain too calm to look, else the game's own `compute`.
    #[func]
    fn line_clear(&self, brain: Gd<Object>, to: Vector3, compute: Callable) -> bool {
        crate::calls::hit("GSSimNpcAiMotion.line_clear");
        KEYS.with(|k| {
            let Some((sched, config, gate)) = clockwork(k, &brain) else {
                return compute.call(&[]).booleanize();
            };
            let tier = gate.map_or(0, |g| g.bind().tier_of(brain.clone()));
            if tier > read::<i64>(&config, &k.los_max_tier) {
                sched::count(&sched, "los_blocked", 1);
                return false;
            }
            let tick: i64 = read(&sched, &k.tick);
            let was: Vector3 = read(&brain, &k.los_to);
            if tick < read(&brain, &k.los_until) && was.distance_squared_to(to) <= 1.0 {
                sched::count(&sched, "cache_hits", 1);
                return read(&brain, &k.los_val);
            }
            let clear = compute.call(&[]).booleanize();
            let mut me = brain.clone();
            write(&mut me, &k.los_val, clear);
            write(&mut me, &k.los_to, to);
            write(
                &mut me,
                &k.los_until,
                tick + read::<i64>(&config, &k.los_cache_ticks),
            );
            sched::count(&sched, "los_hits", 1);
            clear
        })
    }
}
