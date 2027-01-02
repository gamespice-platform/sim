//! `GSLogicGraph.update`: the clock, the timers and whether an input has come due, once per tick. What a timer or an
//! input then does is the graph's event rules, in the script.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::RefCounted;
use godot::prelude::*;

use crate::names::{held, names, read, read_array, read_dict, write};

names!(Keys {
    config,
    enabled,
    time,
    timers = "_timers",
    pending = "_pending",
    elapsed,
    keys,
    fire,
    drain = "_drain",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimLogicGraph {
    base: Base<RefCounted>,
}

fn number(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|whole| whole as f64))
        .or_else(|| {
            let text = value.try_to::<GString>().ok()?;
            Some(text.to_float())
        })
}

/// Advances one timer, firing `ontimer` once per interval that passed.
fn advance(graph: &mut Gd<Object>, timer: &mut Gd<Object>, dt: f64, keys: &Keys) {
    if !read::<bool>(timer, &keys.enabled) {
        return;
    }
    let interval = read_dict(timer, &keys.keys)
        .get(&"interval".to_variant())
        .as_ref()
        .and_then(number)
        .unwrap_or(1.0);
    if interval <= 0.0 {
        return;
    }
    let mut elapsed = read::<f64>(timer, &keys.elapsed) + dt;
    write(timer, &keys.elapsed, elapsed);
    while elapsed >= interval {
        write(timer, &keys.elapsed, elapsed - interval);
        graph.call(
            &keys.fire,
            &[timer.to_variant(), "ontimer".to_variant(), Variant::nil()],
        );
        // A listener of `fired` may have reset the timer.
        elapsed = read(timer, &keys.elapsed);
    }
}

#[godot_api]
impl GSSimLogicGraph {
    /// Moves the clock on, advances timers, and dispatches every input that has come due, in order.
    #[func(gd_self)]
    fn update(this: Gd<Self>, dt: f64) {
        KEYS.with(|keys| {
            let mut graph = this.upcast::<Object>();
            let enabled = held::<Object>(&graph, &keys.config)
                .is_some_and(|config| read::<bool>(&config, &keys.enabled));
            if !enabled || dt < 0.0 {
                return;
            }
            let now = read::<f64>(&graph, &keys.time) + dt;
            write(&mut graph, &keys.time, now);
            for timer in read_array(&graph, &keys.timers).iter_shared() {
                if let Ok(mut timer) = timer.try_to::<Gd<Object>>() {
                    advance(&mut graph, &mut timer, dt, keys);
                }
            }
            // The queue is in due order, so its first row answers for all of it.
            let due = read_array(&graph, &keys.pending)
                .iter_shared()
                .next()
                .and_then(|row| row.try_to::<VarDictionary>().ok())
                .and_then(|row| row.get("due"))
                .as_ref()
                .and_then(number)
                .is_some_and(|due| due <= now);
            if due {
                graph.call(&keys.drain, &[]);
            }
        });
    }
}
