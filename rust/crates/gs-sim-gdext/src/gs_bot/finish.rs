//! The end of a think: `GSSimBotMind.think_act`'s answer into the brain's fields and its intent, and what the mind
//! left of the tricks, the unstick and the ladder ride. A brain's own `_finish`, `_free_if_stuck`, `_stuck_act`,
//! `_side_floor`, `_climb_step` and `_ride_out` are called by name, and only when its class has one.

use super::sync::log_script;
use super::unstick;
use super::walked;
use crate::brain::GSSimBotMind;
use crate::brain_think::flag;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::classes::{Os, Time};
use godot::prelude::*;

static BRAIN: Stock = Stock::new(
    "gs_bot_brain.gd",
    &[
        "_free_if_stuck",
        "_stuck_act",
        "_side_floor",
        "_climb_step",
        "_ride_out",
        "_finish",
        "_think_ask",
        "_clock_fold",
    ],
);
const OWN_FREE: u32 = 1;
const OWN_STUCK: u32 = 1 << 1;
const OWN_FLOOR: u32 = 1 << 2;
const OWN_CLIMB: u32 = 1 << 3;
const OWN_RIDE: u32 = 1 << 4;
const OWN_FINISH: u32 = 1 << 5;
const OWN_ASK: u32 = 1 << 6;

/// `GSBotBrain`'s T_* words: how much of a think is done.
pub(crate) const T_SCRIPT: i64 = 0;
pub(crate) const T_ACTED: i64 = 1;
const T_TRICKED: i64 = 2;
const T_DONE: i64 = 3;
/// `GSBotBrain`'s ST_DONE and ST_WALL.
const DONE: i64 = 0;
const WALL: i64 = 9;
/// `GSBotTricks.R_PROBE`.
const PROBE: i64 = 8;
/// `GSBotBrain`'s SIDE_REACH, SIDE_SLACK and SIDE_RISE.
const SIDE_REACH: f64 = 1.0;
const SIDE_SLACK: f64 = 0.5;
const SIDE_RISE: f64 = 1.0;
/// `GSBotLinks`' ids of hops, ladders and stitches.
const HOP: i64 = 4_000_000;
const LADDER: i64 = 5_000_000;
const STITCH: i64 = 6_000_000;
const CHANNEL: &str = "gs.bot";
const STRANDED: &str =
    "bot stranded: stuck with every unstick step tried, the game should respawn it";
/// `GSBotTricks._COUNT_KEYS`.
const COUNTS: [&str; 6] = ["slide", "hop", "wall", "wall_jump", "crouch", "air_jump"];

names!(Names {
    active,
    add,
    aim,
    apply,
    counts,
    crouch,
    jump,
    kind,
    dest,
    id,
    lap,
    last,
    level,
    nudge_to,
    on,
    pitch,
    policy,
    position,
    profile,
    replan,
    ride,
    settings,
    state,
    stick = "move",
    strafe,
    stranded,
    stranded_sec,
    style,
    take,
    target_id,
    tricks,
    urgent,
    goal,
    walkable_near,
    warn,
    yaw,
    aim_mind = "_n",
    climb = "_climb",
    climb_mind = "_climb_mind",
    climb_step = "_climb_step",
    clock = "_clock",
    clock_fold = "_clock_fold",
    finish = "_finish",
    free_if_stuck = "_free_if_stuck",
    mind = "_mind",
    ride_out = "_ride_out",
    ride_reached = "_ride_reached",
    rng = "_rng",
    route_goal = "_route_goal",
    scene = "_scene",
    scene_up = "_scene_up",
    side_floor = "_side_floor",
    stranded_logged = "_stranded_logged",
    stuck_act = "_stuck_act",
    unstick = "_unstick",
    visible = "_visible",
    waypoint = "_waypoint",
});

thread_local! {
    static NAMES: Names = Names::default();
    static CLIMBING: StringName = StringName::from("climb");
    static STILL: [StringName; 2] = ["dead", "fight"].map(StringName::from);
    static GRAB: StringName = StringName::from("grab");
}

type Obj = Gd<Object>;

fn num(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

/// `Vector2.limit_length(1.0)`.
fn limited(v: Vector2) -> Vector2 {
    let len = v.length();
    if len > 0.0 && 1.0 < len { v / len } else { v }
}

/// What every step of a think's end is about.
pub(crate) struct Think<'a> {
    pub me: &'a Obj,
    pub seen: Option<&'a Obj>,
    pub world: Option<Obj>,
    pub now: f64,
}

impl Think<'_> {
    fn at(&self, k: &Names) -> Vector3 {
        read(self.me, &k.position)
    }

    pub(super) fn world(&self) -> Variant {
        self.world
            .as_ref()
            .map_or_else(Variant::nil, ToGodot::to_variant)
    }
}

/// `GSBotClock` while the profiler's parts are on.
fn clock(k: &Names, brain: &Obj) -> Option<Obj> {
    let clock = held::<Object>(brain, &k.clock)?;
    let script = clock.get_script()?.upcast::<Object>();
    read::<bool>(&script, &k.on).then_some(clock)
}

/// The answer `r` of a think the call did to its end, or to a wall it wants looked at, into `brain` and `out`: the T_*
/// word. `None`, with nothing changed, when script has a walk to do for it or the class asks for itself.
pub(crate) fn told(brain: &mut Obj, t: &Think, r: &[f64], out: &mut Obj) -> Option<i64> {
    let stage = r[0] as i64;
    if (stage != DONE && stage != WALL) || BRAIN.own(brain) & OWN_ASK != 0 {
        return None;
    }
    let flags = NAMES.with(|k| flags(k, brain, t.seen.is_some()))?;
    Some(taken(brain, t, since(brain), flags, r, out))
}

/// Whether the brain's class has its own `_think_ask`.
pub(super) fn asks(brain: &Obj) -> bool {
    BRAIN.own(brain) & OWN_ASK != 0
}

/// The time a part of a think starts at, 0 while `GSBotClock` is off.
pub(super) fn since(brain: &Obj) -> i64 {
    NAMES
        .with(|k| clock(k, brain))
        .map_or(0, |_| Time::singleton().get_ticks_usec() as i64)
}

/// `GSBotClock.add` of the part begun at [`since`]'s answer.
pub(super) fn timed(brain: &Obj, part: i64, since: i64) {
    if since == 0 {
        return;
    }
    NAMES.with(|k| {
        if let Some(mut clock) = clock(k, brain) {
            let elapsed = Time::singleton().get_ticks_usec() as i64 - since;
            charge(&mut clock, part, elapsed);
        }
    });
}

/// `GSBotBrain._think_ask`'s flags, as far as the answer's taking reads them.
fn flags(k: &Names, brain: &Obj, seen: bool) -> Option<i64> {
    let goal: Obj = held(brain, &k.goal)?;
    let style: Obj = held(brain, &k.style)?;
    let active = read::<bool>(&style, &k.active);
    if !seen {
        return Some(if active { walked::STYLED } else { 0 });
    }
    let urgent = read::<bool>(&goal, &k.urgent);
    let bound = read::<Vector3>(&goal, &k.dest) != Vector3::INF;
    let presses = bound && GRAB.with(|grab| read::<StringName>(&goal, &k.kind) == *grab);
    let mut flags = 0;
    if urgent && bound {
        flags |= walked::GOING;
    }
    if presses {
        flags |= walked::PRESSING;
    }
    if active && !urgent && !presses {
        flags |= walked::STYLED;
    }
    Some(flags)
}

/// The answer `r` into `brain` and `out`, and all of what it stopped for that is not a walk: `T_SCRIPT` when a walk is
/// still to do. `since` is when the asking began, 0 untimed.
pub(crate) fn taken(
    brain: &mut Obj,
    t: &Think,
    since: i64,
    flags: i64,
    r: &[f64],
    out: &mut Obj,
) -> i64 {
    walked::apply(brain, t, flags, r, out);
    let part = walked::count(brain, r[15] as i64, r[6] as i64, t.seen.is_some(), flags);
    timed(brain, part, since);
    NAMES.with(|k| match r[0] as i64 {
        DONE if flags & flag::ACT_ONLY != 0 => T_ACTED,
        DONE => {
            rested(k, brain, t, r, out);
            T_DONE
        }
        WALL => {
            if let Some(mut tricks) = held::<Object>(brain, &k.tricks) {
                let args = [
                    PROBE.to_variant(),
                    brain.get(&k.mind),
                    t.me.to_variant(),
                    t.world(),
                    brain.get(&k.rng),
                    out.to_variant(),
                ];
                if let (Some(mut mind), Some(mut rng)) = (
                    held::<GSSimBotMind>(brain, &k.mind),
                    held::<Object>(brain, &k.rng),
                ) {
                    take_tricks(&mut tricks, &mut mind, t, &mut rng, out, PROBE);
                } else {
                    tricks.call(&k.take, &args);
                }
            }
            T_TRICKED
        }
        _ => T_SCRIPT,
    })
}

/// A think done to its end: its tricks counted, and what its unstick asks for on the intent.
fn rested(k: &Names, brain: &mut Obj, t: &Think, r: &[f64], out: &mut Obj) {
    if let Some(tricks) = held::<Object>(brain, &k.tricks) {
        count_tricks(&tricks, r[14] as i64);
    }
    let Some(mut stick) = held::<Object>(brain, &k.unstick) else {
        return;
    };
    let stuck = r[13] as i64;
    if brain.get(&k.climb).object_id().is_some() {
        return;
    }
    // With nothing to free it from and nothing left of the last time, there is nothing to say.
    let settled = stuck == 0 && read::<i64>(&stick, &k.level) == 0;
    if settled && !read::<bool>(brain, &k.stranded_logged) {
        return;
    }
    if unstick::take(&mut stick, stuck, t.at(k), t.world.as_ref()) == 0 {
        write(brain, &k.stranded_logged, false);
    } else {
        act_stuck(k, brain, t, out);
    }
}

/// `GSBotTricks.count`: the tricks packed in `r`, `GSSimBotMind.tricks_step`'s answer.
pub(crate) fn count_tricks(tricks: &Obj, r: i64) {
    if r & 0xFFFF_FF00 == 0 {
        return;
    }
    let mut counts: VarDictionary = NAMES.with(|k| read(tricks, &k.counts));
    for (i, key) in COUNTS.iter().enumerate() {
        let n = (r >> (8 + 4 * i)) & 15;
        if n != 0 {
            let key = StringName::from(*key).to_variant();
            let had = counts
                .get(&key)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            counts.set(&key, had + n);
        }
    }
}

/// `GSBotBrain._finish`, by name when the class has its own.
pub(crate) fn finish(
    brain: &mut Obj,
    t: &Think,
    p: &Variant,
    dt: f64,
    did: i64,
    out: &mut Obj,
) -> Variant {
    if BRAIN.own(brain) & OWN_FINISH == 0 {
        end(brain, t, p, dt, did, out);
        return out.to_variant();
    }
    let args = [
        t.me.to_variant(),
        t.world(),
        p.clone(),
        t.now.to_variant(),
        dt.to_variant(),
        did.to_variant(),
        out.to_variant(),
    ];
    NAMES.with(|k| brain.call(&k.finish, &args))
}

/// The stock end of a think: the view, the tricks and the unstick where the mind did not do them, a policy's say, the
/// ladder ride, and the ride the bot reached.
pub(crate) fn end(brain: &mut Obj, t: &Think, p: &Variant, dt: f64, did: i64, out: &mut Obj) {
    NAMES.with(|k| {
        let Some(mut aim) = held::<Object>(brain, &k.aim) else {
            return;
        };
        out.set(&k.yaw, &aim.get(&k.yaw));
        out.set(&k.pitch, &aim.get(&k.pitch));
        let mut timed = clock(k, brain);
        lap(k, &mut timed, 4);
        if did < T_TRICKED {
            tricks(k, brain, t, p, dt, out);
        }
        let target = if read::<bool>(brain, &k.visible) {
            read::<i64>(brain, &k.target_id)
        } else {
            -1
        };
        write(out, &k.target_id, target);
        let riding = brain.get(&k.climb).object_id().is_some();
        if !riding && read::<i64>(brain, &k.ride_reached) < 0 {
            policy(k, brain, &mut aim, t, p, dt, out);
        }
        lap(k, &mut timed, 5);
        let own = BRAIN.own(brain);
        if riding {
            if own & OWN_CLIMB != 0 {
                let args = [t.me.to_variant(), t.now.to_variant(), out.to_variant()];
                brain.call(&k.climb_step, &args);
            } else {
                climb(k, brain, &mut aim, t, out);
            }
            if let Some(mut stick) = held::<Object>(brain, &k.unstick) {
                unstick::reset(&mut stick, t.at(k), t.now);
            }
        } else if did < T_DONE {
            if own & OWN_FREE != 0 {
                let me = t.me.to_variant();
                let args = [me, t.world(), t.now.to_variant(), out.to_variant()];
                brain.call(&k.free_if_stuck, &args);
            } else {
                free(brain, t, out);
            }
        }
        lap(k, &mut timed, 6);
        let os = Os::singleton();
        if timed.is_some() && os.get_thread_caller_id() == os.get_main_thread_id() {
            if own & (1 << 7) != 0 {
                brain.call(&k.clock_fold, &[]);
            } else if let Some(mut clock) = timed
                && let Ok(mut script) = brain.get("_phase_script").try_to::<Obj>()
            {
                let mut us = script
                    .get("phase_us")
                    .try_to::<PackedInt64Array>()
                    .unwrap_or_default();
                let mut calls = script
                    .get("phase_calls")
                    .try_to::<PackedInt64Array>()
                    .unwrap_or_default();
                fold(&mut clock, &mut us, &mut calls);
                script.set("phase_us", &us.to_variant());
                script.set("phase_calls", &calls.to_variant());
            }
        }
        if own & OWN_RIDE != 0 {
            brain.call(&k.ride_out, &[out.to_variant()]);
        } else {
            let ride = read::<i64>(brain, &k.ride_reached);
            if (HOP..LADDER).contains(&ride) || ride >= STITCH {
                write(out, &k.jump, true);
            }
            write(out, &k.ride, ride);
            write(brain, &k.ride_reached, -1i64);
        }
        brain.set(&k.last, &out.to_variant());
    });
}

fn lap(_k: &Names, clock: &mut Option<Obj>, phase: i64) {
    if let Some(clock) = clock {
        let now = Time::singleton().get_ticks_usec() as i64;
        let elapsed = now - clock.get("at").to::<i64>();
        charge(clock, phase, elapsed);
        clock.set("at", &now.to_variant());
    }
}

/// `GSBotTricks.apply` after a think script walked itself.
fn tricks(k: &Names, brain: &Obj, t: &Think, p: &Variant, dt: f64, out: &Obj) {
    let (Some(mut tricks), Some(aim)) = (
        held::<Object>(brain, &k.tricks),
        held::<Object>(brain, &k.aim),
    ) else {
        return;
    };
    let mind = brain.get(&k.mind);
    let args = [
        t.me.to_variant(),
        t.world(),
        p.clone(),
        brain.get(&k.rng),
        brain.get(&k.scene),
        brain.get(&k.scene_up),
        aim.get(&k.yaw),
        t.now.to_variant(),
        dt.to_variant(),
        out.to_variant(),
        if mind.object_id().is_none() {
            aim.get(&k.aim_mind)
        } else {
            mind
        },
    ];
    static TRICKS: Stock = Stock::new("gs_bot_tricks.gd", &["apply", "_apply_native"]);
    if !TRICKS.extends(&tricks) || TRICKS.own(&tricks) != 0 {
        tricks.call(&k.apply, &args);
        return;
    }
    let (Some(mut rng), Ok(profile)) = (held::<Object>(brain, &k.rng), p.try_to::<Obj>()) else {
        return;
    };
    let mut mind = args[10]
        .try_to::<Gd<GSSimBotMind>>()
        .ok()
        .or_else(|| tricks.get("_own").try_to().ok())
        .unwrap_or_else(|| {
            let mut mind = GSSimBotMind::new_gd();
            let key = rng.get("_key").to::<i64>();
            mind.bind_mut().set_keys(key, key);
            tricks.set("_own", &mind.to_variant());
            mind
        });
    super::receive::hand(&mut tricks, &mut mind, true);
    let mut pr = PackedFloat64Array::new();
    for field in [
        "jump",
        "trick_chain",
        "cover_crouch",
        "trick_delay",
        "air_jump",
        "wall_run",
        "slide",
    ] {
        pr.push(crate::game_frame::num(&profile, field));
    }
    pr.push(crate::game_frame::num(&tricks, "slide_speed"));
    tricks.set("_prof", &pr.to_variant());
    let mut bits = match brain.get(&k.scene).stringify().to_string().as_str() {
        "close" => 1,
        "chase" => 2,
        "flee" => 3,
        "roam" => 4,
        "cover" => 5,
        _ => 0,
    };
    for (name, bit) in [
        ("grounded", 8),
        ("wall_running", 16),
        ("air_jump_ready", 32),
    ] {
        if t.me.get(name).booleanize() {
            bits |= bit;
        }
    }
    if t.world.is_some() {
        bits |= 64;
    }
    for (name, bit) in [("jump", 128), ("crouch", 256), ("air_jump", 512)] {
        if out.get(name).booleanize() {
            bits |= bit;
        }
    }
    let result = mind.bind_mut().tricks_step(
        t.now,
        dt,
        num(brain, &k.scene_up),
        num(&aim, &k.yaw),
        num(out, &k.yaw),
        crate::game_frame::num(t.me, "health"),
        t.me.get("velocity").to(),
        out.get("move").to(),
        rng.get("_counter").to(),
        bits,
        pr,
    );
    take_tricks(
        &mut tricks,
        &mut mind,
        t,
        &mut rng,
        &mut out.clone(),
        result,
    );
}

/// The learned policy's say over the intent, for a brain that has one.
fn policy(k: &Names, brain: &Obj, aim: &mut Obj, t: &Think, p: &Variant, dt: f64, out: &mut Obj) {
    let Some(mut policy) = held::<Object>(brain, &k.policy) else {
        return;
    };
    static POLICY: Stock = Stock::new("gs_bot_policy.gd", &["active", "apply", "write"]);
    let hooks = POLICY.own(&policy);
    let id = brain.get(&k.id);
    let on = if !POLICY.extends(&policy) || hooks & 1 != 0 {
        policy.call(&k.active, vslice![p, id]).booleanize()
    } else {
        let Some(profile) = p.try_to::<Obj>().ok() else {
            return;
        };
        let share = crate::game_frame::num(&profile, "policy");
        let map = policy.get("map_key").stringify();
        !policy.get("net").is_nil()
            && share > 0.
            && policy.get("observe_fn").to::<Callable>().is_valid()
            && !map.is_empty()
            && policy
                .get("allowed_maps")
                .to::<PackedStringArray>()
                .as_slice()
                .contains(&map)
            && (varray!["gsbot-policy", id].to_variant().hash_u32() & 0xffff) as f64 / 65536.
                < share
    };
    if !on {
        return;
    }
    if !POLICY.extends(&policy) || hooks & 2 != 0 {
        policy.call(&k.apply, vslice![t.me, t.world(), p, dt, out]);
    } else {
        apply_policy(&mut policy, t, p, dt, out, hooks & 4 != 0);
    }
    // The view stays the brain's: its aim carries on from where the policy turned it.
    aim.set(&k.yaw, &out.get(&k.yaw));
    aim.set(&k.pitch, &out.get(&k.pitch));
}

/// `GSBotBrain._climb_step`: the legs while a ladder is climbed.
fn climb(k: &Names, brain: &mut Obj, aim: &mut Obj, t: &Think, out: &mut Obj) {
    let at = t.at(k);
    let step = held::<GSSimBotMind>(brain, &k.climb_mind)
        .map(|mut mind| mind.bind_mut().climb_step(at, t.now))
        .unwrap_or_default();
    let step = step.as_slice();
    let &[yaw, push, jump] = step else {
        brain.set(&k.climb, &Variant::nil());
        write(brain, &k.route_goal, Vector3::INF);
        brain.set(&k.climb_mind, &Variant::nil());
        return;
    };
    if !yaw.is_nan() {
        write(aim, &k.yaw, yaw);
        write(aim, &k.pitch, 0.0);
    }
    out.set(&k.yaw, &aim.get(&k.yaw));
    write(out, &k.pitch, 0.0);
    write(out, &k.stick, Vector2::new(0.0, push as f32));
    write(out, &k.jump, jump != 0.0);
    write(out, &k.crouch, false);
    CLIMBING.with(|name| write(out, &k.state, name.clone()));
}

/// `GSBotBrain._free_if_stuck`: a step of the unstick for a body that should be getting somewhere.
pub(crate) fn free(brain: &mut Obj, t: &Think, out: &mut Obj) {
    NAMES.with(|k| {
        let (Some(mut stick), Some(mind)) = (
            held::<Object>(brain, &k.unstick),
            held::<GSSimBotMind>(brain, &k.mind),
        ) else {
            return;
        };
        // A duel strafes on the spot by design; only travelling can be stuck.
        let pushing = f64::from(read::<Vector2>(out, &k.stick).length()) > 0.3
            && STILL.with(|still| !still.contains(&read::<StringName>(out, &k.state)));
        let after = held::<Object>(brain, &k.settings)
            .and_then(|s| held::<Object>(&s, &k.profile))
            .map_or(0.0, |p| num(&p, &k.stranded_sec));
        let world = t.world.as_ref();
        if unstick::step(&mut stick, mind, t.at(k), pushing, t.now, world, after) == 0 {
            write(brain, &k.stranded_logged, false);
        } else {
            act_stuck(k, brain, t, out);
        }
    });
}

/// `GSBotBrain._stuck_act`, by name when the class has its own.
fn act_stuck(k: &Names, brain: &mut Obj, t: &Think, out: &mut Obj) {
    if BRAIN.own(brain) & OWN_STUCK != 0 {
        let args = [t.me.to_variant(), t.world(), out.to_variant()];
        brain.call(&k.stuck_act, &args);
    } else {
        stuck(brain, t, out);
    }
}

/// What the unstick's step asks for, into the intent.
pub(crate) fn stuck(brain: &mut Obj, t: &Think, out: &mut Obj) {
    NAMES.with(|k| {
        let (Some(stick), Some(aim)) = (
            held::<Object>(brain, &k.unstick),
            held::<Object>(brain, &k.aim),
        ) else {
            return;
        };
        let at = t.at(k);
        if read::<bool>(&stick, &k.stranded) {
            write(out, &k.stranded, true);
            if !read::<bool>(brain, &k.stranded_logged) {
                write(brain, &k.stranded_logged, true);
                say_stranded(k, brain, at);
            }
        }
        if read::<bool>(&stick, &k.replan) {
            write(brain, &k.waypoint, Vector3::INF);
            write(brain, &k.route_goal, Vector3::INF);
        }
        if read::<bool>(&stick, &k.jump) {
            write(out, &k.jump, true);
        }
        if read::<bool>(&stick, &k.crouch) {
            write(out, &k.crouch, true);
        }
        let yaw = num(&aim, &k.yaw).to_radians();
        let side = num(&stick, &k.strafe);
        if side != 0.0 && floor_beside(k, brain, t, yaw, side) {
            let ahead = read::<Vector2>(out, &k.stick).y;
            write(out, &k.stick, limited(Vector2::new(side as f32, ahead)));
        }
        let to = read::<Vector3>(&stick, &k.nudge_to);
        if to != Vector3::INF {
            let d = Vector2::new(to.x, to.z) - Vector2::new(at.x, at.z);
            let len = d.length();
            if f64::from(len) > 0.01 {
                write(out, &k.stick, legs(yaw, d / len));
            }
        }
    });
}

/// `GSBotBrain._set_move`: the stick that walks `dir` on the ground with the view at `yaw` (radians).
fn legs(yaw: f64, dir: Vector2) -> Vector2 {
    let (sin, cos) = (yaw.sin(), yaw.cos());
    let ahead = Vector2::new(-sin as f32, -cos as f32);
    let right = Vector2::new(cos as f32, -sin as f32);
    limited(Vector2::new(dir.dot(right), dir.dot(ahead)))
}

fn say_stranded(k: &Names, brain: &Obj, at: Vector3) {
    let Some(mut log) = log_script() else {
        return;
    };
    let after = held::<Object>(brain, &k.settings)
        .and_then(|s| held::<Object>(&s, &k.profile))
        .map(|p| p.get(&k.stranded_sec))
        .unwrap_or_default();
    let mut fields = VarDictionary::new();
    fields.set("bot", &brain.get(&k.id));
    fields.set("at", at);
    fields.set("after", &after);
    let args = [
        CHANNEL.to_variant(),
        STRANDED.to_variant(),
        fields.to_variant(),
    ];
    log.call(&k.warn, &args);
}

/// `GSBotBrain._side_floor`, by name when the class has its own.
fn floor_beside(k: &Names, brain: &mut Obj, t: &Think, yaw: f64, side: f64) -> bool {
    if BRAIN.own(brain) & OWN_FLOOR != 0 {
        let args = [t.me.to_variant(), t.world()];
        let said = brain.call(&k.side_floor, &args);
        return said.try_to::<bool>().unwrap_or(false);
    }
    side_floor(k, t, yaw, side)
}

/// Whether the unstick's side-step lands on floor, so a bot freed by a door that opened does not step off a platform.
/// A game that cannot say (INF) is taken to have floor.
fn side_floor(k: &Names, t: &Think, yaw: f64, side: f64) -> bool {
    let Some(mut world) = t.world.clone() else {
        return true;
    };
    let reach = (side.signum() * SIDE_REACH) as f32;
    let to = t.at(k) + Vector3::new(yaw.cos() as f32, 0.0, -yaw.sin() as f32) * reach;
    let floor = super::world::walkable(&mut world, to);
    if floor == Vector3::INF {
        return true;
    }
    let off = Vector2::new(
        (f64::from(floor.x) - f64::from(to.x)) as f32,
        (f64::from(floor.z) - f64::from(to.z)) as f32,
    );
    let rise = (f64::from(floor.y) - f64::from(to.y)).abs();
    rise < SIDE_RISE && f64::from(off.length()) < SIDE_SLACK
}

/// The stock [`side_floor`] of `brain`, for a class that calls its parent's.
pub(crate) fn stock_floor(brain: &Obj, t: &Think) -> bool {
    NAMES.with(|k| {
        let (Some(stick), Some(aim)) = (
            held::<Object>(brain, &k.unstick),
            held::<Object>(brain, &k.aim),
        ) else {
            return true;
        };
        let yaw = num(&aim, &k.yaw).to_radians();
        side_floor(k, t, yaw, num(&stick, &k.strafe))
    })
}

pub(crate) fn fold(clock: &mut Obj, us: &mut PackedInt64Array, calls: &mut PackedInt64Array) {
    static CLOCK: Stock = Stock::new("gs_bot_clock.gd", &["fold"]);
    if CLOCK.own(clock) != 0 {
        clock.call("fold", vslice![&*us, &*calls]);
        return;
    }
    let elapsed = clock.get("us").to::<PackedInt64Array>();
    if elapsed.is_empty() {
        return;
    }
    let hits = clock.get("calls").to::<PackedInt64Array>();
    for j in 0..elapsed.len().min(us.len()).min(calls.len()).min(hits.len()) {
        us[j] += elapsed[j];
        calls[j] += hits[j];
    }
    let zeros = PackedInt64Array::from([0; 26]);
    clock.set("us", &zeros.to_variant());
    clock.set("calls", &zeros.to_variant());
}

pub(super) fn charge(clock: &mut Obj, phase: i64, elapsed: i64) {
    for (field, value) in [("us", elapsed), ("calls", 1)] {
        let mut times = clock.get(field).to::<PackedInt64Array>();
        if times.is_empty() {
            times.resize(26);
        }
        times[phase as usize] += value;
        clock.set(field, &times.to_variant());
    }
}
fn take_tricks(
    tricks: &mut Obj,
    mind: &mut Gd<GSSimBotMind>,
    t: &Think,
    rng: &mut Obj,
    out: &mut Obj,
    mut result: i64,
) {
    static TRICKS: Stock = Stock::new("gs_bot_tricks.gd", &["take", "_find_wall"]);
    if !TRICKS.extends(tricks) || TRICKS.own(tricks) & 1 != 0 {
        tricks.call("take", vslice![result, mind, t.me, t.world(), rng, out]);
        return;
    }
    if result & PROBE != 0 {
        let heading = mind.bind().tricks_heading();
        let wall = if TRICKS.own(tricks) & 2 != 0 {
            tricks
                .call("_find_wall", vslice![t.me, t.world(), heading])
                .to()
        } else {
            find_wall(t, heading)
        };
        result = mind.bind_mut().tricks_wall(wall);
    }
    if result & 16 != 0 {
        out.set("move", &mind.bind().tricks_move().to_variant());
    }
    for (name, bit) in [("jump", 1), ("crouch", 2), ("air_jump", 4)] {
        out.set(name, &(result & bit != 0).to_variant());
    }
    let draws = rng.get("_counter").to::<i64>() + (result >> 32);
    rng.set("_counter", &draws.to_variant());
    count_tricks(tricks, result);
}
fn find_wall(t: &Think, heading: Vector2) -> Vector3 {
    let Some(mut world) = t.world.clone() else {
        return Vector3::ZERO;
    };

    let from = t.me.get("position").to::<Vector3>() + Vector3::UP;
    let mut nearest = f64::INFINITY;
    let mut best = Vector3::ZERO;

    for sign in [-1., 1.] {
        let side = Vector3::new(-heading.y, 0., heading.x) * sign;
        let hit = super::world::wall(&mut world, from, side, 2.2);
        if hit.is_empty() {
            continue;
        }
        let n = hit.at("normal").to::<Vector3>();
        let horizontal = Vector2::new(n.x, n.z);
        if n.y.abs() > 0.3
            || horizontal.length_squared() > 0. && horizontal.normalized().dot(heading).abs() > 0.6
        {
            continue;
        }
        let distance = crate::game_frame::float(&hit.at("distance"));
        if distance < nearest {
            nearest = distance;
            best = n;
        }
    }
    best
}

fn apply_policy(policy: &mut Obj, t: &Think, p: &Variant, dt: f64, out: &mut Obj, custom: bool) {
    let Some(mut net) = crate::game_frame::obj(policy, "net") else {
        return;
    };
    let obs = policy.get("_obs");
    let ask = policy.get("observe_fn").to::<Callable>();
    ask.callv(&varray![t.me, t.world(), obs]);
    let input = policy.get("_obs").to::<PackedFloat32Array>();
    let sizes = net.get("sizes").to::<PackedInt32Array>();
    if sizes.is_empty() || input.len() != sizes.as_slice()[0] as usize {
        return;
    }
    static MLP: Stock = Stock::new("gs_bot_mlp.gd", &["forward", "output_size"]);
    #[cfg(feature = "bots")]
    let act = if MLP.extends(&net)
        && MLP.own(&net) & 1 == 0
        && let Ok(mut native) = net.get("_net").try_to::<Gd<crate::bot_mlp::GSSimBotMlp>>()
    {
        native.bind_mut().forward(input)
    } else {
        net.call("forward", vslice![input])
            .to::<PackedFloat32Array>()
    };
    #[cfg(not(feature = "bots"))]
    let act = net
        .call("forward", vslice![input])
        .to::<PackedFloat32Array>();
    if policy.get("_has_look").booleanize() {
        let yaw = crate::game_frame::num(t.me, "view_yaw");
        let pitch = crate::game_frame::num(t.me, "view_pitch");
        if yaw.is_finite() && pitch.is_finite() {
            out.set("yaw", &yaw.to_variant());
            out.set("pitch", &pitch.to_variant());
        }
    }
    let thinks = policy.get("thinks").to::<i64>() + 1;
    policy.set("thinks", &thinks.to_variant());
    if custom {
        policy.call("write", vslice![act, p, dt, out]);
        return;
    }
    let size = if MLP.own(&net) & 2 != 0 {
        net.call("output_size", &[]).to::<i64>() as usize
    } else {
        sizes.as_slice()[sizes.len() - 1] as usize
    };
    if act.len() != size {
        return;
    }
    let Some(profile) = p.try_to::<Obj>().ok() else {
        return;
    };
    for field in policy.get("_layout").to::<VarArray>().iter_shared() {
        let row = field.to::<VarArray>();
        let name = row.at(0).stringify().to_string();
        let offset = row.at(1).to::<i64>() as usize;
        let width = row.at(2).to::<i64>();
        let Some(value) = act.get(offset) else {
            continue;
        };
        if width == 2
            && let Some(y) = act.get(offset + 1)
        {
            let delta = Vector2::new(value, y);
            if name == "move" {
                out.set("move", &limited(delta).to_variant());
            } else if name == "look" {
                let max = (crate::game_frame::num(&profile, "turn_rate") * dt.max(0.)) as f32;
                let delta = if delta.length() > max {
                    delta.normalized() * max
                } else {
                    delta
                };
                let yaw = godot::global::wrapf(
                    crate::game_frame::num(out, "yaw") + f64::from(delta.x),
                    -180.,
                    180.,
                );
                let pitch =
                    (crate::game_frame::num(out, "pitch") + f64::from(delta.y)).clamp(-85., 85.);
                out.set("yaw", &yaw.to_variant());
                out.set("pitch", &pitch.to_variant());
            }
        } else if width == 1
            && row.at(3).booleanize()
            && matches!(
                name.as_str(),
                "fire" | "crouch" | "jump" | "walk" | "use" | "throw"
            )
        {
            let pressed = value > 0. && (name != "fire" || out.get("target_id").to::<i64>() >= 0);
            out.set(name.as_str(), &pressed.to_variant());
        }
    }
    out.set("state", &StringName::from("policy").to_variant());
}
