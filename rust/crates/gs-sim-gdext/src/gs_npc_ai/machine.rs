//! `GSNpcAiMachine`'s tick: the transitions that apply, then the state that is current. The machine and its states stay
//! script objects; script runs for a state's own Callables, for a transition taken and for a state that overrides
//! `next_state`.

use godot::prelude::*;

use crate::names::{names, read, write};
use crate::stock::Stock;

names!(Keys {
    now,
    current = "_current",
    states = "_states",
    entered_at = "_entered_at",
    max_transitions_per_tick,
    thrash_count,
    go_to,
    warn_unknown = "_warn_unknown",
    warn_cap = "_warn_cap",
    next_state,
    timeout,
    timeout_to,
    transitions,
    on_tick,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static STATE: Stock = Stock::new("gs_npc_ai_state.gd", &["next_state"]);

/// Runs state machines. It keeps nothing, so every machine shares one.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiMachine {}

#[godot_api]
impl GSSimNpcAiMachine {
    /// One tick of `machine`: at most `max_transitions_per_tick` transitions, then the current state's `on_tick`.
    #[func]
    fn tick(&self, machine: Gd<RefCounted>, ctx: Gd<RefCounted>) {
        crate::calls::hit("GSSimNpcAiMachine.tick");
        KEYS.with(|k| tick(machine, &ctx, k));
    }

    /// The state `state` goes to after `elapsed` seconds in it; empty to stay.
    #[func]
    fn next_state(&self, state: Gd<RefCounted>, ctx: Gd<RefCounted>, elapsed: f64) -> StringName {
        crate::calls::hit("GSSimNpcAiMachine.next_state");
        KEYS.with(|k| next(&state, &ctx, elapsed, k))
    }
}

/// `GSNpcAiMachine.tick`, for a brain that thinks here.
pub(crate) fn step(machine: Gd<RefCounted>, ctx: &Gd<RefCounted>) {
    KEYS.with(|k| tick(machine, ctx, k));
}

fn tick(mut machine: Gd<RefCounted>, ctx: &Gd<RefCounted>, k: &Keys) {
    if read::<StringName>(&machine, &k.current).is_empty() {
        return;
    }
    // Read afresh on every step: a test or a hook may send the machine somewhere itself.
    let mut taken = 0;
    while taken < read::<i64>(&machine, &k.max_transitions_per_tick) {
        let Some(state) = current(&machine, k) else {
            return;
        };
        let elapsed = read::<f64>(ctx, &k.now) - read::<f64>(&machine, &k.entered_at);
        let to = if STATE.own(&state) == 0 {
            next(&state, ctx, elapsed, k)
        } else {
            state
                .clone()
                .call(&k.next_state, &[ctx.to_variant(), elapsed.to_variant()])
                .try_to()
                .unwrap_or_default()
        };
        if to.is_empty() || to == read::<StringName>(&machine, &k.current) {
            break;
        }
        if !read::<VarDictionary>(&machine, &k.states).contains_key(&to) {
            machine.call(&k.warn_unknown, &[to.to_variant()]);
            break;
        }
        machine.call(&k.go_to, &[ctx.to_variant(), to.to_variant()]);
        taken += 1;
    }
    if taken >= read::<i64>(&machine, &k.max_transitions_per_tick) {
        let hits = read::<i64>(&machine, &k.thrash_count) + 1;
        write(&mut machine, &k.thrash_count, hits);
        machine.call(&k.warn_cap, &[]);
    }
    if let Some(state) = current(&machine, k)
        && let Ok(run) = state.get(&k.on_tick).try_to::<Callable>()
        && run.is_valid()
    {
        run.call(&[ctx.to_variant()]);
    }
}

fn current(machine: &Gd<RefCounted>, k: &Keys) -> Option<Gd<RefCounted>> {
    read::<VarDictionary>(machine, &k.states)
        .get(&machine.get(&k.current))?
        .try_to::<Option<Gd<RefCounted>>>()
        .ok()
        .flatten()
}

/// The timeout first, then the first transition whose test passes.
fn next(state: &Gd<RefCounted>, ctx: &Gd<RefCounted>, elapsed: f64, k: &Keys) -> StringName {
    let timeout = read::<f64>(state, &k.timeout);
    if timeout > 0.0 && elapsed >= timeout {
        let to = read::<StringName>(state, &k.timeout_to);
        if !to.is_empty() {
            return to;
        }
    }
    let ctx = ctx.to_variant();
    for entry in read::<VarArray>(state, &k.transitions).iter_shared() {
        let Ok(entry) = entry.try_to::<VarDictionary>() else {
            continue;
        };
        let passes = entry
            .get("test")
            .and_then(|test| test.try_to::<Callable>().ok())
            .is_some_and(|test| {
                test.is_valid() && test.call(std::slice::from_ref(&ctx)).booleanize()
            });
        if passes {
            return entry
                .get("to")
                .map(|to| StringName::from(&to.stringify()))
                .unwrap_or_default();
        }
    }
    StringName::default()
}
