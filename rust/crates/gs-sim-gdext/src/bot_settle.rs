//! `GSSimBotMind::row_settle_into`: what a bot's plain thinks did, written straight onto the script brain that mirrors
//! it. GSBotBrain calls it when script joins a think or reads the brain; the thinks themselves never come here.

use crate::brain::{GSSimBotMind, gv};
use crate::think_all::opt;
use godot::prelude::*;

/// `row_settle`'s values: where the script counts, the tricks and the memory begin.
const COUNTS: usize = 23;
const TRICKS: usize = 35;
const MEMORY: usize = 41;
/// `row_settle` value 7.
const STYLED: i64 = 1;
const MARKED: i64 = 2;
const FREED: i64 = 4;
/// Where `row_marks`' phases begin.
const BEGUN: usize = 8;
/// GSBotBrain.B_SCENES, GSBotStyle.PHASE_NAMES and the keys of GSBotTricks.counts, in their order.
const SCENES: [&str; 6] = ["fight", "close", "chase", "flee", "roam", "cover"];
const PHASES: [&str; 5] = ["", "hide", "return", "move", "hold"];
const COUNTED: [&str; 6] = ["slide", "hop", "wall", "wall_jump", "crouch", "air_jump"];

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names written here, made once a mind.
        pub(crate) struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    aim, style, tricks, pickup, _unstick, _rng,
    // The brain.
    _now, _batch_dt, _batch_blind, _batch_looks, _batch_ways, _waypoint, _scan_turn, _scene, _scene_up, _last_seen_vel,
    _fight_spot, _fight_since, _fight_last, _hesitate_until, _roll_stop, _roll_crouch, _roll_cover, _stranded_logged,
    _route_goal, _route, _route_rides, _road_mind, _road_goal, _road_dirty,
    // Its memory.
    target_id, _visible, _blind_until, _hurt_pending_at, _hurt_pending_from, _hurt_at, _hurt_from, _heard_seq, _heard_at,
    _heard_pos, _chase_sound, _last_seen_at, _last_seen_pos, _lost_at, _peeking, _chase_lost, _grenade_ready, _known_enemy,
    // Its aim, stream, unstick, style, tricks and pick-up.
    yaw, pitch, react_at, engaged_at, seen_at, first_shot_at, first_shot_error, last_seen_at, _counter, level, total,
    entered, told, counts, cancel,
    // Its thinks, as the script counts them.
    senses_native, bodies_native, styles_native, fights_native, fights_going, calms_native, calms_acted, recalls_native,
    roams_native, fetches_native, looks_native, routes_native, corners_native,
}

/// Writes one of the script's fields.
fn set(on: &mut Gd<Object>, name: &StringName, value: &Variant) {
    on.set(name, value);
}

/// Adds to one of the script's counters.
fn count(on: &mut Gd<Object>, name: &StringName, by: i64) {
    if by != 0 {
        let now = on.get(name).try_to_relaxed::<i64>().unwrap_or(0);
        on.set(name, &(now + by).to_variant());
    }
}

/// Adds to one entry of a script dictionary of counts.
fn count_in(on: &Gd<Object>, name: &StringName, key: &Variant, by: i64) {
    if by != 0
        && let Ok(mut counts) = on.get(name).try_to::<VarDictionary>()
    {
        let now = counts.get(key).and_then(|n| n.try_to::<i64>().ok());
        counts.set(key, now.unwrap_or(0) + by);
    }
}

fn part(of: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    of.get(name).try_to::<Gd<Object>>().ok()
}

fn at3(r: &[f64], at: usize) -> Variant {
    Vector3::new(r[at] as f32, r[at + 1] as f32, r[at + 2] as f32).to_variant()
}

fn on(r: &[f64], at: usize) -> Variant {
    (r[at] != 0.0).to_variant()
}

fn whole(r: &[f64], at: usize) -> Variant {
    (r[at] as i64).to_variant()
}

/// The clocks, the view, the scene, the stand-off and the counts.
fn write_think(brain: &mut Gd<Object>, aim: &mut Gd<Object>, n: &Names, r: &[f64]) {
    let options = r[2] as i64;
    let is = |bit: i64| (options & bit != 0).to_variant();
    set(brain, &n._now, &r[0].to_variant());
    set(brain, &n._batch_dt, &r[1].to_variant());
    set(brain, &n._batch_blind, &is(opt::BLIND));
    set(brain, &n._batch_looks, &is(opt::FETCH));
    set(brain, &n._batch_ways, &is(opt::WAYS));
    set(brain, &n._scan_turn, &whole(r, 3));
    set(aim, &n.yaw, &r[4].to_variant());
    set(aim, &n.pitch, &r[5].to_variant());
    let scene = SCENES[(r[10] as usize).min(SCENES.len() - 1)];
    set(brain, &n._scene, &StringName::from(scene).to_variant());
    set(brain, &n._scene_up, &r[11].to_variant());
    set(brain, &n._last_seen_vel, &at3(r, 12));
    set(brain, &n._fight_spot, &at3(r, 15));
    set(brain, &n._fight_since, &r[18].to_variant());
    set(brain, &n._fight_last, &r[19].to_variant());
    let counters = [
        &n.senses_native,
        &n.styles_native,
        &n.fights_native,
        &n.fights_going,
        &n.calms_native,
        &n.calms_acted,
        &n.recalls_native,
        &n.roams_native,
        &n.fetches_native,
        &n.looks_native,
        &n.routes_native,
        &n.corners_native,
    ];
    for (name, by) in counters.into_iter().zip(&r[COUNTS..]) {
        count(brain, name, *by as i64);
    }
    count(brain, &n.bodies_native, r[COUNTS] as i64);
}

/// An engagement, and the phases a style began.
fn write_marks(
    brain: &mut Gd<Object>,
    aim: &mut Gd<Object>,
    style: &Gd<Object>,
    n: &Names,
    m: &[f64],
) {
    let seen = if m[1] == f64::NEG_INFINITY {
        f64::NAN
    } else {
        m[1]
    };
    set(aim, &n.react_at, &m[0].to_variant());
    set(aim, &n.engaged_at, &m[1].to_variant());
    set(aim, &n.seen_at, &seen.to_variant());
    set(aim, &n.first_shot_at, &m[2].to_variant());
    set(aim, &n.first_shot_error, &m[3].to_variant());
    set(brain, &n._hesitate_until, &m[4].to_variant());
    set(brain, &n._roll_stop, &on(m, 5));
    set(brain, &n._roll_crouch, &on(m, 6));
    set(brain, &n._roll_cover, &on(m, 7));
    for (phase, began) in PHASES.iter().zip(&m[BEGUN..]).skip(1) {
        count_in(style, &n.entered, &phase.to_variant(), *began as i64);
    }
}

/// `memory_state`'s row, onto the brain and its aim.
fn write_memory(brain: &mut Gd<Object>, aim: &mut Gd<Object>, n: &Names, m: &[f64]) {
    let mut put = |name: &StringName, value: Variant| set(brain, name, &value);
    put(&n.target_id, whole(m, 0));
    put(&n._visible, on(m, 1));
    put(&n._blind_until, m[2].to_variant());
    put(&n._hurt_pending_at, m[3].to_variant());
    put(&n._hurt_pending_from, at3(m, 4));
    put(&n._hurt_at, m[7].to_variant());
    put(&n._hurt_from, at3(m, 8));
    put(&n._heard_seq, whole(m, 11));
    put(&n._heard_at, m[12].to_variant());
    put(&n._heard_pos, at3(m, 13));
    put(&n._chase_sound, on(m, 16));
    put(&n._last_seen_at, m[17].to_variant());
    put(&n._last_seen_pos, at3(m, 18));
    put(&n._lost_at, m[21].to_variant());
    put(&n._peeking, on(m, 22));
    put(&n._chase_lost, on(m, 23));
    put(&n._grenade_ready, on(m, 24));
    put(&n._known_enemy, at3(m, 25));
    set(aim, &n.target_id, &whole(m, 28));
    set(aim, &n.last_seen_at, &m[29].to_variant());
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// `row_settle` with all it points to (`row_marks`, `row_road`, the unstick's part), written onto `brain`, the
    /// GSBotBrain of this mind, and the parts it holds. The style's `told` and the pick-up's `cancel` are called, as a
    /// game may replace them; nothing here is borrowed meanwhile, so they may ask this mind.
    #[func(gd_self)]
    pub(crate) fn row_settle_into(mut this: Gd<Self>, mut brain: Gd<Object>) {
        crate::calls::hit("GSSimBotMind.row_settle_into");
        thread_local! {
            static NAMES: Names = Names::new();
        }
        NAMES.with(|n| {
            let (r, marks, freed, road, waypoint) = {
                let mut mind = this.bind_mut();
                let r = mind.settled();
                let told = r[7] as i64;
                let marks = (told & MARKED != 0).then(|| mind.marks());
                let freed = (told & FREED != 0).then(|| mind.freed());
                (r, marks, freed, mind.road_taken(), mind.row_goes_to())
            };
            let parts = (
                part(&brain, &n.aim),
                part(&brain, &n.style),
                part(&brain, &n.tricks),
                part(&brain, &n._unstick),
            );
            let (Some(mut aim), Some(mut style), Some(tricks), Some(mut unstick)) = parts else {
                godot_error!("GSSimBotMind.row_settle_into: not a GSBotBrain");
                return;
            };
            write_think(&mut brain, &mut aim, n, &r);
            if r[2] as i64 & opt::PICKS != 0 {
                set(&mut brain, &n._waypoint, &waypoint.to_variant());
            }
            if let Some(mut rng) = part(&brain, &n._rng) {
                set(&mut rng, &n._counter, &whole(&r, 6));
            }
            if let Some(m) = marks {
                write_marks(&mut brain, &mut aim, &style, n, &m);
            }
            if r[7] as i64 & STYLED != 0 {
                let (counter, phase) = (r[8].to_variant(), r[9].to_variant());
                style.call(&n.told, &[counter, phase, 0.0.to_variant()]);
            }
            if r[20] != 0.0
                && let Some(mut pickup) = part(&brain, &n.pickup)
            {
                pickup.call(&n.cancel, &[]);
            }
            let passed = r[21] as usize;
            if let Some((goal, corners, rides)) = road {
                let left = passed.min(corners.len());
                let corners: PackedVector3Array = corners[left..].iter().copied().map(gv).collect();
                let rides = PackedInt32Array::from(&rides[passed.min(rides.len())..]);
                let goal = gv(goal).to_variant();
                set(&mut brain, &n._route_goal, &goal);
                set(&mut brain, &n._route, &corners.to_variant());
                set(&mut brain, &n._route_rides, &rides.to_variant());
                set(&mut brain, &n._road_mind, &this.to_variant());
                set(&mut brain, &n._road_goal, &goal);
                set(&mut brain, &n._road_dirty, &false.to_variant());
            } else if passed > 0 {
                if let Ok(way) = brain.get(&n._route).try_to::<PackedVector3Array>() {
                    set(&mut brain, &n._route, &way.subarray(passed..).to_variant());
                }
                if let Ok(way) = brain.get(&n._route_rides).try_to::<PackedInt32Array>() {
                    set(
                        &mut brain,
                        &n._route_rides,
                        &way.subarray(passed..).to_variant(),
                    );
                }
            }
            if let Some((level, freed)) = freed {
                set(&mut unstick, &n.level, &level.to_variant());
                count(&mut unstick, &n.total, freed.windows);
                if freed.unrouted {
                    let nowhere = Vector3::splat(f32::INFINITY).to_variant();
                    set(&mut brain, &n._waypoint, &nowhere);
                    set(&mut brain, &n._route_goal, &nowhere);
                    set(&mut brain, &n._road_goal, &nowhere);
                }
                if freed.calmed {
                    set(&mut brain, &n._stranded_logged, &false.to_variant());
                }
            }
            for (key, by) in COUNTED.iter().zip(&r[TRICKS..MEMORY]) {
                let key = StringName::from(*key).to_variant();
                count_in(&tricks, &n.counts, &key, *by as i64);
            }
            write_memory(&mut brain, &mut aim, n, &r[MEMORY..]);
        });
    }
}
