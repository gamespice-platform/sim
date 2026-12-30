//! `GSSimMapIo`: the clock of a map's input/output logic (gs-map's `GSMapIO.advance`): the tick, the views of its movers,
//! and the script's `_flush` only on a tick an event falls due. The events themselves are the map's own logic, in script.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use crate::map_movers::GSSimMapMovers;
use crate::stock::Stock;

static IO: Stock = Stock::new("gs_map_io.gd", &["advance"]);

fn whole(io: &Gd<Object>, name: &str) -> i64 {
    io.get(name).try_to().unwrap_or(0)
}

fn flag(io: &Gd<Object>, name: &str) -> bool {
    io.get(name).try_to().unwrap_or(false)
}

/// Whether the first event of the queue (it is kept in order) is due by `now`.
fn due(io: &Gd<Object>, now: i64) -> bool {
    io.get("_queue")
        .try_to::<AnyArray>()
        .ok()
        .and_then(|queue| queue.get(0))
        .and_then(|event| event.try_to::<AnyDictionary>().ok())
        .and_then(|event| event.get("due"))
        .and_then(|due| due.try_to::<i64>().ok())
        .is_some_and(|due| due <= now)
}

/// Places the movers' models where they are now.
fn views(io: &mut Gd<Object>) {
    let animated = io
        .get("_animated")
        .try_to::<AnyArray>()
        .map_or(0, |rows| rows.len() as i64);
    if whole(io, "_viewed") != animated {
        io.call("_bind_views", &[]);
    }
    if let Ok(movers) = io.get("_mover_views").try_to::<Gd<GSSimMapMovers>>() {
        GSSimMapMovers::view(movers, io.clone());
    }
}

/// Nothing is bound here: an event may come back into the clock.
fn stock_advance(io: &mut Gd<Object>, ticks: i64) {
    for _ in 0..ticks {
        let now = whole(io, "now") + 1;
        io.set("now", &now.to_variant());
        io.set("_tick_events", &0i64.to_variant());
        if flag(io, "authoritative") && due(io, now) {
            io.call("_flush", &[]);
        }
        views(io);
    }
    if flag(io, "authoritative") {
        let now = io.get("now");
        io.emit_signal("settled", &[now]);
    }
}

/// Ends a tick of the volumes (`GSMapIO.settle`): what they fired without a delay runs now, and the views follow.
pub(crate) fn settle(io: &mut Gd<Object>) {
    if due(io, whole(io, "now")) {
        io.call("_flush", &[]);
    }
    views(io);
    let now = io.get("now");
    io.emit_signal("settled", &[now]);
}

/// Moves `io` on by `ticks`; a clock of a game's own class is asked in script.
pub(crate) fn advance(io: &mut Gd<Object>, ticks: i64) {
    if IO.own(io) != 0 {
        io.call("advance", &[ticks.to_variant()]);
        return;
    }
    stock_advance(io, ticks);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
struct GSSimMapIo {}

#[godot_api]
impl GSSimMapIo {
    /// Moves the clock on by `ticks` and runs every event that falls due, in (tick, order).
    #[func]
    fn advance(&self, mut io: Gd<Object>, ticks: i64) {
        crate::calls::hit("GSSimMapIo.advance");
        stock_advance(&mut io, ticks);
    }
}
