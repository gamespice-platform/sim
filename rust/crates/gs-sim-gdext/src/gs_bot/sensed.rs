//! What a think's senses said, into `GSBotBrain`'s fields in the order its script wrote them, and those fields back into
//! the mind's memory after a script wrote them.

use super::sync;
use crate::brain::GSSimBotMind;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_brain::memory::{Memory, event};

/// The fields [`apply`] reads: row, event bits, counter, react_at, hesitate_until, heard x, y, z.
const PART: usize = 8;

static BRAIN: Stock = Stock::new(
    "gs_bot_brain.gd",
    &["_sense_apply", "_sense_seen", "_take_hurt", "_memory_push"],
);
const OWN_APPLY: u32 = 1;
const OWN_SEEN: u32 = 1 << 1;
const OWN_HURT: u32 = 1 << 2;
const OWN_PUSH: u32 = 1 << 3;

names!(Names {
    aim,
    engage,
    engaged_at,
    first_shot_at,
    first_shot_error,
    id,
    last_seen_at,
    on_kill,
    position,
    react_at,
    seen_at,
    sensed_at,
    style,
    target_id,
    trace,
    velocity,
    apply = "_sense_apply",
    blind_until = "_blind_until",
    chase_lost = "_chase_lost",
    chase_sound = "_chase_sound",
    grenade_ready = "_grenade_ready",
    heard_at = "_heard_at",
    heard_pos = "_heard_pos",
    heard_seq = "_heard_seq",
    hesitate_until = "_hesitate_until",
    hurt = "_take_hurt",
    hurt_at = "_hurt_at",
    hurt_from = "_hurt_from",
    hurt_pending_at = "_hurt_pending_at",
    hurt_pending_from = "_hurt_pending_from",
    known_enemy = "_known_enemy",
    last_seen_pos = "_last_seen_pos",
    last_seen_vel = "_last_seen_vel",
    last_seen_was = "_last_seen_at",
    lost_at = "_lost_at",
    marks_told = "_marks_told",
    mem_dirty = "_mem_dirty",
    mind = "_mind",
    peeking = "_peeking",
    push = "_memory_push",
    roll_cover = "_roll_cover",
    roll_crouch = "_roll_crouch",
    roll_stop = "_roll_stop",
    seen = "_sense_seen",
    sensed = "_sensed",
    visible = "_visible",
});

thread_local! {
    static NAMES: Names = Names::default();
}

type Obj = Gd<Object>;

/// `GSBotBrain._sense_apply` on `r` ([`PART`] fields), by name when the class has its own. The contact seen, else nil.
pub(crate) fn told(brain: &mut Obj, r: &[f64], world: &mut Obj, now: f64) -> Variant {
    NAMES.with(|k| {
        if BRAIN.own(brain) & OWN_APPLY == 0 {
            return apply(k, brain, r, world, now);
        }
        let part = PackedFloat64Array::from(r).to_variant();
        brain.call(&k.apply, &[part, world.to_variant(), now.to_variant()]);
        let seen = brain.get(&k.sensed);
        brain.set(&k.sensed, &Variant::nil());
        seen
    })
}

/// The stock `_sense_apply`: the contact seen, else nil.
pub(crate) fn stock(brain: &mut Obj, r: &[f64], world: &mut Obj, now: f64) -> Variant {
    NAMES.with(|k| apply(k, brain, r, world, now))
}

fn apply(k: &Names, brain: &mut Obj, r: &[f64], world: &mut Obj, now: f64) -> Variant {
    let mut seen = Variant::nil();
    if r.len() < PART {
        return seen;
    }
    let e = r[1] as i64;
    let has = |bit: u32| e & i64::from(bit) != 0;
    if has(event::HURT) {
        if BRAIN.own(brain) & OWN_HURT != 0 {
            brain.call(&k.hurt, &[now.to_variant()]);
        } else {
            take_hurt(k, brain, now);
        }
    }
    if has(event::DOWN) {
        target_down(k, brain);
    }
    if has(event::LOST) {
        write(brain, &k.visible, false);
        write(brain, &k.lost_at, now);
        write(brain, &k.peeking, has(event::PEEK));
        write(brain, &k.chase_lost, has(event::CHASE));
        write(brain, &k.grenade_ready, has(event::GRENADE));
    }
    if has(event::SEEN) {
        seen = world.call(&k.sensed_at, &[(r[0] as i64).to_variant()]);
        meet(k, brain, &seen, e, r[3], r[4], now);
    }
    if has(event::HEARD) {
        let at = Vector3::new(r[5] as f32, r[6] as f32, r[7] as f32);
        write(brain, &k.heard_pos, at);
        write(brain, &k.heard_at, now);
        write(brain, &k.chase_sound, has(event::CHASE_SOUND));
        write(brain, &k.known_enemy, at);
    }
    seen
}

/// The stock `_take_hurt`: the shooter is noticed.
pub(crate) fn hurt(brain: &mut Obj, now: f64) {
    NAMES.with(|k| take_hurt(k, brain, now));
}

fn take_hurt(k: &Names, brain: &mut Obj, now: f64) {
    let from = brain.get(&k.hurt_pending_from);
    brain.set(&k.hurt_from, &from);
    write(brain, &k.hurt_at, now);
    brain.set(&k.known_enemy, &from);
    write(brain, &k.hurt_pending_at, f64::INFINITY);
}

/// The target died in view. The mind's aim has forgotten it already.
fn target_down(k: &Names, brain: &mut Obj) {
    write(brain, &k.target_id, -1_i64);
    write(brain, &k.visible, false);
    write(brain, &k.last_seen_pos, Vector3::INF);
    write(brain, &k.last_seen_was, f64::NEG_INFINITY);
    if let Some(mut aim) = held::<Object>(brain, &k.aim) {
        write(&mut aim, &k.target_id, -1_i64);
        write(&mut aim, &k.last_seen_at, f64::NEG_INFINITY);
    }
    tell_style(k, brain, &k.on_kill);
}

/// The style hears of a target killed or met, unless the mind told it already.
fn tell_style(k: &Names, brain: &Obj, of: &StringName) {
    if read::<bool>(brain, &k.marks_told) {
        return;
    }
    if let Some(mut style) = held::<Object>(brain, &k.style) {
        style.call(of, &[]);
    }
}

fn meet(k: &Names, brain: &mut Obj, c: &Variant, e: i64, react: f64, hesitate: f64, now: f64) {
    if BRAIN.own(brain) & OWN_SEEN != 0 {
        let args = [
            c.clone(),
            e.to_variant(),
            react.to_variant(),
            hesitate.to_variant(),
            now.to_variant(),
        ];
        brain.call(&k.seen, &args);
        return;
    }
    if let Ok(c) = c.try_to::<Obj>() {
        see(k, brain, &c, e, react, hesitate, now);
    }
}

/// The stock `_sense_seen`: a new engagement's rolls, then where the target `c` is.
pub(crate) fn seen(brain: &mut Obj, c: &Obj, e: i64, react: f64, hesitate: f64, now: f64) {
    NAMES.with(|k| see(k, brain, c, e, react, hesitate, now));
}

fn see(k: &Names, brain: &mut Obj, c: &Obj, e: i64, react: f64, hesitate: f64, now: f64) {
    let has = |bit: u32| e & i64::from(bit) != 0;
    let id = c.get(&k.id);
    let mut aim = held::<Object>(brain, &k.aim);
    if let Some(aim) = &mut aim {
        aim.set(&k.target_id, &id);
        write(aim, &k.last_seen_at, now);
        if has(event::REACT) {
            write(aim, &k.react_at, react);
        }
    }
    if has(event::ENGAGED) {
        if let Some(aim) = &mut aim {
            write(aim, &k.engaged_at, now);
            write(aim, &k.seen_at, now);
            write(aim, &k.first_shot_at, f64::NAN);
            write(aim, &k.first_shot_error, f64::NAN);
        }
        write(brain, &k.roll_stop, has(event::STOP));
        write(brain, &k.roll_crouch, has(event::CROUCH));
        write(brain, &k.roll_cover, has(event::COVER));
        if has(event::HESITATE) {
            write(brain, &k.hesitate_until, hesitate);
        }
        tell_style(k, brain, &k.engage);
        say_acquired(k, brain, &id);
    }
    let at = c.get(&k.position);
    write(brain, &k.visible, true);
    brain.set(&k.target_id, &id);
    brain.set(&k.last_seen_pos, &at);
    brain.set(&k.last_seen_vel, &c.get(&k.velocity));
    write(brain, &k.last_seen_was, now);
    brain.set(&k.known_enemy, &at);
}

fn say_acquired(k: &Names, brain: &Obj, target: &Variant) {
    let Some(mut log) = sync::trace_log() else {
        return;
    };
    let mut fields = VarDictionary::new();
    fields.set("bot", &brain.get(&k.id));
    fields.set("target", target);
    let args = [
        sync::CHANNEL.to_variant(),
        "bot acquires a target".to_variant(),
        fields.to_variant(),
    ];
    log.call(&k.trace, &args);
}

/// `GSBotBrain._memory_push`, by name when the class has its own.
pub(crate) fn push(brain: &mut Obj) {
    NAMES.with(|k| {
        if BRAIN.own(brain) & OWN_PUSH != 0 {
            brain.call(&k.push, &[]);
        } else {
            load(k, brain);
        }
    });
}

/// The stock `_memory_push`: the script's fields into the mind's memory.
pub(crate) fn push_stock(brain: &mut Obj) {
    NAMES.with(|k| load(k, brain));
}

fn load(k: &Names, brain: &mut Obj) {
    let Some(mut mind) = held::<GSSimBotMind>(brain, &k.mind) else {
        return;
    };
    let mut row = Vec::with_capacity(Memory::LEN);
    memory_row(k, brain, &mut row);
    let Some(memory) = Memory::from_row(&row) else {
        return;
    };
    mind.bind_mut().memory = memory;
    write(brain, &k.mem_dirty, false);
}

/// The brain's fields in `Memory::from_row`'s order.
fn memory_row(k: &Names, brain: &Obj, row: &mut Vec<f64>) {
    let num = |name: &StringName| read::<f64>(brain, name);
    let whole = |name: &StringName| read::<i64>(brain, name) as f64;
    let flag = |name: &StringName| f64::from(u8::from(read::<bool>(brain, name)));
    let place = |name: &StringName| {
        let v = read::<Vector3>(brain, name);
        [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
    };
    row.push(whole(&k.target_id));
    row.push(flag(&k.visible));
    row.push(num(&k.blind_until));
    row.push(num(&k.hurt_pending_at));
    row.extend(place(&k.hurt_pending_from));
    row.push(num(&k.hurt_at));
    row.extend(place(&k.hurt_from));
    row.push(whole(&k.heard_seq));
    row.push(num(&k.heard_at));
    row.extend(place(&k.heard_pos));
    row.push(flag(&k.chase_sound));
    row.push(num(&k.last_seen_was));
    row.extend(place(&k.last_seen_pos));
    row.push(num(&k.lost_at));
    row.push(flag(&k.peeking));
    row.push(flag(&k.chase_lost));
    row.push(flag(&k.grenade_ready));
    row.extend(place(&k.known_enemy));
    let Some(aim) = held::<Object>(brain, &k.aim) else {
        return; // a short row is refused
    };
    row.push(read::<i64>(&aim, &k.target_id) as f64);
    row.push(read::<f64>(&aim, &k.last_seen_at));
}
