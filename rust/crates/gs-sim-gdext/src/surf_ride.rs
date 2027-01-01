//! `GSSimSurfRide`: a tick of gs-bot's `GSBotSurfRide`: whether the ride has ended, and the legs that keep it going.
//! The ride's planning is `GSSimSurfPilot`'s, reached through `GSBotSurfPilot.action`.
//!
//! A course over a mesh's islands (Fatal Contact's) is told by its `landing_islands` and `pit_boxes`.
//! The script keeps what a game may replace: a course's own `event_at`, `goal_fn`, `pit_fn`, and the recorded row's `decode`.

use godot::builtin::{AnyDictionary, Array};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::navpoly::GSSimNavPoly;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `GSBotSurfRide`'s statuses.
pub(crate) const RIDING: i64 = 0;
const LANDED: i64 = 1;
const FELL: i64 = 2;
const TIMED_OUT: i64 = 3;
/// A position this far from the last tick's, metres, was put there (a teleport), not ridden.
const JUMPED: f32 = 6.0;
/// A ride that stays this near, metres, off the ground for its `stall_ticks` is wedged in geometry.
const STALL_RADIUS: f32 = 0.5;
/// `GSBotSurfCourse.EVENT_*`.
const EVENT_NONE: i64 = 0;
const EVENT_GOAL: i64 = 1;
const EVENT_PIT: i64 = 2;
const EVENT_BELOW: i64 = 3;
/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
/// `GSBotSurfPilot.ACTIONS` (degrees off the heading or no key, and jump), `ANCHORED_FROM` and `HEADING_SPEED`.
pub(crate) const ACTIONS: [(Option<f64>, bool); 11] = [
    (None, false),
    (Some(-90.0), false),
    (Some(-60.0), false),
    (Some(-30.0), false),
    (Some(0.0), false),
    (Some(30.0), false),
    (Some(60.0), false),
    (Some(90.0), false),
    (Some(0.0), true),
    (Some(-90.0), false),
    (Some(90.0), false),
];
pub(crate) const ANCHORED_FROM: usize = 9;
pub(crate) const HEADING_SPEED: f64 = 1.143;
/// Falling slower than this, m/s, a rider over a landing island has landed (Fatal Contact's `LANDED_FALL`), and how far
/// off its floor still counts, metres.
const LANDED_FALL: f64 = 3.0;
const LANDING_REACH: f64 = 0.6;
const INF: Vector3 = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

static PILOT: Stock = Stock::new("gs_bot_surf_pilot.gd", &["action"]);
static RIDE: Stock = Stock::new("gs_bot_surf_ride.gd", &["steer"]);
static COURSE: Stock = Stock::new("gs_bot_surf_course.gd", &["event_at"]);
static STATE: Stock = Stock::new("gs_fps_state.gd", &["is_grounded"]);

names!(Keys {
    status, course, pilot, began, max_ticks, stall_ticks, ticks, recorded, decode, steer,
    last = "_last", anchor = "_anchor", anchor_tick = "_anchor_tick",
    mode, is_grounded,
    event_at, floor_y, goals, pits, goal_fn, pit_fn,
    landing_islands, pit_boxes, nav, poly_index = "_poly_index",
    action, reference_yaw,
    yaw, stick = "move", jump, crouch, walk,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// This tick's legs of `ride`, by its own `steer` when a game's ride has one.
pub(crate) fn steer(ride: &mut Obj, state: &Obj, intent: &mut Obj, tick: i64) -> i64 {
    KEYS.with(|k| {
        if RIDE.own(ride) != 0 {
            return ride
                .call(
                    &k.steer,
                    &[state.to_variant(), intent.to_variant(), tick.to_variant()],
                )
                .try_to()
                .unwrap_or(FELL);
        }
        stock(k, ride, state, intent, tick)
    })
}

/// `GSBotSurfRide.steer` itself.
fn stock(k: &Keys, ride: &mut Obj, state: &Obj, intent: &mut Obj, tick: i64) -> i64 {
    let status: i64 = read(ride, &k.status);
    if status != RIDING {
        return status;
    }
    if let Some(how) = ended(k, ride, state, tick) {
        write(ride, &k.status, how);
        return how;
    }
    let ticks: i64 = read(ride, &k.ticks);
    if !replay(k, ride, state, intent, ticks) {
        let Some(mut pilot) = held::<Object>(ride, &k.pilot) else {
            return RIDING;
        };
        let action = if PILOT.own(&pilot) != 0 || !PILOT.extends(&pilot) {
            pilot
                .call(&k.action, &[state.to_variant()])
                .try_to_relaxed()
                .unwrap_or(0)
        } else {
            #[cfg(feature = "brain")]
            {
                crate::gs_bot::surf_hooks::action(pilot.clone(), state.to_variant())
            }
            #[cfg(not(feature = "brain"))]
            {
                pilot
                    .call(&k.action, &[state.to_variant()])
                    .try_to_relaxed()
                    .unwrap_or(0)
            }
        };
        let reference: f64 = read(&pilot, &k.reference_yaw);
        legs(k, state, intent, action as usize, reference);
    }
    write(ride, &k.ticks, ticks + 1);
    RIDING
}

/// How the ride ends this tick, or `None`; keeps where the bot was last and where it last got away from.
fn ended(k: &Keys, ride: &mut Obj, state: &Obj, tick: i64) -> Option<i64> {
    let p: Vector3 = crate::fps_state::read(state, "position");
    let last: Vector3 = read(ride, &k.last);
    if last != INF && p.distance_to(last) > JUMPED {
        return Some(FELL);
    }
    write(ride, &k.last, p);
    let event =
        held::<Object>(ride, &k.course).map_or(EVENT_NONE, |mut c| event(k, &mut c, state, p));
    match event {
        EVENT_GOAL => return Some(LANDED),
        EVENT_PIT | EVENT_BELOW => return Some(FELL),
        _ => {}
    }
    if tick - read::<i64>(ride, &k.began) > read::<i64>(ride, &k.max_ticks) {
        return Some(TIMED_OUT);
    }
    let anchor: Vector3 = read(ride, &k.anchor);
    if anchor == INF || p.distance_to(anchor) > STALL_RADIUS || grounded(k, state) {
        write(ride, &k.anchor, p);
        write(ride, &k.anchor_tick, tick);
    } else if tick - read::<i64>(ride, &k.anchor_tick) > read::<i64>(ride, &k.stall_ticks) {
        return Some(TIMED_OUT);
    }
    None
}

/// `GSBotSurfCourse.event_at`, or the course's own.
pub(crate) fn event_of(course: &mut Obj, state: &Obj) -> i64 {
    KEYS.with(|k| event(k, course, state, crate::fps_state::read(state, "position")))
}

fn event(k: &Keys, course: &mut Obj, state: &Obj, p: Vector3) -> i64 {
    static REPLAY: Stock = Stock::inner(
        "res://game/fc_surf_rides.gd",
        "ReplayCourse",
        &["event_at"],
    );
    if REPLAY.extends(course)
        && REPLAY.own(course) == 0
        && course.get("current").try_to::<Gd<Object>>().is_ok()
    {
        let mut active = course.get("current").to::<Obj>();
        return event(k, &mut active, state, p);
    }
    if COURSE.own(course) != 0 {
        return course
            .call(&k.event_at, &[state.to_variant()])
            .try_to()
            .unwrap_or(EVENT_NONE);
    }
    #[cfg(feature = "airdrift")]
    if let Some(event) = crate::airdrift_port::course::event(course, state) {
        return event;
    }
    boxes_event(k, course, state, p)
}

/// `GSBotSurfCourse.event_at` itself: below the course, on a landing island, or in one of its boxes.
fn boxes_event(k: &Keys, course: &Obj, state: &Obj, p: Vector3) -> i64 {
    if f64::from(p.y) < read::<f64>(course, &k.floor_y) {
        return EVENT_BELOW;
    }
    if let Ok(landing) = course.get(&k.landing_islands).try_to::<PackedInt32Array>() {
        // Before the goal: a teleport on the landing platform still takes the player away.
        if read::<Array<Aabb>>(course, &k.pit_boxes)
            .iter_shared()
            .any(|b| holds(&b, p))
        {
            return EVENT_PIT;
        }
        // Standing, or nearly: a landing's edge can be a slope the motor slides on and the mesh walks on.
        let fall = f64::from(crate::fps_state::read::<Vector3>(state, "velocity").y);
        if (fall > -LANDED_FALL || grounded(k, state)) && lands(k, course, &landing, p) {
            return EVENT_GOAL;
        }
    }
    let hit = |boxes: &StringName, asked: &StringName| {
        read::<Array<Aabb>>(course, boxes)
            .iter_shared()
            .any(|b| holds(&b, p))
            || {
                let own = course.get(asked).try_to::<Callable>();
                own.is_ok_and(|f| f.is_valid() && f.call(&[state.to_variant()]).booleanize())
            }
    };
    if hit(&k.goals, &k.goal_fn) {
        EVENT_GOAL
    } else if hit(&k.pits, &k.pit_fn) {
        EVENT_PIT
    } else {
        EVENT_NONE
    }
}

/// Whether `p` is over one of the course's landing islands.
fn lands(k: &Keys, course: &Obj, landing: &PackedInt32Array, p: Vector3) -> bool {
    held::<Object>(course, &k.nav)
        .and_then(|nav| held::<GSSimNavPoly>(&nav, &k.poly_index))
        .is_some_and(|index| {
            let index = index.bind();
            landing
                .as_slice()
                .iter()
                .any(|&island| index.on_island(island, p, LANDING_REACH))
        })
}

/// `AABB.has_point`: both faces count.
fn holds(b: &Aabb, p: Vector3) -> bool {
    let end = b.position + b.size;
    p.x >= b.position.x
        && p.y >= b.position.y
        && p.z >= b.position.z
        && p.x <= end.x
        && p.y <= end.y
        && p.z <= end.z
}

/// Whether the ridden state is on the ground: a stock state by its mode, another by its own answer when it has one.
fn grounded(k: &Keys, state: &Obj) -> bool {
    if STATE.extends(state) && STATE.own(state) == 0 {
        return state
            .get(&k.mode)
            .try_to::<i64>()
            .is_ok_and(|mode| mode == GROUND);
    }
    state.has_method(&k.is_grounded) && state.clone().call(&k.is_grounded, &[]).booleanize()
}

/// The recorded ride's row for this tick, handed to the game's decoder; `false` when nothing was recorded.
fn replay(k: &Keys, ride: &Obj, state: &Obj, intent: &mut Obj, ticks: i64) -> bool {
    let Ok(recorded) = ride.get(&k.recorded).try_to::<AnyDictionary>() else {
        return false;
    };
    if recorded.is_empty() {
        return false;
    }
    let whole = |key: &str| {
        let v = recorded.get(key).unwrap_or_default();
        v.try_to::<i64>()
            .or_else(|_| v.try_to::<f64>().map(|f| f as i64))
            .unwrap_or(0)
    };
    let (size, hold) = (whole("action_size"), whole("hold").max(1));
    let actions = recorded
        .get("actions")
        .and_then(|v| v.try_to::<PackedFloat32Array>().ok())
        .unwrap_or_default();
    if size < 1 || (actions.len() as i64) < size {
        return false;
    }
    let row = (ticks / hold).min(actions.len() as i64 / size - 1);
    let from = (row * size) as usize;
    let values = &actions.as_slice()[from..from + size as usize];
    if ride.get("fc_recording").booleanize() && values.len() >= 4 {
        write(intent, &k.yaw, f64::from(values[0]));
        write(intent, &k.stick, Vector2::new(values[1], values[2]));
        write(intent, &k.jump, values[3] > 0.5);
        write(intent, &k.crouch, false);
        write(intent, &k.walk, false);
    } else if let Ok(decode) = ride.get(&k.decode).try_to::<Callable>() {
        let action = PackedFloat32Array::from(values);
        decode.call(&[action.to_variant(), state.to_variant(), intent.to_variant()]);
    }
    true
}

/// `action` as keys for the intent's own view, which stays the brain's in the air.
fn legs(k: &Keys, state: &Obj, intent: &mut Obj, action: usize, reference: f64) {
    let (angle, jump) = ACTIONS.get(action).copied().unwrap_or(ACTIONS[0]);
    let heading = heading_of(crate::fps_state::read(state, "velocity"), reference);
    // Running to the ramp, and jumping, the view goes where the legs go: on the ground a key held backward is slower,
    // and a jump beside a wall pushes off along the view, so either made for a view elsewhere is not the ride planned.
    if jump || grounded(k, state) {
        write(intent, &k.yaw, heading);
    }
    let stick = angle.map_or(Vector2::ZERO, |angle| {
        let from = if action >= ANCHORED_FROM {
            reference
        } else {
            heading
        };
        let r = (from + angle - read::<f64>(intent, &k.yaw)).to_radians();
        Vector2::new(-r.sin() as f32, r.cos() as f32)
    });
    write(intent, &k.stick, stick);
    write(intent, &k.jump, jump);
    write(intent, &k.crouch, false);
    write(intent, &k.walk, false);
}

/// `GSBotSurfPilot.heading_of`: the velocity's yaw, or `reference` when there is too little of it.
pub(crate) fn heading_of(v: Vector3, reference: f64) -> f64 {
    if f64::from((v.x * v.x + v.z * v.z).sqrt()) < HEADING_SPEED {
        return reference;
    }
    f64::from(-v.x).atan2(f64::from(-v.z)).to_degrees()
}

/// What a host that rides one bot itself calls; Fatal Contact's bots are steered from `GSSimSurfLegs` without it.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimSurfRide {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimSurfRide {
    /// The legs of the bot in [param state] for [param tick], written into [param intent]; how [param ride] stands (and
    /// once it has ended, nothing is written). A ride whose script has a `steer` of its own is ridden by that.
    #[func]
    fn steer(&self, mut ride: Obj, state: Obj, mut intent: Obj, tick: i64) -> i64 {
        crate::calls::hit("GSSimSurfRide.steer");
        steer(&mut ride, &state, &mut intent, tick)
    }

    /// [method steer] without asking the ride's script, for a script's own `steer` to build on.
    #[func]
    fn steer_stock(&self, mut ride: Obj, state: Obj, mut intent: Obj, tick: i64) -> i64 {
        crate::calls::hit("GSSimSurfRide.steer_stock");
        KEYS.with(|k| stock(k, &mut ride, &state, &mut intent, tick))
    }

    /// What [param state] is in on [param course], a `GSBotSurfCourse`: its goal, a pit, below it, or none of those.
    #[func]
    fn event_at(&self, course: Obj, state: Obj) -> i64 {
        crate::calls::hit("GSSimSurfRide.event_at");
        #[cfg(feature = "airdrift")]
        if let Some(event) =
            crate::airdrift_port::course::event(&mut course.clone(), &state)
        {
            return event;
        }
        KEYS.with(|k| {
            let at: Vector3 = crate::fps_state::read(&state, "position");
            boxes_event(k, &course, &state, at)
        })
    }
}
