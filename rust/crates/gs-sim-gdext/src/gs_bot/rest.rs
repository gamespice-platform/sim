//! `GSBotBrain._body_rest`: the walks a think leaves to the brain. Roaming between waypoints and goals, the way along
//! a route, the turn that goes with it and the way into cover. What a class has of its own is called by name.

mod api;

use super::finish::{self, Think};
use super::{sensed, sync, walked};
use crate::brain::GSSimBotMind;
use crate::brain_think::stage;
use crate::names::{held, names, read, write};
use crate::sense::GSSimBotSenses;
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_brain::fight;
use gs_sim_brain::num::Vec2;

static BRAIN: Stock = Stock::new(
    "gs_bot_brain.gd",
    &[
        "_roam",
        "_toward",
        "_set_move",
        "_drift",
        "_style_look",
        "_style_cover",
        "_style_hide",
        "_style_legs",
        "_road_sync",
    ],
);
const OWN_ROAM: u32 = 1;
const OWN_TOWARD: u32 = 1 << 1;
const OWN_SET_MOVE: u32 = 1 << 2;
const OWN_DRIFT: u32 = 1 << 3;
const OWN_LOOK: u32 = 1 << 4;
const OWN_COVER: u32 = 1 << 5;
const OWN_HIDE: u32 = 1 << 6;
const OWN_LEGS: u32 = 1 << 7;
const OWN_ROAD: u32 = 1 << 8;
static GOAL: Stock = Stock::new("gs_bot_goal.gd", &["arrived"]);

/// `GSBotBrain.T_ACTED`.
const ACTED: i64 = 1;
/// `GSBotBrain.H_LOOKED`, in the answer's flags.
const LOOKED: i64 = 256;
/// `GSBotClock`'s parts.
const Q_WAYPOINTS: i64 = 11;
const A_ROAM: i64 = 21;
const A_WALK: i64 = 23;
const A_TOWARD: i64 = 24;
const A_TURN: i64 = 25;
/// `GSSimBotMind.roam`'s modes.
const TO_WAYPOINT: i64 = 0;
const TO_POST: i64 = 1;
const TO_URGENT: i64 = 2;
/// `GSSimBotMind.steer_step`'s modes.
const WALK: i64 = 0;
const HOLD: i64 = 1;
/// What `GSSimBotMind.waypoint` found.
const NOWHERE: i64 = 0;
const KNOWN: i64 = 2;
const HUNT: i64 = 3;
/// A look at a point, and one along the legs.
const LOOK_POINT: i64 = 1;
const LOOK_LEGS: i64 = 2;
/// `GSSimBotMind.style_hide` walked there itself.
const WALKED: i64 = 1;
/// `GSBotGoal`'s ARRIVED_HEIGHT and ARRIVED.
const ARRIVED_HEIGHT: f64 = 1.5;
const ARRIVED: f32 = 2.0;
/// How near a waypoint is reached, metres on the ground.
const REACHED: f32 = 2.0;
/// A bot with nowhere to go looks about this fast, deg/s.
const LOOK_ABOUT: f64 = 40.0;

names!(Names {
    aim,
    arrived,
    bodies = "_bodies",
    bodies_at = "_bodies_at",
    climb = "_climb",
    corners_native,
    counter = "_counter",
    cover_crouch,
    dest,
    drift = "_drift",
    face,
    fetch = "_fetch",
    floor_looked = "_floor_looked",
    glance,
    glance_hand_to = "_glance_hand_to",
    glance_held = "_glance_held",
    goal,
    id,
    kind,
    known_enemy = "_known_enemy",
    label,
    legs = "_style_legs",
    look = "_style_look",
    map_knowledge,
    mem_dirty = "_mem_dirty",
    mind = "_mind",
    move_ = "move",
    n = "_n",
    nearest_enemy = "_nearest_enemy",
    now = "_now",
    picks_native,
    pitch,
    position,
    prediction,
    profile,
    rng = "_rng",
    road_dirty = "_road_dirty",
    road_goal = "_road_goal",
    road_mind = "_road_mind",
    road_sync = "_road_sync",
    roam = "_roam",
    roams_native,
    route = "_route",
    route_goal = "_route_goal",
    route_rides = "_route_rides",
    rules_id = "_rules_id",
    set_move = "_set_move",
    settings,
    sight_callable,
    state,
    style,
    style_cover = "_style_cover",
    style_hide = "_style_hide",
    team,
    toward = "_toward",
    trace,
    turn_rate,
    turn_smooth,
    urgent,
    walkable_fn,
    walkable_near,
    waypoint = "_waypoint",
    waypoints,
    yaw,
});

thread_local! {
    static NAMES: Names = Names::default();
}

type Obj = Gd<Object>;

/// The think, its profile and its length.
#[derive(Clone, Copy)]
pub(super) struct Rest<'a> {
    pub t: &'a Think<'a>,
    pub p: &'a Obj,
    pub dt: f64,
}

impl Rest<'_> {
    fn here(&self, k: &Names) -> Vector3 {
        read(self.t.me, &k.position)
    }

    fn eye(&self) -> Vector3 {
        sync::eye(&mut self.t.me.clone())
    }
}

/// Walks where the mind stopped for a walk in its answer `r`: the T_* word.
pub(super) fn rest(brain: &mut Obj, w: Rest, r: &[f64], out: &mut Obj) -> Option<i64> {
    NAMES.with(|k| {
        let at = point(&r[17..20]);
        let told = r[0];
        if told == stage::ROAM {
            let since = finish::since(brain);
            write(brain, &k.floor_looked, r[12] as i64 & LOOKED != 0);
            roam(k, brain, w, out);
            write(brain, &k.floor_looked, false);
            finish::timed(brain, A_ROAM, since);
        } else if told == stage::STYLE_WALK {
            let dir = toward(k, brain, w.t, at);
            set_move(k, brain, out, dir);
            look(k, brain, w, dir, r[20] as i64, point(&r[21..24]));
        } else if told == stage::GOING {
            let goal: Obj = held(brain, &k.goal)?;
            let dir = toward(k, brain, w.t, read(&goal, &k.dest));
            let aside = Vector2::new(r[24] as f32, r[25] as f32);
            set_move(k, brain, out, dir + aside);
        } else if told == stage::HIDE || told == stage::HIDE_RELOAD {
            cover(k, brain, w.t, told == stage::HIDE_RELOAD, out);
        } else {
            let dir = toward(k, brain, w.t, at);
            set_move(k, brain, out, dir);
        }
        Some(ACTED)
    })
}

/// `GSBotBrain._roam`, by name when the class has its own.
fn roam(k: &Names, brain: &mut Obj, w: Rest, out: &mut Obj) {
    if BRAIN.own(brain) & OWN_ROAM != 0 {
        brain.call(&k.roam, &roam_args(w, out));
    } else {
        stock_roam(k, brain, w, out);
    }
}

fn roam_args(w: Rest, out: &Obj) -> [Variant; 6] {
    [
        w.t.me.to_variant(),
        w.t.world(),
        w.p.to_variant(),
        w.t.now.to_variant(),
        w.dt.to_variant(),
        out.to_variant(),
    ]
}

fn fetch(k: &Names, brain: &mut Obj, w: Rest, out: &mut Obj) -> bool {
    static FETCH: Stock = Stock::new("gs_bot_brain.gd", &["_fetch"]);
    if FETCH.own(brain) != 0 {
        return brain.call(&k.fetch, &roam_args(w, out)).booleanize();
    }
    if read::<bool>(brain, &k.floor_looked) {
        return false;
    }
    let Some(mut world) = w.t.world.clone() else {
        return false;
    };
    let Some(mut mind) = held::<GSSimBotMind>(brain, &k.mind) else {
        return false;
    };
    let Some(pickup) = held::<Object>(brain, &StringName::from("pickup")) else {
        return false;
    };
    static PICKUP: Stock = Stock::new("gs_bot_pickup.gd", &["step"]);
    if !PICKUP.extends(&pickup) || PICKUP.own(&pickup) != 0 {
        return brain.call(&k.fetch, &roam_args(w, out)).booleanize();
    }
    if !sync::fetch_ready(brain, w.t.me, &mut world, w.p) {
        return false;
    }
    let since = finish::since(brain);
    let result = mind.bind_mut().fetch(w.eye(), w.here(k), w.t.now);
    finish::timed(brain, 22, since);
    let Some(plan) = result else {
        return false;
    };
    let at = crate::brain::gv(plan.at);
    write(out, &k.state, StringName::from("pickup"));
    stock_look(
        k,
        brain,
        w.eye(),
        Vector2::ZERO,
        LOOK_POINT,
        at + Vector3::UP * 0.2,
        w.dt,
    );
    let direction = if plan.press {
        out.set("use", &true.to_variant());
        Vector2::ZERO
    } else {
        toward(k, brain, w.t, at)
    };
    set_move(k, brain, out, direction);
    true
}
fn stock_roam(k: &Names, brain: &mut Obj, w: Rest, out: &mut Obj) -> Option<()> {
    write(out, &k.state, StringName::from("roam"));
    let mut goal: Obj = held(brain, &k.goal)?;
    let urgent = read::<bool>(&goal, &k.urgent);
    if !urgent && fetch(k, brain, w, out) {
        return Some(());
    }
    let dest: Vector3 = read(&goal, &k.dest);
    if dest != Vector3::INF {
        out.set(&k.state, &goal.get(&k.kind));
    }
    if on_the_road(k, brain, w, &goal, out).is_some() {
        return Some(());
    }
    if dest != Vector3::INF {
        if !urgent && arrived(k, &mut goal, w.here(k)) {
            let face: Vector3 = read(&goal, &k.face);
            let at = if face == Vector3::INF {
                Vector2::new(f32::NAN, face.z)
            } else {
                Vector2::new(face.x, face.z)
            };
            return steer(k, brain, w, HOLD, at, out);
        }
        return walk(k, brain, w, dest, out);
    }
    let mut to: Vector3 = read(brain, &k.waypoint);
    if to == Vector3::INF || flat(w.here(k)).distance_to(flat(to)) < REACHED {
        to = pick(k, brain, w).unwrap_or(Vector3::INF);
        write(brain, &k.waypoint, to);
    }
    if to == Vector3::INF {
        drift(k, brain, LOOK_ABOUT, w.dt); // nowhere to go: look about
        return Some(());
    }
    walk(k, brain, w, to, out)
}

/// Holding the goal's post, or a step along the route the mind has. `None`, with nothing changed, when a waypoint must
/// be picked, a route asked for or a ride taken.
fn on_the_road(k: &Names, brain: &mut Obj, w: Rest, goal: &Obj, out: &mut Obj) -> Option<()> {
    let dest: Vector3 = read(goal, &k.dest);
    let free = dest == Vector3::INF;
    let to: Vector3 = if free { read(brain, &k.waypoint) } else { dest };
    let id = read::<i64>(brain, &k.id);
    // Script forgets a route by its goal alone, so the mind's is good only while the two agree.
    if to == Vector3::INF
        || to != read::<Vector3>(brain, &k.route_goal)
        || read::<i64>(w.t.me, &k.id) != id
        || read::<i64>(brain, &k.rules_id) != id
    {
        return None;
    }
    let mut mind: Gd<GSSimBotMind> = held(brain, &k.mind)?;
    let mut aim: Obj = held(brain, &k.aim)?;
    if aim.get(&k.n) != mind.to_variant() {
        return None;
    }
    let since = finish::since(brain);
    hold_glance(k, brain, &mind);
    road_sync(k, brain, &mut mind);
    let mut rng: Obj = held(brain, &k.rng)?;
    let [prediction, smooth, rate] = turn(k, &aim)?;
    let mode = match (free, read::<bool>(goal, &k.urgent)) {
        (true, _) => TO_WAYPOINT,
        (false, true) => TO_URGENT,
        (false, false) => TO_POST,
    };
    let (eye, here, face) = (w.eye(), w.here(k), read(goal, &k.face));
    let (yaw, pitch) = (num(&aim, &k.yaw), num(&aim, &k.pitch));
    let glance = num(w.p, &k.glance);
    let counter = num(&rng, &k.counter) as i64;
    let r = mind.bind_mut().roam(
        mode, eye, here, to, face, yaw, pitch, w.t.now, w.dt, glance, counter, prediction, smooth,
        rate,
    );
    let r = r.as_slice();
    if r.len() != 6 {
        return None;
    }
    more(brain, &k.roams_native, 1);
    turned(k, &mut aim, r);
    write(&mut rng, &k.counter, r[2] as i64);
    write(out, &k.move_, Vector2::new(r[3] as f32, r[4] as f32));
    passed(k, brain, r[5] as i64);
    let part = if r[5] < 0.0 { A_TURN } else { A_WALK };
    finish::timed(brain, part, since);
    Some(())
}

/// `GSBotGoal.arrived`.
fn arrived(k: &Names, goal: &mut Obj, at: Vector3) -> bool {
    if GOAL.own(goal) != 0 {
        return goal.call(&k.arrived, &[at.to_variant()]).booleanize();
    }
    let dest: Vector3 = read(goal, &k.dest);
    dest != Vector3::INF
        && (f64::from(at.y) - f64::from(dest.y)).abs() < ARRIVED_HEIGHT
        && (flat(at) - flat(dest)).length() < ARRIVED
}

/// A step toward `dest`, looking where it goes.
fn walk(k: &Names, brain: &mut Obj, w: Rest, dest: Vector3, out: &mut Obj) -> Option<()> {
    let since = finish::since(brain);
    let dir = toward(k, brain, w.t, dest);
    let done = steer(k, brain, w, WALK, dir, out);
    finish::timed(brain, A_WALK, since);
    done
}

/// One roaming steer on the aim's mind, which keeps the glance between steers.
fn steer(k: &Names, brain: &mut Obj, w: Rest, mode: i64, at: Vector2, out: &mut Obj) -> Option<()> {
    let mut aim: Obj = held(brain, &k.aim)?;
    let mut mind: Gd<GSSimBotMind> = held(&aim, &k.n)?;
    let mut rng: Obj = held(brain, &k.rng)?;
    let since = finish::since(brain);
    hold_glance(k, brain, &mind);
    let [prediction, smooth, rate] = turn(k, &aim)?;
    let (yaw, pitch, eye) = (num(&aim, &k.yaw), num(&aim, &k.pitch), w.eye());
    let id = read::<i64>(brain, &k.id);
    let glance = num(w.p, &k.glance);
    let counter = num(&rng, &k.counter) as i64;
    let r = mind.bind_mut().steer_step(
        mode, yaw, pitch, eye, at, w.t.now, w.dt, id, glance, counter, prediction, smooth, rate,
    );
    finish::timed(brain, A_TURN, since);
    let r = r.as_slice();
    if r.len() < 5 {
        return None;
    }
    turned(k, &mut aim, r);
    write(&mut rng, &k.counter, r[2] as i64);
    write(out, &k.move_, Vector2::new(r[3] as f32, r[4] as f32));
    Some(())
}

/// `GSBotBrain._drift`: the view turned on at `rate` deg/s, by name when the class has its own.
fn drift(k: &Names, brain: &mut Obj, rate: f64, dt: f64) {
    if BRAIN.own(brain) & OWN_DRIFT != 0 {
        brain.call(&k.drift, &[rate.to_variant(), dt.to_variant()]);
    } else {
        stock_drift(k, brain, rate, dt);
    }
}

fn stock_drift(k: &Names, brain: &Obj, rate: f64, dt: f64) -> Option<()> {
    let mut aim: Obj = held(brain, &k.aim)?;
    let mut mind: Gd<GSSimBotMind> = held(&aim, &k.n)?;
    let since = finish::since(brain);
    let [prediction, smooth, turn_rate] = turn(k, &aim)?;
    let (yaw, pitch) = (num(&aim, &k.yaw), num(&aim, &k.pitch));
    let r = mind
        .bind_mut()
        .steer_drift(yaw, pitch, rate, dt, prediction, smooth, turn_rate);
    finish::timed(brain, A_TURN, since);
    turned(k, &mut aim, r.as_slice());
    Some(())
}

/// Somewhere to roam to; `None` when the mind cannot say.
fn pick(k: &Names, brain: &mut Obj, w: Rest) -> Option<Vector3> {
    let mut world = w.t.world.clone()?;
    let since = finish::since(brain);
    let points = super::world::waypoints(&mut world);
    finish::timed(brain, Q_WAYPOINTS, since);
    let mut mind: Gd<GSSimBotMind> = held(brain, &k.mind)?;
    let aim: Obj = held(brain, &k.aim)?;
    if aim.get(&k.n) != mind.to_variant() || aim.get(&k.settings) != brain.get(&k.settings) {
        return None;
    }
    if read::<bool>(brain, &k.mem_dirty) {
        sensed::push(brain);
    }
    let mut rng: Obj = held(brain, &k.rng)?;
    let here = w.here(k);
    let knows = num(w.p, &k.map_knowledge);
    let counter = num(&rng, &k.counter) as i64;
    let mut r = mind
        .bind_mut()
        .waypoint(points.clone(), here, knows, counter);
    if r.as_slice()[0] as i64 == HUNT {
        let prey = prey(k, brain, w.t, &mind, here);
        let counter = r.as_slice()[1] as i64;
        r = mind.bind().waypoint_hunt(points, here, prey, counter);
    }
    let r = r.as_slice();
    more(brain, &k.picks_native, 1);
    write(&mut rng, &k.counter, r[1] as i64);
    match r[0] as i64 {
        NOWHERE => return None,
        KNOWN => write(brain, &k.known_enemy, Vector3::INF),
        _ => {}
    }
    Some(point(&r[2..5]))
}

/// The nearest enemy among the bodies this think sensed, else as the brain finds it.
fn prey(k: &Names, brain: &mut Obj, t: &Think, mind: &Gd<GSSimBotMind>, here: Vector3) -> Vector3 {
    if num(brain, &k.bodies_at) == num(brain, &k.now)
        && read::<i64>(brain, &k.rules_id) == read::<i64>(t.me, &k.id)
    {
        let bodies: Option<Gd<GSSimBotSenses>> = held(brain, &k.bodies);
        let at = mind.bind().nearest_enemy(bodies, here);
        if !at.x.is_nan() {
            return at;
        }
    }
    static SEARCH: Stock = Stock::new("gs_bot_brain.gd", &["_nearest_enemy"]);
    if SEARCH.own(brain) != 0 {
        return brain.call(&k.nearest_enemy, vslice![t.me, t.world()]).to();
    }
    let Some(mut world) = t.world.clone() else {
        return Vector3::INF;
    };
    let mut best = Vector3::INF;
    let mut distance = f32::INFINITY;
    if let Some(table) = super::world::table(&mut world) {
        let positions = table.get("positions").to::<PackedVector3Array>();
        let ids = table.get("ids").to::<PackedInt64Array>();
        let flags = table.get("flags").to::<PackedInt32Array>();
        let teams = table.get("teams").to::<PackedInt32Array>();
        let our_id = read::<i64>(t.me, &k.id);
        let our_team = read::<i64>(t.me, &k.team);
        for (i, &at) in positions.as_slice().iter().enumerate() {
            let side = i64::from(teams.get(i).unwrap_or_default());
            if flags.get(i).unwrap_or_default() & 1 == 0
                || ids.get(i) == Some(our_id)
                || our_team != 0 && side == our_team
            {
                continue;
            }
            let d = at.distance_squared_to(here);
            if d < distance {
                distance = d;
                best = at;
            }
        }
        return best;
    }
    static WORLD: Stock = Stock::new("gs_bot_world.gd", &["contacts"]);
    static CONTACT: Stock = Stock::new("gs_bot_contact.gd", &["is_enemy"]);
    let contacts = if WORLD.own(&world) != 0 {
        world.call("contacts", &[])
    } else {
        let ask = world.get("contacts_fn").to::<Callable>();
        if !ask.is_valid() {
            return best;
        }
        ask.callv(&varray![])
    };
    let Ok(contacts) = contacts.try_to::<godot::builtin::AnyArray>() else {
        return best;
    };
    for entry in contacts.iter_shared() {
        let Ok(other) = entry.try_to::<Obj>() else {
            continue;
        };
        if !other.get("alive").booleanize() {
            continue;
        }
        let enemy = if CONTACT.own(t.me) != 0 {
            t.me.clone().call("is_enemy", vslice![other]).booleanize()
        } else {
            let team = read::<i64>(t.me, &k.team);
            t.me.get(&k.id) != other.get(&k.id)
                && (team == 0 || t.me.get(&k.team) != other.get(&k.team))
        };
        if !enemy {
            continue;
        }
        let at = read::<Vector3>(&other, &k.position);
        let d = at.distance_squared_to(here);
        if d < distance {
            distance = d;
            best = at;
        }
    }
    best
}

/// `GSBotBrain._toward`: the flat way to `goal` along the world's route, by name when the class has its own.
fn toward(k: &Names, brain: &mut Obj, t: &Think, goal: Vector3) -> Vector2 {
    if BRAIN.own(brain) & OWN_TOWARD != 0 {
        let args = [t.me.to_variant(), t.world(), goal.to_variant()];
        return brain.call(&k.toward, &args).try_to().unwrap_or_default();
    }
    stock_toward(k, brain, t, goal)
}

fn stock_toward(k: &Names, brain: &mut Obj, t: &Think, goal: Vector3) -> Vector2 {
    let since = finish::since(brain);
    let here: Vector3 = read(t.me, &k.position);
    let dir = by_road(k, brain, t, here, goal).unwrap_or_else(|| straight(k, brain, here, goal));
    finish::timed(brain, A_TOWARD, since);
    dir
}

/// The way along the route, which the mind asks the world for. `None` without a world or a mind.
fn by_road(k: &Names, brain: &mut Obj, t: &Think, here: Vector3, goal: Vector3) -> Option<Vector2> {
    let world = t.world.as_ref()?;
    if !sync::walk_ready(brain, world, t.me.get(&k.team)) {
        return None;
    }
    let mut mind: Gd<GSSimBotMind> = held(brain, &k.mind)?;
    let riding = held::<Object>(brain, &k.climb).is_some();
    let now = num(brain, &k.now);
    let r = mind.bind_mut().walk_to(here, goal, riding, now);
    let r = r.as_slice();
    if r.len() != 4 {
        return None;
    }
    walked::walked(brain, r[2] as i64, r[3] as i64, now);
    Some(Vector2::new(r[0] as f32, r[1] as f32))
}

/// The way to `goal` with nobody to ask for a route.
fn straight(k: &Names, brain: &mut Obj, here: Vector3, goal: Vector3) -> Vector2 {
    if goal != read::<Vector3>(brain, &k.route_goal) {
        write(brain, &k.route_goal, goal);
        write(brain, &k.road_dirty, true);
        write(brain, &k.route, PackedVector3Array::new());
        write(brain, &k.route_rides, PackedInt32Array::new());
    }
    let way = flat(goal) - flat(here);
    if f64::from(way.length()) > 0.01 {
        way.normalized()
    } else {
        Vector2::ZERO
    }
}

/// `GSBotBrain._set_move`: the legs along `dir` on the ground, by name when the class has its own.
fn set_move(k: &Names, brain: &mut Obj, out: &mut Obj, dir: Vector2) {
    if BRAIN.own(brain) & OWN_SET_MOVE != 0 {
        brain.call(&k.set_move, &[out.to_variant(), dir.to_variant()]);
    } else {
        stock_set_move(k, brain, out, dir);
    }
}

fn stock_set_move(k: &Names, brain: &Obj, out: &mut Obj, dir: Vector2) {
    let yaw = held::<Object>(brain, &k.aim).map_or(0.0, |aim| num(&aim, &k.yaw));
    let legs = fight::set_move(yaw, Vec2::new(dir.x, dir.y));
    write(out, &k.move_, Vector2::new(legs.x, legs.y));
}

/// `GSBotBrain._style_look`: the view toward `at`, or along the legs, by name when the class has its own.
fn look(k: &Names, brain: &mut Obj, w: Rest, dir: Vector2, kind: i64, at: Vector3) {
    let eye = w.eye();
    if BRAIN.own(brain) & OWN_LOOK != 0 {
        let args = [
            eye.to_variant(),
            dir.to_variant(),
            kind.to_variant(),
            at.to_variant(),
            w.dt.to_variant(),
        ];
        brain.call(&k.look, &args);
    } else {
        stock_look(k, brain, eye, dir, kind, at, w.dt);
    }
}

fn stock_look(
    k: &Names,
    brain: &Obj,
    eye: Vector3,
    dir: Vector2,
    kind: i64,
    at: Vector3,
    dt: f64,
) -> Option<()> {
    let at = match kind {
        LOOK_POINT => at,
        LOOK_LEGS => eye + Vector3::new(dir.x, 0.0, dir.y),
        _ => return None,
    };
    let mut aim: Obj = held(brain, &k.aim)?;
    let mut mind: Gd<GSSimBotMind> = held(&aim, &k.n)?;
    let since = finish::since(brain);
    let [prediction, smooth, rate] = turn(k, &aim)?;
    let (yaw, pitch) = (num(&aim, &k.yaw), num(&aim, &k.pitch));
    let r = mind
        .bind_mut()
        .look(yaw, pitch, eye, at, dt, prediction, smooth, rate);
    turned(k, &mut aim, r.as_slice());
    finish::timed(brain, A_TURN, since);
    Some(())
}

/// `GSBotBrain._style_cover`: cover from the enemy in sight and the way there, by name when the class has its own.
fn cover(k: &Names, brain: &mut Obj, t: &Think, reload: bool, out: &mut Obj) {
    if BRAIN.own(brain) & OWN_COVER != 0 {
        let args = [
            t.me.to_variant(),
            t.seen.map_or_else(Variant::nil, ToGodot::to_variant),
            t.world(),
            t.now.to_variant(),
            reload.to_variant(),
            out.to_variant(),
        ];
        brain.call(&k.style_cover, &args);
    } else {
        stock_cover(k, brain, t, reload, out);
    }
}

fn stock_cover(k: &Names, brain: &mut Obj, t: &Think, reload: bool, out: &mut Obj) -> Option<()> {
    let own = BRAIN.own(brain);
    let r = if own & OWN_HIDE != 0 {
        let args = [
            t.me.to_variant(),
            t.seen.map_or_else(Variant::nil, ToGodot::to_variant),
            t.world(),
            t.now.to_variant(),
        ];
        brain.call(&k.style_hide, &args).try_to().ok()?
    } else {
        stock_hide(k, brain, t)?
    };
    say_cover(k, brain, reload);
    if own & OWN_LEGS != 0 {
        let args = [
            t.me.to_variant(),
            t.world(),
            r.to_variant(),
            out.to_variant(),
        ];
        brain.call(&k.legs, &args);
    } else {
        stock_legs(k, brain, t, r.as_slice(), out);
    }
    Some(())
}

/// Where the mind hides from the enemy in sight, in `GSSimBotMind.style_hide`'s answer.
fn stock_hide(k: &Names, brain: &Obj, t: &Think) -> Option<PackedFloat64Array> {
    let mut mind: Gd<GSSimBotMind> = held(brain, &k.mind)?;
    let aim: Obj = held(brain, &k.aim)?;
    let mut style: Obj = held(brain, &k.style)?;
    let mut world = t.world.clone()?;
    let mut foe = t.seen?.clone();
    let walkable = if read::<Callable>(&world, &k.walkable_fn).is_valid() {
        Callable::from_object_method(&world, &k.walkable_near)
    } else {
        Callable::invalid()
    };
    let los = super::world::sight(&mut world);
    let here: Vector3 = read(t.me, &k.position);
    let threat: Vector3 = read(&foe, &k.position);
    let threat_eye = sync::eye(&mut foe);
    let settings: Obj = held(brain, &k.settings)?;
    let profile: Obj = held(&settings, &k.profile)?;
    let crouch = num(&profile, &k.cover_crouch);
    let rng: Obj = held(&style, &k.rng)?;
    let counter = num(&rng, &k.counter) as i64;
    let yaw = num(&aim, &k.yaw);
    let r = mind.bind_mut().style_hide(
        walkable, los, here, threat, threat_eye, yaw, t.now, crouch, counter,
    );
    let told = r.as_slice();
    walked::style_told(&mut style, told[1], told[2], told[3]);
    Some(r)
}

/// The legs of `GSSimBotMind.style_after_fight`'s or `style_hide`'s answer: walked in the mind, or toward the point.
fn stock_legs(k: &Names, brain: &mut Obj, t: &Think, r: &[f64], out: &mut Obj) {
    if r[0] as i64 == WALKED {
        write(out, &k.move_, Vector2::new(r[4] as f32, r[5] as f32));
        passed(k, brain, r[6] as i64);
    } else {
        let dir = toward(k, brain, t, point(&r[7..10]));
        set_move(k, brain, out, dir);
    }
}

fn say_cover(k: &Names, brain: &Obj, reload: bool) {
    let Some(mut log) = sync::trace_log() else {
        return;
    };
    let style = held::<Object>(brain, &k.style)
        .map_or_else(Variant::nil, |mut style| style.call(&k.label, &[]));
    let why = StringName::from(if reload { "reload" } else { "peek" });
    let mut fields = VarDictionary::new();
    fields.set("bot", &brain.get(&k.id));
    fields.set("why", &why.to_variant());
    fields.set("style", &style);
    let args = [
        sync::CHANNEL.to_variant(),
        "bot takes cover".to_variant(),
        fields.to_variant(),
    ];
    log.call(&k.trace, &args);
}

/// Moves the glance into `mind` when another mind, or script, holds it.
fn hold_glance(k: &Names, brain: &mut Obj, mind: &Gd<GSSimBotMind>) {
    let mind = mind.to_variant();
    if brain.get(&k.glance_held) != mind {
        brain.call(&k.glance_hand_to, &[mind]);
    }
}

/// `GSBotBrain._road_sync`: hands the mind the route when script has changed it, or forgotten its goal, since.
fn road_sync(k: &Names, brain: &mut Obj, mind: &mut Gd<GSSimBotMind>) {
    if BRAIN.own(brain) & OWN_ROAD != 0 {
        brain.call(&k.road_sync, &[]);
        return;
    }
    let goal: Vector3 = read(brain, &k.route_goal);
    if !read::<bool>(brain, &k.road_dirty)
        && brain.get(&k.road_mind) == mind.to_variant()
        && goal == read::<Vector3>(brain, &k.road_goal)
    {
        return;
    }
    let (corners, rides) = (read(brain, &k.route), read(brain, &k.route_rides));
    mind.bind_mut().road_load(goal, corners, rides);
    brain.set(&k.road_mind, &mind.to_variant());
    write(brain, &k.road_goal, goal);
    write(brain, &k.road_dirty, false);
}

/// Drops the `count` corners the mind has passed already from the script's route.
fn passed(k: &Names, brain: &mut Obj, count: i64) {
    if count <= 0 {
        return;
    }
    more(brain, &k.corners_native, count);
    let from = count as usize;
    let road = read::<PackedVector3Array>(brain, &k.route);
    let left = road.as_slice().get(from..).unwrap_or_default();
    write(brain, &k.route, PackedVector3Array::from(left));
    let rides = read::<PackedInt32Array>(brain, &k.route_rides);
    let left = rides.as_slice().get(from..).unwrap_or_default();
    write(brain, &k.route_rides, PackedInt32Array::from(left));
}

/// How the aim's profile turns: its prediction, smoothing and rate.
fn turn(k: &Names, aim: &Obj) -> Option<[f64; 3]> {
    let settings: Obj = held(aim, &k.settings)?;
    let p: Obj = held(&settings, &k.profile)?;
    Some([
        num(&p, &k.prediction),
        num(&p, &k.turn_smooth),
        num(&p, &k.turn_rate),
    ])
}

/// The view a turn ended on.
fn turned(k: &Names, aim: &mut Obj, r: &[f64]) {
    if let [yaw, pitch, ..] = *r {
        write(aim, &k.yaw, yaw);
        write(aim, &k.pitch, pitch);
    }
}

fn more(of: &mut Obj, name: &StringName, by: i64) {
    let had = read::<i64>(of, name);
    write(of, name, had + by);
}

fn num(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn flat(v: Vector3) -> Vector2 {
    Vector2::new(v.x, v.z)
}

fn point(r: &[f64]) -> Vector3 {
    Vector3::new(r[0] as f32, r[1] as f32, r[2] as f32)
}
