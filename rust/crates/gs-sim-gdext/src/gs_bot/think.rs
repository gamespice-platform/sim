//! `GSBotBrain.think`: one bot's whole think, from its body and its world to its intent.
//!
//! The settings, the world and the goal are read from their fields. Script is called where a
//! class overrides one of the hooks, and where something the mind keeps a copy of has changed.

use super::ask::{self, Ask};
use super::finish::{self, T_ACTED, T_SCRIPT, Think};
use super::{life, sensed, sync};
use crate::bots::Packed;
use crate::brain::GSSimBotMind;
use crate::names::{held, names, read, write};
use godot::prelude::*;
use std::sync::Arc;

type Obj = Gd<Object>;

names!(Names {
    active,
    aim,
    alive,
    anchor,
    blind_until = "_blind_until",
    bodies = "_bodies",
    bodies_at = "_bodies_at",
    capture = "_capture",
    carrier = "_carrier",
    clock = "_clock",
    clock_on = "on",
    contacts_version,
    counter = "_counter",
    dead = "_dead",
    defend_radius,
    dest,
    face,
    flag = "_flag",
    fov,
    free_until = "_free_until",
    goal,
    goals_native,
    heard_seq = "_heard_seq",
    held_version = "_held_version",
    hold_until = "_hold_until",
    home = "_home",
    hurt_at = "_hurt_at",
    hurt_pending_at = "_hurt_pending_at",
    id,
    kind,
    known = "_known",
    lap,
    last_seen_at = "_last_seen_at",
    leash,
    me_id = "_me_id",
    mem_dirty = "_mem_dirty",
    mind = "_mind",
    mt_hits,
    mt_key = "_mt_key",
    mt_misses,
    mt_r = "_mt_r",
    muster,
    next = "_next",
    now = "_now",
    objective,
    objective_focus,
    offset = "_offset",
    pitch,
    plan,
    point,
    point_owner,
    point_radius,
    position,
    profile,
    respawned = "_respawned",
    rng = "_rng",
    role,
    scan_every,
    scan_turn = "_scan_turn",
    senses_native,
    settings,
    sight,
    start,
    state = "_state",
    target_id,
    team,
    think_ask = "_think_ask",
    threat_at,
    through_walls,
    urgent,
    view_pitch,
    view_yaw,
    visible = "_visible",
    walkable_near,
    was_alive = "_was_alive",
    waypoints,
    yaw,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// The longest step one think stands for, in seconds.
const MAX_STEP: f64 = 0.25;
/// `GSBotGoal.REPLAN`: seconds between two plans.
const REPLAN: f64 = 0.75;

const LOOK_THROUGH: i64 = 2;
const LOOK_PAIRS: i64 = 4;
const LOOK_SKIP: i64 = 8;

const KINDS: [&str; 8] = [
    "",
    "return",
    "capture",
    "grab",
    "intercept",
    "escort",
    "hold",
    "defend",
];

/// Thinks `brain` once at `now` and answers the intent: `out`, or what its own `_finish` gave.
pub(crate) fn think(
    brain: &mut Obj,
    me: Option<Obj>,
    world: Option<Obj>,
    now: f64,
    out: &mut Obj,
) -> Variant {
    NAMES.with(|k| run(k, brain, me, world, now, out).unwrap_or_else(|| out.to_variant()))
}

fn run(
    k: &Names,
    brain: &mut Obj,
    me: Option<Obj>,
    world: Option<Obj>,
    now: f64,
    out: &mut Obj,
) -> Option<Variant> {
    life::row_end(brain);
    let mut clock = started(k, brain);
    let settings: Obj = held(brain, &k.settings)?;
    let p: Obj = held(&settings, &k.profile)?;
    let was = num(brain, &k.now);
    let dt = if was.is_nan() {
        0.0
    } else {
        (now - was).clamp(0.0, MAX_STEP)
    };
    write(brain, &k.now, now);
    let Some(mut me) = me.filter(|me| read::<bool>(me, &k.alive)) else {
        if life::stock(brain) {
            life::dead(brain, out);
            return Some(out.to_variant());
        }
        return Some(brain.call(&k.dead, &[out.to_variant()]));
    };
    if !read::<bool>(brain, &k.was_alive) {
        if life::stock(brain) {
            life::respawned(brain);
        } else {
            brain.call(&k.respawned, &[]);
        }
    }
    let mut aim: Obj = held(brain, &k.aim)?;
    sync::view_from(&mut aim, me.get(&k.view_yaw), me.get(&k.view_pitch));
    let mut seen = Variant::nil();
    let (mut looks, mut ways) = (false, false);
    if let Some(mut world) = world.clone() {
        sync::rules(brain, &me, &world, &p, &settings)?;
        super::world::prune(&mut world, now);
        lap(k, &mut clock, 0);
        seen = sense(k, brain, &mut me, &mut world, &p, now);
        lap(k, &mut clock, 1);
        plan(k, brain, &me, &mut world, &p, now);
        lap(k, &mut clock, 3);
        sync::body_ready(brain, &me, &world, &p);
        looks = seen.is_nil() && sync::fetch_ready(brain, &me, &mut world, &p);
        ways = sync::walk_ready(brain, &world, me.get(&k.team));
    }
    let enemy = object(&seen);
    let t = Think {
        me: &me,
        seen: enemy.as_ref(),
        world,
        now,
    };
    let asked = Ask {
        p: &p,
        dt,
        looks,
        ways,
    };
    let did = if finish::asks(brain) {
        let args = [
            t.me.to_variant(),
            seen.clone(),
            t.world(),
            p.to_variant(),
            now.to_variant(),
            dt.to_variant(),
            out.to_variant(),
            looks.to_variant(),
            ways.to_variant(),
            PackedFloat64Array::new().to_variant(),
        ];
        let did = brain.call(&k.think_ask, &args);
        did.try_to().unwrap_or(T_SCRIPT)
    } else {
        ask::ask(brain, &t, &asked, None, out)
    };
    let did = acted(did);
    Some(finish::finish(brain, &t, &p.to_variant(), dt, did, out))
}

/// A think with a part of the bot missing has nothing left to do but end.
pub(crate) fn acted(did: i64) -> i64 {
    if did == T_SCRIPT { T_ACTED } else { did }
}

/// The brain's clock, started, while `GSBotClock` is on.
fn started(k: &Names, brain: &Obj) -> Option<Obj> {
    let mut clock = held::<Object>(brain, &k.clock)?;
    let script = clock.get_script()?.upcast::<Object>();
    if !read::<bool>(&script, &k.clock_on) {
        return None;
    }
    static CLOCK: crate::stock::Stock = crate::stock::Stock::new("gs_bot_clock.gd", &["start"]);
    if CLOCK.own(&clock) != 0 {
        clock.call(&k.start, &[]);
    } else {
        if clock.get("us").to::<PackedInt64Array>().is_empty() {
            let empty = PackedInt64Array::from([0; 26]);
            clock.set("us", &empty.to_variant());
            clock.set("calls", &empty.to_variant());
        }
        let now = godot::classes::Time::singleton().get_ticks_usec() as i64;
        clock.set("at", &now.to_variant());
    }
    Some(clock)
}

/// Ends the think's phase `part` on the clock.
fn lap(k: &Names, clock: &mut Option<Obj>, part: i64) {
    if let Some(clock) = clock {
        static CLOCK: crate::stock::Stock = crate::stock::Stock::new("gs_bot_clock.gd", &["lap"]);
        if CLOCK.own(clock) != 0 {
            clock.call(&k.lap, vslice![part]);
            return;
        }
        let now = godot::classes::Time::singleton().get_ticks_usec() as i64;
        let elapsed = now - clock.get("at").to::<i64>();
        for (name, amount) in [("us", elapsed), ("calls", 1)] {
            let mut values = clock.get(name).to::<PackedInt64Array>();
            values[part as usize] += amount;
            clock.set(name, &values.to_variant());
        }
        clock.set("at", &now.to_variant());
    }
}

/// Looks and listens, keeps what came of it and answers the enemy seen, or null.
fn sense(k: &Names, brain: &mut Obj, me: &mut Obj, world: &mut Obj, p: &Obj, now: f64) -> Variant {
    if read::<bool>(brain, &k.mem_dirty) {
        sensed::push(brain);
    }
    let Some(mut mind) = held::<GSSimBotMind>(brain, &k.mind) else {
        return Variant::nil();
    };
    let senses = super::world::senses(world);
    let kept = read::<i64>(brain, &k.held_version);
    let holds = senses.is_none() && kept >= 0 && kept == read::<i64>(world, &k.contacts_version);
    let packed: Option<Arc<Packed>> = match &senses {
        Some(senses) => Some(senses.bind().share()),
        None if holds => mind.bind().held.clone(),
        None => None,
    };
    let (Some(packed), Some(mut rng)) = (packed, held::<Object>(brain, &k.rng)) else {
        if now >= num(brain, &k.hurt_pending_at) {
            sensed::hurt(brain, now);
        }
        return Variant::nil();
    };
    let mut flags = 0;
    if num(p, &k.through_walls) >= 0.5 {
        flags |= LOOK_THROUGH;
    }
    if super::world::pairs(world) {
        flags |= LOOK_PAIRS;
    }
    let stamp = super::world::stamp(world);
    let los = super::world::sight(world);
    let blind = now < num(brain, &k.blind_until);
    let skip = !blind && waits(k, brain, world);
    let eye = sync::eye(me);
    let given = if holds && !blind && !skip {
        answered(k, brain, me, p, eye, flags, now, stamp)
    } else {
        PackedInt32Array::new()
    };
    let heard = read::<i64>(brain, &k.heard_seq);
    let mut newest = sync::last_sound(world);
    let mut sounds = PackedFloat64Array::new();
    if newest != heard {
        sounds = super::world::sound_rows(world);
        if sounds.is_empty() {
            newest = heard;
        }
    }
    if !blind && !skip {
        let id = me.get(&k.id);
        brain.set(&k.me_id, &id);
    }
    if skip {
        flags |= LOOK_SKIP;
    }
    let aim = held::<Object>(brain, &k.aim);
    let (yaw, pitch) = aim.map_or((0.0, 0.0), |aim| (num(&aim, &k.yaw), num(&aim, &k.pitch)));
    let answer = mind.bind_mut().sense_core(
        &packed,
        eye,
        read(me, &k.position),
        yaw,
        pitch,
        flags,
        now,
        stamp,
        &los,
        given.as_slice(),
        sounds.as_slice(),
        newest,
        read(&rng, &k.counter),
    );
    let Some(r) = answer else {
        return Variant::nil();
    };
    add(brain, &k.senses_native);
    if let Some(senses) = &senses {
        write(brain, &k.bodies, senses.clone());
    }
    write(brain, &k.bodies_at, now);
    if !blind {
        add(brain, &k.scan_turn);
    }
    write(&mut rng, &k.counter, r[2] as i64);
    write(brain, &k.heard_seq, newest);
    sensed::told(brain, &r, world, now)
}

/// Whether this think leaves the look to a later one: a bot with nobody in sight takes turns.
fn waits(k: &Names, brain: &Obj, world: &Obj) -> bool {
    let every = read::<i64>(world, &k.scan_every);
    let turn = read::<i64>(brain, &k.scan_turn) + read::<i64>(brain, &k.id);
    !read::<bool>(brain, &k.visible) && every > 1 && turn % every != 0
}

/// The look a worker thread already took for exactly this question, or nothing.
#[allow(clippy::too_many_arguments)]
fn answered(
    k: &Names,
    brain: &mut Obj,
    me: &Obj,
    p: &Obj,
    eye: Vector3,
    flags: i64,
    now: f64,
    stamp: i64,
) -> PackedInt32Array {
    let key = read::<PackedFloat64Array>(brain, &k.mt_key);
    if key.is_empty() {
        return PackedInt32Array::new();
    }
    write(brain, &k.mt_key, PackedFloat64Array::new());
    let aim = held::<Object>(brain, &k.aim);
    let (yaw, pitch) = aim.map_or((0.0, 0.0), |aim| (num(&aim, &k.yaw), num(&aim, &k.pitch)));
    let seen = i64::from(read::<bool>(brain, &k.visible));
    let want = [
        num(me, &k.id),
        num(me, &k.team),
        f64::from(eye.x),
        f64::from(eye.y),
        f64::from(eye.z),
        yaw,
        pitch,
        num(p, &k.fov) * 0.5,
        num(p, &k.sight),
        num(brain, &k.target_id),
        (flags | seen) as f64,
        now,
        stamp as f64,
    ];
    if key.as_slice() == want {
        add(brain, &k.mt_hits);
        return read(brain, &k.mt_r);
    }
    add(brain, &k.mt_misses);
    PackedInt32Array::new()
}

/// The sounds as rows of numbers; one that does not pack leaves nothing new to hear.
fn clear_goal(goal: &mut Obj, now: f64) {
    let delay = if goal.get("_next").to::<f64>() == f64::NEG_INFINITY {
        goal.get("_offset").to()
    } else {
        REPLAN
    };
    goal.set("_next", &(now + delay).to_variant());
    goal.set("kind", &StringName::default().to_variant());
    goal.set("urgent", &false.to_variant());
    goal.set("leash", &f64::INFINITY.to_variant());
    for field in ["anchor", "face", "dest"] {
        goal.set(field, &Vector3::INF.to_variant());
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBotGoal {}

#[godot_api]
impl GSSimBotGoal {
    #[func]
    fn plan(
        &self,
        mut goal: Obj,
        me: Obj,
        objective: Option<Obj>,
        world: Option<Obj>,
        profile: Obj,
        mut rng: Obj,
        now: f64,
    ) {
        let Some(objective) = objective.filter(|o| o.get("active").booleanize()) else {
            clear_goal(&mut goal, now);
            return;
        };
        let mut mind = GSSimBotMind::new_gd();
        mind.bind_mut().brain_key = rng.get("_key").to();
        let mut world = world.unwrap_or_else(|| RefCounted::new_gd().upcast());
        let keys = Names::default();
        plan_native(
            &keys, &mut mind, &mut rng, &me, &mut world, &profile, &objective, &mut goal, now,
        );
    }
}

/// Plans the goal when its time has come and the world has an objective.
fn plan(k: &Names, brain: &mut Obj, me: &Obj, world: &mut Obj, p: &Obj, now: f64) {
    let Some(objective) = held::<Object>(world, &k.objective) else {
        return;
    };
    let Some(mut goal) = held::<Object>(brain, &k.goal) else {
        return;
    };
    if !sync::due(&mut goal, now) {
        return;
    }
    let threat = if read::<bool>(brain, &k.visible) {
        now
    } else {
        num(brain, &k.hurt_at).max(num(brain, &k.last_seen_at))
    };
    write(&mut goal, &k.threat_at, threat);
    if super::sync::stock_goal(brain, &goal) {
        if !read::<bool>(&objective, &k.active) {
            clear_goal(&mut goal, now);
            return;
        }
        if let (Some(mut rng), Some(mut mind)) = (
            held::<Object>(brain, &k.rng),
            held::<GSSimBotMind>(brain, &k.mind),
        ) && plan_native(
            k, &mut mind, &mut rng, me, world, p, &objective, &mut goal, now,
        )
        .is_some()
        {
            add(brain, &k.goals_native);
            return;
        }
    }
    goal.call(
        &k.plan,
        &[
            me.to_variant(),
            objective.to_variant(),
            world.to_variant(),
            p.to_variant(),
            brain.get(&k.rng),
            now.to_variant(),
        ],
    );
}

#[allow(clippy::too_many_arguments)]
fn plan_native(
    k: &Names,
    mind: &mut Gd<GSSimBotMind>,
    rng: &mut Obj,
    me: &Obj,
    world: &Obj,
    p: &Obj,
    o: &Obj,
    goal: &mut Obj,
    now: f64,
) -> Option<()> {
    let role = sync::role_of(&mut o.clone(), &me.get(&k.id));
    let kind = goal.get(&k.kind).stringify().to_string();
    let kind = KINDS
        .iter()
        .position(|x| *x == kind)
        .map_or(-1.0, |x| x as f64);
    let muster: Obj = held(o, &k.muster)?;
    let ready = super::muster::ready(&muster, read(me, &k.team));
    let mut io = vec![
        now,
        num(goal, &k.free_until),
        num(goal, &k.hold_until),
        num(goal, &k.threat_at),
        kind,
    ];
    push(&mut io, read(goal, &k.dest));
    push(&mut io, read(goal, &k.anchor));
    io.push(num(goal, &k.leash));
    push(&mut io, read(goal, &k.face));
    io.push(num(&rng, &k.counter));
    io.push(num(p, &k.defend_radius));
    io.push(num(p, &k.objective_focus));
    push(&mut io, read(o, &k.point));
    io.push(num(o, &k.point_radius));
    io.push(num(o, &k.point_owner));
    io.push(f64::from(u8::from(!ready)));
    io.push(f64::from(u8::from(read::<bool>(goal, &k.urgent))));
    let r = mind.bind_mut().goal_plan(
        read(me, &k.id),
        read(me, &k.team),
        role_index(&role),
        read(me, &k.position),
        read(o, &k.known),
        read(o, &k.home),
        read(o, &k.flag),
        read(o, &k.capture),
        read(o, &k.state),
        read(o, &k.carrier),
        PackedFloat64Array::from(io),
        if world.has_method(&k.waypoints) {
            Callable::from_object_method(world, &k.waypoints)
        } else {
            Callable::invalid()
        },
        if world.has_method(&k.walkable_near) {
            Callable::from_object_method(world, &k.walkable_near)
        } else {
            Callable::invalid()
        },
    );
    let r = r.as_slice();
    if r.len() < 15 {
        return None;
    }
    let first = num(goal, &k.next) == f64::NEG_INFINITY;
    let next = now + if first { num(goal, &k.offset) } else { REPLAN };
    write(goal, &k.next, next);
    goal.set(&k.role, &role.to_variant());
    let kind = KINDS.get(r[0] as usize).copied().unwrap_or("");
    goal.set(&k.kind, &StringName::from(kind).to_variant());
    write(goal, &k.urgent, r[1] != 0.0);
    write(goal, &k.dest, at(r, 2));
    write(goal, &k.anchor, at(r, 5));
    write(goal, &k.leash, r[8]);
    write(goal, &k.face, at(r, 9));
    write(goal, &k.free_until, r[12]);
    write(goal, &k.hold_until, r[13]);
    write(rng, &k.counter, r[14] as i64);
    Some(())
}

/// `GOAL_ROLES`: the role as the mind counts them; one it does not know roams.
fn role_index(role: &StringName) -> i64 {
    match role.to_string().as_str() {
        "defend" => 1,
        "attack" => 2,
        "support" => 3,
        _ => 0,
    }
}

fn push(io: &mut Vec<f64>, v: Vector3) {
    io.extend([f64::from(v.x), f64::from(v.y), f64::from(v.z)]);
}

fn at(r: &[f64], i: usize) -> Vector3 {
    Vector3::new(r[i] as f32, r[i + 1] as f32, r[i + 2] as f32)
}

fn add(of: &mut Obj, name: &StringName) {
    let next = read::<i64>(of, name) + 1;
    write(of, name, next);
}

fn num(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed().unwrap_or(0.0)
}

fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}
