//! The rest of a think the call answered and left to script in part: what it sensed and decided into the
//! brain's fields, then the brain's own methods for what is left.

use crate::names::{held, names, read, write};
use godot::prelude::*;

/// `GSBotBrain.T_SCRIPT`.
const T_SCRIPT: i64 = 0;
/// `GSBotBrain.B_ROW`.
const B_ROW: usize = 28;

names!(Names {
    apply = "_sense_apply",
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
    finish = "_finish",
    heard_seq = "_heard_seq",
    held_version = "_held_version",
    now = "_now",
    rng = "_rng",
    scan_turn = "_scan_turn",
    senses_native,
    sensed = "_sensed",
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
        let part = PackedFloat64Array::from(&r[1..9]);
        brain.call(&k.apply, &[part.to_variant(), w.clone(), at_now.clone()]);
        seen = brain.get(&k.sensed);
        brain.set(&k.sensed, &Variant::nil());
    }
    let out = intent.call(&k.new, &[]);
    let dt = brain.get(&k.batch_dt);
    let did = if ran == 2 {
        if let Some(script) = brain.get_script() {
            let mut script = script.upcast::<Object>();
            let count = read::<i64>(&script, &k.batched);
            write(&mut script, &k.batched, count + 1);
        }
        let looks = read::<bool>(brain, &k.batch_looks) && seen.is_nil();
        let row = PackedFloat64Array::from(&r[9..9 + B_ROW]);
        let args = [
            me.clone(),
            seen.clone(),
            w.clone(),
            p.clone(),
            at_now.clone(),
            dt.clone(),
            out.clone(),
            looks.to_variant(),
            brain.get(&k.batch_ways),
            row.to_variant(),
        ];
        brain.call(&k.think_ask, &args)
    } else {
        let args = [
            me.clone(),
            seen.clone(),
            w.clone(),
            p.clone(),
            at_now.clone(),
            out.clone(),
        ];
        brain.call(&k.think_sensed, &args)
    };
    if did.try_to::<i64>().unwrap_or(T_SCRIPT) == T_SCRIPT {
        brain.call(&k.body_out, &[]);
        let args = [
            me.clone(),
            seen,
            w.clone(),
            p.clone(),
            at_now.clone(),
            dt.clone(),
            out.clone(),
        ];
        brain.call(&k.act, &args);
    }
    brain.call(&k.finish, &[me.clone(), w, p, at_now, dt, did, out])
}
