//! The rest of a think the call answered and left to script in part: what it sensed and decided into the
//! brain's fields, then the brain's own methods for what is left.

use super::ask::{self, Ask};
use super::finish::{self, T_SCRIPT, Think};
use super::sensed;
use crate::names::{held, names, read, write};
use godot::prelude::*;

/// `GSBotBrain.B_ROW`.
const B_ROW: usize = 28;

names!(Names {
    on,
    start,
    batched,
    contacts_version,
    last_sound,
    new,
    profile,
    settings,
    act = "_act",
    batch_blind = "_batch_blind",
    batch_dt = "_batch_dt",
    batch_looks = "_batch_looks",
    batch_ways = "_batch_ways",
    bodies = "_bodies",
    bodies_at = "_bodies_at",
    body_out = "_body_out",
    clock = "_clock",
    counter = "_counter",
    heard_seq = "_heard_seq",
    held_version = "_held_version",
    now = "_now",
    rng = "_rng",
    scan_turn = "_scan_turn",
    senses_native,
    think_ask = "_think_ask",
    think_sensed = "_think_sensed",
});

thread_local! {
    static NAMES: Names = Names::default();
}

type Obj = Gd<Object>;

/// Takes the answer `r` of this bot into `brain`; the think's intent, nil when the call did not run it (then
/// `GSBotBrain.think` must). `senses` is the packed scan it read, `intent` is `GSBotIntent`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn take(
    brain: &mut Obj,
    me: &Variant,
    world: &mut Obj,
    now: f64,
    senses: &Variant,
    r: &[f64],
    intent: &mut Obj,
) -> Variant {
    NAMES.with(|k| take_with(k, brain, me, world, now, senses, r, intent))
}

#[allow(clippy::too_many_arguments)]
fn take_with(
    k: &Names,
    brain: &mut Obj,
    me: &Variant,
    world: &mut Obj,
    now: f64,
    senses: &Variant,
    r: &[f64],
    intent: &mut Obj,
) -> Variant {
    let ran = r.first().map_or(0, |&v| v as i64);
    if ran == 0 || r.len() < 9 + B_ROW {
        return Variant::nil();
    }
    if let Some(mut clock) = held::<Object>(brain, &k.clock)
        && let Some(script) = clock.get_script()
        && read::<bool>(&script.upcast::<Object>(), &k.on)
    {
        clock.call(&k.start, &[]);
    }
    write(brain, &k.now, now);
    let p = held::<Object>(brain, &k.settings)
        .map(|s| s.get(&k.profile))
        .unwrap_or_default();
    let native = read::<i64>(brain, &k.senses_native);
    write(brain, &k.senses_native, native + 1);
    brain.set(&k.held_version, &world.get(&k.contacts_version));
    brain.set(&k.bodies, senses);
    write(brain, &k.bodies_at, now);
    if !read::<bool>(brain, &k.batch_blind) {
        let turn = read::<i64>(brain, &k.scan_turn);
        write(brain, &k.scan_turn, turn + 1);
    }
    if let Some(mut rng) = held::<Object>(brain, &k.rng) {
        write(&mut rng, &k.counter, r[3] as i64);
    }
    brain.set(&k.heard_seq, &world.call(&k.last_sound, &[]));
    let w = world.to_variant();
    let at_now = now.to_variant();
    let mut seen = Variant::nil();
    if r[2] != 0.0 {
        seen = sensed::told(brain, &r[1..9], world, now);
    }
    let intent = intent.call(&k.new, &[]);
    let dt = brain.get(&k.batch_dt);
    let (Some(body), Some(mut out)) = (object(me), object(&intent)) else {
        return Variant::nil();
    };
    let enemy = object(&seen);
    let t = Think {
        me: &body,
        seen: enemy.as_ref(),
        world: Some(world.clone()),
        now,
    };
    let row = &r[9..9 + B_ROW];
    if ran == 2 {
        counted(k, brain);
    }
    let done = if ran == 2 {
        finish::told(brain, &t, row, &mut out)
    } else {
        None
    };
    let did = match done {
        Some(did) => did,
        None => asked(k, brain, &t, &p, &dt, (ran == 2).then_some(row), &intent),
    };
    if did == T_SCRIPT {
        brain.call(&k.body_out, &[]);
        let args = [
            me.clone(),
            seen.clone(),
            w,
            p.clone(),
            at_now,
            dt.clone(),
            intent,
        ];
        brain.call(&k.act, &args);
    }
    let dt = dt.try_to_relaxed::<f64>().unwrap_or(0.0);
    finish::finish(brain, &t, &p, dt, did, &mut out)
}

fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}

/// `GSBotBrain.batched`, the suite's.
fn counted(k: &Names, brain: &Obj) {
    if let Some(script) = brain.get_script() {
        let mut script = script.upcast::<Object>();
        let count = read::<i64>(&script, &k.batched);
        write(&mut script, &k.batched, count + 1);
    }
}

/// What script does itself of a think: the walk the answer `row` stopped for, or all but its senses without one.
fn asked(
    k: &Names,
    brain: &mut Obj,
    t: &Think,
    p: &Variant,
    dt: &Variant,
    row: Option<&[f64]>,
    out: &Variant,
) -> i64 {
    let me = t.me.to_variant();
    let seen = t.seen.map_or_else(Variant::nil, ToGodot::to_variant);
    let world = t
        .world
        .as_ref()
        .map_or_else(Variant::nil, ToGodot::to_variant);
    let now = t.now.to_variant();
    let did = if let Some(row) = row {
        let looks = read::<bool>(brain, &k.batch_looks) && t.seen.is_none();
        if !finish::asks(brain)
            && let (Some(p), Some(mut out)) = (object(p), object(out))
        {
            let a = Ask {
                p: &p,
                dt: dt.try_to_relaxed::<f64>().unwrap_or(0.0),
                looks,
                ways: read(brain, &k.batch_ways),
            };
            return ask::ask(brain, t, &a, Some(row), &mut out);
        }
        let args = [
            me,
            seen,
            world,
            p.clone(),
            now,
            dt.clone(),
            out.clone(),
            looks.to_variant(),
            brain.get(&k.batch_ways),
            PackedFloat64Array::from(row).to_variant(),
        ];
        brain.call(&k.think_ask, &args)
    } else {
        let args = [me, seen, world, p.clone(), now, out.clone()];
        brain.call(&k.think_sensed, &args)
    };
    did.try_to::<i64>().unwrap_or(T_SCRIPT)
}
