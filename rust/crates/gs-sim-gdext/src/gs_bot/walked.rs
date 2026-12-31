//! What a think of `GSSimBotMind.think_act` did, into the fields of `GSBotBrain` that mirror the mind: the view, the
//! buttons, the engagement, the errand, the road and the suite's counters.

use super::finish::Think;
use crate::brain::GSSimBotMind;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::classes::ResourceLoader;
use godot::prelude::*;

static STYLE: Stock = Stock::new("gs_bot_style.gd", &["told"]);

/// `GSBotBrain.C_STYLE`, `B_GOING` and `B_PRESS` of a think's flags.
pub(crate) const STYLED: i64 = 1;
pub(crate) const GOING: i64 = 16;
pub(crate) const PRESSING: i64 = 32;
/// `GSBotBrain`'s C_* words: what a calm think did.
const ROAM: i64 = 0;
const RECALLED: i64 = 5;
const ROAMED: i64 = 6;
const FETCHED: i64 = 7;
const S_RETREAT: i64 = 2;
const S_SEARCH: i64 = 9;
/// `GSBotBrain.STALE_MOVE`, and how long an engagement outlives its last think, s.
const STALE_MOVE: f64 = 3.0;
const STALE_AFTER: f64 = 2.0;
/// The numbers of `GSSimBotMind.ride_told` for a ladder.
const LADDER_ROW: usize = 10;
const CLIMB: &str = "res://addons/gs_bot/runtime/gs_bot_climb.gd";

/// The events of a think: `GSBotBrain`'s H_* and W_* bits.
mod event {
    pub const FIRST_SHOT: i64 = 1;
    pub const BUSY: i64 = 2;
    pub const SEARCHED: i64 = 8;
    pub const HEARD_OUT: i64 = 16;
    pub const ROUTE: i64 = 64;
    pub const RIDE: i64 = 128;
    pub const LOOKED: i64 = 256;
    pub const PICKED: i64 = 512;
    pub const ENDED: i64 = 1024;
}

/// `GSBotBrain`'s P_* bits.
mod press {
    pub const FIRE: i64 = 1;
    pub const CROUCH: i64 = 2;
    pub const JUMP: i64 = 4;
    pub const WALK: i64 = 8;
    pub const AIR_JUMP: i64 = 16;
    pub const THROW: i64 = 32;
    pub const USE: i64 = 64;
}

/// `GSBotClock`'s A_* slots.
mod part {
    pub const FIGHT: i64 = 16;
    pub const STYLE: i64 = 18;
    pub const SEARCH: i64 = 19;
    pub const LISTEN: i64 = 20;
    pub const ROAM: i64 = 21;
    pub const PICKUP: i64 = 22;
}

/// `GSBotBrain.B_SCENES`.
const SCENES: [&str; 6] = ["fight", "close", "chase", "flee", "roam", "cover"];
/// `GSBotStyle.PHASE_NAMES`.
const PHASES: [&str; 5] = ["", "hide", "return", "move", "hold"];

names!(Names {
    aim,
    air_jump,
    bodies_native,
    box_ = "box",
    calms_acted,
    calms_native,
    cancel,
    climbs_native,
    corners_native,
    crouch,
    dest,
    entered,
    fetches_native,
    fights_going,
    fights_native,
    fire,
    first_shot_at,
    first_shot_error,
    goal,
    jump,
    kind,
    looks_native,
    new,
    phase,
    picks_native,
    pickup,
    pitch,
    position,
    recalls_native,
    rides_native,
    roams_native,
    routes_native,
    since,
    state,
    stick = "move",
    style,
    styles_native,
    throw,
    to,
    told,
    urgent,
    using = "use",
    walk,
    yaw,
    climb = "_climb",
    climb_mind = "_climb_mind",
    counter = "_counter",
    errand_mind = "_held",
    fight_last = "_fight_last",
    fight_since = "_fight_since",
    fight_spot = "_fight_spot",
    errand = "_goal",
    grenade_ready = "_grenade_ready",
    heard_at = "_heard_at",
    hurt_at = "_hurt_at",
    known_enemy = "_known_enemy",
    errand_last = "_last",
    last_seen_pos = "_last_seen_pos",
    mind = "_mind",
    pressed_at = "_pressed_at",
    ride_reached = "_ride_reached",
    rng = "_rng",
    road_dirty = "_road_dirty",
    road_goal = "_road_goal",
    road_mind = "_road_mind",
    route = "_route",
    route_goal = "_route_goal",
    route_rides = "_route_rides",
    scene = "_scene",
    scene_up = "_scene_up",
    waypoint = "_waypoint",
});

thread_local! {
    static NAMES: Names = Names::default();
    static SCENE_NAMES: [StringName; SCENES.len()] = SCENES.map(StringName::from);
    static STATE_NAMES: [StringName; super::plain::STATES.len()] =
        super::plain::STATES.map(StringName::from);
}

type Obj = Gd<Object>;

fn more(of: &mut Obj, name: &StringName, by: i64) {
    let had = read::<i64>(of, name);
    write(of, name, had + by);
}

/// The answer `r` into `brain`'s fields and the intent, `flags` being what it was asked with.
pub(crate) fn apply(brain: &mut Obj, t: &Think, flags: i64, r: &[f64], out: &mut Obj) {
    let events = r[12] as i64;
    NAMES.with(|k| {
        if flags & STYLED != 0
            && let Some(mut style) = held::<Object>(brain, &k.style)
        {
            style_told(&mut style, r[8], r[9], r[10]);
        }
        more(brain, &k.bodies_native, 1);
        let at = read::<Vector3>(t.me, &k.position);
        if t.seen.is_some() {
            standoff(brain, at, t.now);
        }
        errand(k, brain, events, r[15] as i64, t.now);
        happened(k, brain, events, r);
        if let Some(mut rng) = held::<Object>(brain, &k.rng) {
            write(&mut rng, &k.counter, r[7] as i64);
        }
        if let Some(mut aim) = held::<Object>(brain, &k.aim) {
            write(&mut aim, &k.yaw, r[1]);
            write(&mut aim, &k.pitch, r[2]);
        }
        intent(k, brain, r, out);
        SCENE_NAMES.with(|names| {
            if let Some(name) = names.get(r[16] as usize) {
                write(brain, &k.scene, name.clone());
            }
        });
        let up = t.seen.map_or(0.0, |seen| {
            f64::from(read::<Vector3>(seen, &k.position).y) - f64::from(at.y)
        });
        write(brain, &k.scene_up, up);
    });
    walked(brain, r[11] as i64, events, t.now);
}

/// `GSBotPickup`'s errand after the think: dropped, or idle since `now`.
fn errand(k: &Names, brain: &mut Obj, events: i64, what: i64, now: f64) {
    if events & event::LOOKED != 0 {
        more(brain, &k.looks_native, 1);
        return;
    }
    let Some(mut pickup) = held::<Object>(brain, &k.pickup) else {
        return;
    };
    if events & event::BUSY != 0 {
        // Else the mind dropped its errand itself.
        if pickup.get(&k.errand_mind) != brain.get(&k.mind) {
            cancel(k, &mut pickup);
        }
    } else if what == ROAMED {
        let urgent =
            held::<Object>(brain, &k.goal).is_some_and(|goal| read::<bool>(&goal, &k.urgent));
        if !urgent {
            cancel(k, &mut pickup);
            write(&mut pickup, &k.errand_last, now);
            if let Some(mut mind) = held::<GSSimBotMind>(&pickup, &k.errand_mind) {
                mind.bind_mut().errand.plan.last = now;
            }
        }
    }
}

/// `GSBotPickup.cancel`; by name while a mind still holds the errand.
fn cancel(k: &Names, pickup: &mut Obj) {
    if pickup.get(&k.errand_mind).object_id().is_some() {
        static PICKUP: crate::stock::Stock =
            crate::stock::Stock::new("gs_bot_pickup.gd", &["cancel"]);
        if PICKUP.extends(pickup)
            && PICKUP.own(pickup) == 0
            && let Ok(mut native) = pickup
                .get(&k.errand_mind)
                .try_to::<Gd<crate::brain::GSSimBotMind>>()
        {
            native.bind_mut().errand.plan.cancel();
        } else {
            pickup.call(&k.cancel, &[]);
        }
        return;
    }
    write(pickup, &k.errand, -1i64);
    write(pickup, &k.pressed_at, -1.0);
}

/// The first shot of an engagement, a search or a sound given up, a waypoint picked.
fn happened(k: &Names, brain: &mut Obj, events: i64, r: &[f64]) {
    if events & event::FIRST_SHOT != 0
        && let Some(mut aim) = held::<Object>(brain, &k.aim)
    {
        write(&mut aim, &k.first_shot_at, r[26]);
        write(&mut aim, &k.first_shot_error, r[27]);
    }
    if events & event::SEARCHED != 0 {
        write(brain, &k.last_seen_pos, Vector3::INF);
    }
    if events & event::HEARD_OUT != 0 {
        write(brain, &k.heard_at, f64::NEG_INFINITY);
        write(brain, &k.hurt_at, f64::NEG_INFINITY);
    }
    if events & event::PICKED != 0
        && let Some(mind) = held::<GSSimBotMind>(brain, &k.mind)
    {
        let told = mind.bind().pick_told();
        if let &[to, known] = told.as_slice() {
            write(brain, &k.waypoint, to);
            write(brain, &k.known_enemy, known);
            more(brain, &k.picks_native, 1);
        }
    }
}

fn intent(k: &Names, brain: &mut Obj, r: &[f64], out: &mut Obj) {
    let state = r[6] as usize;
    let job = held::<Object>(brain, &k.goal)
        .filter(|goal| state == 0 && read::<Vector3>(goal, &k.dest) != Vector3::INF);
    if let Some(goal) = job {
        out.set(&k.state, &goal.get(&k.kind));
    } else {
        STATE_NAMES.with(|names| {
            if let Some(name) = names.get(state) {
                write(out, &k.state, name.clone());
            }
        });
    }
    write(out, &k.stick, Vector2::new(r[3] as f32, r[4] as f32));
    let buttons = r[5] as i64;
    if buttons == 0 {
        return;
    }
    write(out, &k.fire, buttons & press::FIRE != 0);
    write(out, &k.crouch, buttons & press::CROUCH != 0);
    write(out, &k.jump, buttons & press::JUMP != 0);
    write(out, &k.walk, buttons & press::WALK != 0);
    write(out, &k.air_jump, buttons & press::AIR_JUMP != 0);
    if buttons & press::USE != 0 {
        write(out, &k.using, true);
    }
    if buttons & press::THROW != 0 {
        write(out, &k.throw, true);
        write(brain, &k.grenade_ready, false);
    }
}

/// The suite's counters; the slot of `GSBotClock` the think's time belongs to.
pub(crate) fn count(brain: &mut Obj, what: i64, state: i64, fought: bool, flags: i64) -> i64 {
    NAMES.with(|k| {
        if flags & STYLED != 0 {
            more(brain, &k.styles_native, 1);
        }
        if fought {
            more(brain, &k.fights_native, 1);
            if flags & GOING != 0 || (flags & PRESSING != 0 && state != S_RETREAT) {
                more(brain, &k.fights_going, 1);
            }
            return part::FIGHT;
        }
        more(brain, &k.calms_native, 1);
        if what != ROAM {
            more(brain, &k.calms_acted, 1);
        }
        match what {
            RECALLED => {
                more(brain, &k.recalls_native, 1);
                if state == S_SEARCH {
                    part::SEARCH
                } else {
                    part::LISTEN
                }
            }
            ROAMED => {
                more(brain, &k.roams_native, 1);
                part::ROAM
            }
            FETCHED => {
                more(brain, &k.fetches_native, 1);
                part::PICKUP
            }
            _ => part::STYLE,
        }
    })
}

/// `GSBotBrain._standoff`: how long the bot has fought from about here.
pub(crate) fn standoff(brain: &mut Obj, at: Vector3, now: f64) {
    NAMES.with(|k| {
        let last = brain
            .get(&k.fight_last)
            .try_to_relaxed::<f64>()
            .unwrap_or(f64::NEG_INFINITY);
        let spot = read::<Vector3>(brain, &k.fight_spot);
        if now - last > STALE_AFTER || f64::from(at.distance_to(spot)) > STALE_MOVE {
            write(brain, &k.fight_spot, at);
            write(brain, &k.fight_since, now);
        }
        write(brain, &k.fight_last, now);
    });
}

/// The phase a think on the mind left the style in, by name when the style's class takes it itself: its stream's
/// `counter`, the `phase`, and a bit per phase `begun`.
pub(crate) fn style_told(style: &mut Obj, counter: f64, phase: f64, begun: f64) {
    NAMES.with(|k| {
        if STYLE.own(style) != 0 {
            let args = [counter.to_variant(), phase.to_variant(), begun.to_variant()];
            style.call(&k.told, &args);
            return;
        }
        if let Some(mut rng) = held::<Object>(style, &k.rng) {
            write(&mut rng, &k.counter, counter as i64);
        }
        write(style, &k.phase, phase as i64);
        let bits = begun as i64;
        if bits == 0 {
            return;
        }
        let mut entered: VarDictionary = read(style, &k.entered);
        for (i, key) in PHASES.iter().enumerate() {
            if bits & (1 << i) != 0 {
                let had = entered
                    .get(*key)
                    .and_then(|v| v.try_to_relaxed::<i64>().ok())
                    .unwrap_or(0);
                entered.set(*key, had + 1);
            }
        }
    });
}

/// `GSBotBrain._walked`: a native walk into script's copy, the `passed` corners or the whole of a new route, and the
/// ride reached.
pub(crate) fn walked(brain: &mut Obj, passed: i64, events: i64, now: f64) {
    if passed <= 0 && events & (event::ROUTE | event::ENDED | event::RIDE) == 0 {
        return;
    }
    NAMES.with(|k| {
        if passed > 0 {
            more(brain, &k.corners_native, passed);
            let from = passed as usize;
            let road = read::<PackedVector3Array>(brain, &k.route);
            let rest = road.as_slice().get(from..).unwrap_or_default();
            write(brain, &k.route, PackedVector3Array::from(rest));
            let rides = read::<PackedInt32Array>(brain, &k.route_rides);
            let rest = rides.as_slice().get(from..).unwrap_or_default();
            write(brain, &k.route_rides, PackedInt32Array::from(rest));
        }
        let Some(mind) = held::<GSSimBotMind>(brain, &k.mind) else {
            return;
        };
        if events & event::ROUTE != 0 {
            more(brain, &k.routes_native, 1);
            let (goal, corners, rides) = {
                let mind = mind.bind();
                (mind.road_goal(), mind.road_corners(), mind.road_rides())
            };
            write(brain, &k.route_goal, goal);
            write(brain, &k.route, corners);
            write(brain, &k.route_rides, rides);
            brain.set(&k.road_mind, &mind.to_variant());
            write(brain, &k.road_goal, goal);
            write(brain, &k.road_dirty, false);
        }
        if events & event::ENDED != 0
            && read::<Vector3>(brain, &k.route_goal) == read::<Vector3>(brain, &k.waypoint)
        {
            // As near as may be: somewhere else next.
            write(brain, &k.waypoint, Vector3::INF);
        }
        if events & event::RIDE != 0 {
            more(brain, &k.rides_native, 1);
            let told = mind.bind().ride_told();
            ride(k, brain, &mind, told.as_slice(), now);
        }
    });
}

/// The ride the mind reached, and the ladder ride it began there.
fn ride(k: &Names, brain: &mut Obj, mind: &Gd<GSSimBotMind>, r: &[f64], now: f64) {
    if r.first().is_some_and(|&id| id >= 0.0) {
        write(brain, &k.ride_reached, r[0] as i64);
    }
    if r.len() < LADDER_ROW {
        return;
    }
    let v = |at: usize| Vector3::new(r[at] as f32, r[at + 1] as f32, r[at + 2] as f32);
    let made = ResourceLoader::singleton()
        .load(CLIMB)
        .map(|script| script.upcast::<Object>().call(&k.new, &[]))
        .and_then(|climb| climb.try_to::<Gd<Object>>().ok());
    let Some(mut climb) = made else {
        return;
    };
    write(&mut climb, &k.box_, Aabb::new(v(1), v(4)));
    write(&mut climb, &k.to, v(7));
    write(&mut climb, &k.since, now);
    brain.set(&k.climb, &climb.to_variant());
    brain.set(&k.climb_mind, &mind.to_variant());
    more(brain, &k.climbs_native, 1);
}
