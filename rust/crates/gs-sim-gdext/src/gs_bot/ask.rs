//! `GSBotBrain._think_ask`: a whole think asked of the mind for one brain, the style's way to a vantage point
//! included. `_shot_speed`, `_style_vantage` and `_body_rest` are called by name only when a class has its own, but
//! for `_body_rest`, which walks where the mind has no nav to walk on.

use super::finish::{self, T_SCRIPT, Think};
use super::{sync, walked};
use crate::brain::GSSimBotMind;
use crate::brain_think::{Asked, flag, stage};
use crate::names::{held, names, read};
use crate::stock::Stock;
use godot::prelude::*;

static BRAIN: Stock = Stock::new("gs_bot_brain.gd", &["_shot_speed", "_style_vantage"]);
const OWN_SPEED: u32 = 1;
const OWN_VANTAGE: u32 = 1 << 1;
static WORLD: Stock = Stock::new("gs_bot_world.gd", &["projectile_speed"]);

/// `GSBotBrain.B_ROW`.
const ROW: usize = 28;
/// `GSBotClock.Q_WAYPOINTS` and `Q_PROJECTILE`.
const Q_WAYPOINTS: i64 = 11;
const Q_PROJECTILE: i64 = 15;

names!(Names {
    active,
    aim,
    aim_height,
    air_jump_ready,
    dest,
    face,
    goal,
    grounded,
    health,
    magazine,
    pitch,
    position,
    projectile_speed,
    projectile_speed_fn,
    sight_callable,
    style,
    urgent,
    velocity,
    wall_running,
    waypoints,
    yaw,
    body_rest = "_body_rest",
    climb = "_climb",
    counter = "_counter",
    last_seen_vel = "_last_seen_vel",
    mind = "_mind",
    rng = "_rng",
    shot_speed = "_shot_speed",
    style_vantage = "_style_vantage",
    waypoint = "_waypoint",
});

thread_local! {
    static NAMES: Names = Names::default();
}

type Obj = Gd<Object>;

/// What a think is asked with besides its bodies: the profile, the step, whether it may look the floor over and
/// whether it may walk.
pub(crate) struct Ask<'a> {
    pub p: &'a Obj,
    pub dt: f64,
    pub looks: bool,
    pub ways: bool,
}

/// `GSBotBrain._think_ask`: its T_* word. `told` is the answer when the call asked it already.
pub(crate) fn ask(
    brain: &mut Obj,
    t: &Think,
    with: &Ask,
    told: Option<&[f64]>,
    out: &mut Obj,
) -> i64 {
    NAMES.with(|k| ask_with(k, brain, t, with, told, out).unwrap_or(T_SCRIPT))
}

fn ask_with(
    k: &Names,
    brain: &mut Obj,
    t: &Think,
    with: &Ask,
    told: Option<&[f64]>,
    out: &mut Obj,
) -> Option<i64> {
    let mut mind: Gd<GSSimBotMind> = held(brain, &k.mind)?;
    let aim: Obj = held(brain, &k.aim)?;
    let mut style: Obj = held(brain, &k.style)?;
    let rng: Obj = held(brain, &k.rng)?;
    let mut q = question(k, brain, t, with, &style)?;
    let since = finish::since(brain);
    let (yaw, pitch) = (num(&aim, &k.yaw), num(&aim, &k.pitch));
    let counter = num(&rng, &k.counter);
    let mut r = [0.0f64; ROW];
    let mut have = false;
    if let Some(told) = told
        && told.len() == ROW
    {
        r.copy_from_slice(told);
        have = true;
    }
    loop {
        if !have {
            let drawn = style_counter(k, &style);
            q.style_counter = drawn as i64;
            r = mind.bind_mut().think_core(&q, yaw, pitch, counter, drawn);
        }
        have = false;
        if r[0] != stage::VANTAGE {
            break;
        }
        if q.flags & flag::STYLE != 0 {
            walked::style_told(&mut style, r[8], r[9], r[10]);
        }
        if !vantage(brain, t, point(&r[17..20])) {
            q.flags &= !flag::STYLE; // nowhere to go: the rest of the think, without a phase
        }
    }
    let did = finish::taken(brain, t, since, q.flags, &r, out);
    if did != T_SCRIPT {
        return Some(did);
    }
    let args = [
        t.me.to_variant(),
        t.seen.map_or_else(Variant::nil, ToGodot::to_variant),
        t.world(),
        with.p.to_variant(),
        t.now.to_variant(),
        with.dt.to_variant(),
        PackedFloat64Array::from(&r[..]).to_variant(),
        out.to_variant(),
    ];
    brain.call(&k.body_rest, &args).try_to().ok()
}

/// What the mind is asked: the enemy in sight and the goal it may be pressing, or the way it is going.
fn question(
    k: &Names,
    brain: &mut Obj,
    t: &Think,
    with: &Ask,
    style: &Obj,
) -> Option<Asked<'static>> {
    let mut goal: Obj = held(brain, &k.goal)?;
    let mut me = t.me.clone();
    let here: Vector3 = read(&me, &k.position);
    let dest: Vector3 = read(&goal, &k.dest);
    let free = dest == Vector3::INF;
    let presses = sync::presses_on(&mut goal);
    let urgent = read::<bool>(&goal, &k.urgent);
    let active = read::<bool>(style, &k.active);
    let bit = |on: bool, value: i64| if on { value } else { 0 };
    let mut q = Asked {
        flags: bit(read(&me, &k.grounded), flag::GROUNDED)
            | bit(read(&me, &k.wall_running), flag::WALL_RUNNING)
            | bit(read(&me, &k.air_jump_ready), flag::AIR_JUMP_READY)
            | bit(brain.get(&k.climb).object_id().is_some(), flag::RIDING)
            | bit(with.ways, flag::WAYS),
        mode: -1,
        eye: sync::eye(&mut me),
        here,
        velocity: read(&me, &k.velocity),
        to: dest,
        a: read(&goal, &k.face),
        b: read(brain, &k.last_seen_vel),
        c: Vector3::ZERO,
        style_counter: 0,
        now: t.now,
        dt: with.dt,
        projectile_speed: 0.0,
        health: num(&me, &k.health),
        magazine: num(&me, &k.magazine),
        cover: None,
    };
    if let Some(seen) = t.seen {
        q.flags |= flag::SEEN
            | bit(urgent && !free, flag::GOING)
            | bit(presses, flag::PRESS)
            | bit(active && !urgent && !presses, flag::STYLE);
        q.projectile_speed = shot_speed(k, brain, t);
        q.c = read(seen, &k.position);
        q.a = q.c + Vector3::UP * num(seen, &k.aim_height) as f32;
        q.b = read(seen, &k.velocity);
        return Some(q);
    }
    let tethered = urgent || sync::strays(&mut goal, here) || presses;
    if free {
        q.to = read(brain, &k.waypoint);
    }
    q.mode = sync::calm_mode(brain, q.to, with.p, t.now, with.looks);
    q.flags |= bit(with.looks, flag::FETCH)
        | bit(tethered, flag::TETHERED)
        | bit(active, flag::STYLE)
        | bit(active && free && !tethered, flag::FREE);
    Some(q)
}

/// `GSBotBrain._shot_speed`: the speed of what `t.me` fires, 0 for a bullet.
fn shot_speed(k: &Names, brain: &mut Obj, t: &Think) -> f64 {
    let me = t.me.to_variant();
    if BRAIN.own(brain) & OWN_SPEED != 0 {
        return float(&brain.call(&k.shot_speed, &[me, t.world()]));
    }
    let Some(mut world) = t.world.clone() else {
        return 0.0;
    };
    let since = finish::since(brain);
    let speed = if WORLD.own(&world) != 0 {
        float(&world.call(&k.projectile_speed, &[me]))
    } else {
        let hook: Callable = read(&world, &k.projectile_speed_fn);
        if hook.is_valid() {
            float(&hook.call(&[me]))
        } else {
            0.0
        }
    };
    finish::timed(brain, Q_PROJECTILE, since);
    speed
}

/// `GSBotBrain._style_vantage`: whether the style found a place to go to, away from `from`.
pub(crate) fn vantage(brain: &mut Obj, t: &Think, from: Vector3) -> bool {
    NAMES.with(|k| {
        if BRAIN.own(brain) & OWN_VANTAGE != 0 {
            let args = [
                t.me.to_variant(),
                t.world(),
                t.now.to_variant(),
                from.to_variant(),
            ];
            return brain.call(&k.style_vantage, &args).booleanize();
        }
        stock_vantage(k, brain, t, from).unwrap_or(false)
    })
}

/// [`vantage`] for a brain without its own, or one that calls its parent's.
pub(crate) fn own_vantage(brain: &Obj, t: &Think, from: Vector3) -> bool {
    NAMES.with(|k| stock_vantage(k, brain, t, from).unwrap_or(false))
}

fn stock_vantage(k: &Names, brain: &Obj, t: &Think, from: Vector3) -> Option<bool> {
    let mut mind: Gd<GSSimBotMind> = held(brain, &k.mind)?;
    let mut style: Obj = held(brain, &k.style)?;
    let mut world = t.world.clone()?;
    let since = finish::since(brain);
    let points: PackedVector3Array = world.call(&k.waypoints, &[]).try_to().unwrap_or_default();
    finish::timed(brain, Q_WAYPOINTS, since);
    let los: Callable = world.call(&k.sight_callable, &[]).try_to().ok()?;
    let here: Vector3 = read(t.me, &k.position);
    let drawn = style_counter(k, &style) as i64;
    let r = mind
        .bind_mut()
        .style_vantage(points, los, here, from, t.now, drawn);
    let r = r.as_slice();
    walked::style_told(&mut style, r[1], r[2], r[3]);
    Some(r[0] > 0.0)
}

/// Where the style's own stream stands.
fn style_counter(k: &Names, style: &Obj) -> f64 {
    held::<Object>(style, &k.rng).map_or(0.0, |rng| num(&rng, &k.counter))
}

fn num(of: &Obj, name: &StringName) -> f64 {
    float(&of.get(name))
}

fn float(v: &Variant) -> f64 {
    v.try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn point(r: &[f64]) -> Vector3 {
    Vector3::new(r[0] as f32, r[1] as f32, r[2] as f32)
}
