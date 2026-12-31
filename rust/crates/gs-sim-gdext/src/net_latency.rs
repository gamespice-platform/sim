//! `GSSimNetLatency`: the packets `cl_latency_baseline` holds back. The queue (`[due, Callable]` rows) and its clock stay
//! on the `GSNetLatency` script object, which also owns the settings.

use crate::game_frame::num;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetLatency {}

fn queue(latency: &Gd<Object>) -> Option<VarArray> {
    latency.get("_queue").try_to::<VarArray>().ok()
}

/// Whether anything waits or would be held: `GSNetLatency.busy`.
pub(crate) fn busy(latency: &Gd<Object>) -> bool {
    num(latency, "_effective") > 0.0 || queue(latency).is_some_and(|held| !held.is_empty())
}

/// Keeps [param action] until the latency from now has passed.
pub(crate) fn hold(latency: &Gd<Object>, action: &Variant) {
    let Some(mut held) = queue(latency) else {
        return;
    };
    let due = num(latency, "_now") + num(latency, "_effective");
    held.push(&varray![&due.to_variant(), action].to_variant());
}

/// Moves the clock on and runs what came due, in order. The queue is read again for each one: what a packet runs may
/// switch the latency off, which sends everything held and starts a new queue.
pub(crate) fn advance(latency: &mut Gd<Object>, delta: f64) {
    let now = num(latency, "_now") + delta;
    latency.set("_now", &now.to_variant());
    while let Some(mut held) = queue(latency) {
        let Some(row) = held.get(0).and_then(|row| row.try_to::<VarArray>().ok()) else {
            return;
        };
        let due = row.get(0).map_or(0.0, |due| crate::game_frame::float(&due));
        if due > now {
            return;
        }
        let _ = held.pop_front();
        if let Some(action) = row.get(1).and_then(|row| row.try_to::<Callable>().ok()) {
            action.call(&[]);
        }
    }
}

#[godot_api]
impl GSSimNetLatency {
    /// `GSNetLatency.hold`.
    #[func]
    fn hold(latency: Gd<Object>, action: Variant) {
        crate::calls::hit("GSSimNetLatency.hold");
        hold(&latency, &action);
    }

    /// `GSNetLatency.advance`, for a host that drives its own clock.
    #[func]
    fn advance(mut latency: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNetLatency.advance");
        advance(&mut latency, delta);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetLatencyHost {}

fn flush(latency: &mut Gd<Object>) {
    let Some(held) = queue(latency) else { return };
    latency.set("_queue", &VarArray::new().to_variant());
    for row in held.iter_shared() {
        if let Ok(row) = row.try_to::<VarArray>()
            && let Some(action) = row.get(1).and_then(|v| v.try_to::<Callable>().ok())
        {
            action.call(&[]);
        }
    }
}
fn cvar(latency: &mut Gd<Object>, name: &GString, value: &GString) -> bool {
    let Ok(value) = value.to_string().parse::<f64>() else {
        return false;
    };
    match name.to_string().as_str() {
        "cl_latency_baseline" => latency.set("requested", &value.to_variant()),
        "sv_allow_client_latency" => latency.set("allowed", &(value != 0.).to_variant()),
        _ => return false,
    }
    true
}
#[godot_api]
impl GSSimNetLatencyHost {
    #[func(gd_self)]
    fn set_cvar(this: Gd<Self>, cvar_name: GString, value: GString) -> bool {
        cvar(&mut this.upcast(), &cvar_name, &value)
    }
    #[func(gd_self)]
    fn _on_replicated(this: Gd<Self>, cvar_name: GString, value: GString) {
        cvar(&mut this.upcast(), &cvar_name, &value);
    }
    #[func(gd_self)]
    fn _refresh(this: Gd<Self>) {
        let mut latency = this.upcast::<Object>();
        let effective = if latency.get("allowed").booleanize() {
            num(&latency, "requested")
        } else {
            0.
        };
        if effective == num(&latency, "_effective") {
            return;
        }
        latency.set("_effective", &effective.to_variant());
        if effective == 0. {
            flush(&mut latency)
        }
        latency.emit_signal("changed", vslice![effective]);
    }
    #[func(gd_self)]
    fn effective(this: Gd<Self>) -> f64 {
        num(&this.upcast(), "_effective")
    }

    #[func(gd_self)]
    fn delaying(this: Gd<Self>) -> bool {
        num(&this.upcast(), "_effective") > 0.0
    }

    #[func(gd_self)]
    fn busy(this: Gd<Self>) -> bool {
        busy(&this.upcast())
    }

    #[func(gd_self)]
    fn hold(this: Gd<Self>, action: Callable) {
        hold(&this.upcast(), &action.to_variant());
    }

    #[func(gd_self)]
    fn advance(this: Gd<Self>, delta: f64) {
        advance(&mut this.upcast(), delta);
    }

    #[func(gd_self)]
    fn pending(this: Gd<Self>) -> i64 {
        queue(&this.upcast()).map_or(0, |held| held.len() as i64)
    }

    #[func(gd_self)]
    fn _flush(this: Gd<Self>) {
        flush(&mut this.upcast());
    }
}
