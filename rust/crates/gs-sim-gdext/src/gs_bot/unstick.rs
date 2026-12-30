//! `GSBotUnstick`'s step and what it asks for, taken from `GSSimBotMind.unstick_step` into the walker's fields. Its own
//! `step`, `take` and `_nudge` are called by name when a class replaces them.

use crate::brain::GSSimBotMind;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::prelude::*;

static UNSTICK: Stock = Stock::new("gs_bot_unstick.gd", &["step", "take"]);
const OWN_STEP: u32 = 1;
const OWN_TAKE: u32 = 1 << 1;

/// `GSBotUnstick.APPLIED`: the side-step and the nudge are on the intent already.
const APPLIED: i64 = 1 << 40;

/// The bits of `GSSimBotMind.unstick_step`'s answer.
mod ask {
    pub const JUMP: i64 = 1;
    pub const CROUCH: i64 = 2;
    pub const REPLAN: i64 = 4;
    pub const STRANDED: i64 = 8;
    pub const STRAFE: i64 = 16;
    pub const LEFT: i64 = 32;
    pub const COUNTED: i64 = 64;
    pub const NUDGE: i64 = 128;
}

names!(Names {
    crouch,
    jump,
    level,
    nudge_to,
    replan,
    strafe,
    stranded,
    total,
    step,
    take,
    anchor = "_anchor",
    anchor_at = "_anchor_at",
    hand_to = "_hand_to",
    mind = "_held",
    nudge = "_nudge",
    pushed = "_pushed",
    seen = "_seen",
    stuck_since = "_stuck_since",
});

thread_local! {
    static NAMES: Names = Names::default();
}

type Obj = Gd<Object>;

fn object(of: Option<&Obj>) -> Variant {
    of.map_or_else(Variant::nil, ToGodot::to_variant)
}

/// `GSBotUnstick.take`, by name when the class has its own: the level.
pub(crate) fn take(stick: &mut Obj, r: i64, at: Vector3, world: Option<&Obj>) -> i64 {
    if UNSTICK.own(stick) & OWN_TAKE == 0 {
        return taken(stick, r, at, world);
    }
    let args = [r.to_variant(), at.to_variant(), object(world)];
    let level = NAMES.with(|k| stick.call(&k.take, &args));
    level.try_to::<i64>().unwrap_or(0)
}

/// The answer `r` into the walker's fields; the level.
pub(crate) fn taken(stick: &mut Obj, r: i64, at: Vector3, world: Option<&Obj>) -> i64 {
    NAMES.with(|k| {
        let applied = r & APPLIED != 0;
        let level = (r & !APPLIED) >> 8;
        write(stick, &k.level, level);
        if r & ask::COUNTED != 0 {
            let total = read::<i64>(stick, &k.total);
            write(stick, &k.total, total + 1);
        }
        write(stick, &k.jump, r & ask::JUMP != 0);
        write(stick, &k.crouch, r & ask::CROUCH != 0);
        write(stick, &k.replan, r & ask::REPLAN != 0);
        write(stick, &k.stranded, r & ask::STRANDED != 0);
        let strafe = if r & ask::STRAFE == 0 || applied {
            0.0
        } else if r & ask::LEFT != 0 {
            -1.0
        } else {
            1.0
        };
        write(stick, &k.strafe, strafe);
        write(stick, &k.nudge_to, Vector3::INF);
        if r & ask::NUDGE != 0 && !applied {
            stick.call(&k.nudge, &[at.to_variant(), object(world)]);
        }
        level
    })
}

/// `GSBotUnstick.step` on `mind`, by name when the class has its own: the level.
pub(crate) fn step(
    stick: &mut Obj,
    mut mind: Gd<GSSimBotMind>,
    at: Vector3,
    pushing: bool,
    now: f64,
    world: Option<&Obj>,
    after: f64,
) -> i64 {
    if UNSTICK.own(stick) & OWN_STEP != 0 {
        let args = [
            at.to_variant(),
            pushing.to_variant(),
            now.to_variant(),
            object(world),
            after.to_variant(),
            mind.to_variant(),
        ];
        let level = NAMES.with(|k| stick.call(&k.step, &args));
        return level.try_to::<i64>().unwrap_or(0);
    }
    NAMES.with(|k| {
        if stick.get(&k.mind) != mind.to_variant() {
            stick.call(&k.hand_to, &[mind.to_variant()]);
        }
    });
    let r = mind
        .bind_mut()
        .unstick_step(at, pushing, now, world.is_some(), after);
    take(stick, r, at, world)
}

/// `GSBotUnstick.reset`: nothing stuck, counted from `at` and `now`.
pub(crate) fn reset(stick: &mut Obj, at: Vector3, now: f64) {
    NAMES.with(|k| {
        write(stick, &k.level, 0i64);
        write(stick, &k.stuck_since, f64::INFINITY);
        write(stick, &k.anchor, at);
        write(stick, &k.anchor_at, now);
        write(stick, &k.pushed, 0.0);
        write(stick, &k.seen, 0.0);
        if let Some(mut mind) = held::<GSSimBotMind>(stick, &k.mind) {
            mind.bind_mut().unstick_reset(at, now);
        }
    });
}
