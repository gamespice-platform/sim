//! `GSSimCell`: the switch of gs-sim's patched godot-cell (rust/vendor/godot-cell, README.gs-sim.md).
//!
//! With the binding's threads on, every `#[func]` call binds the instance through a blocking cell whose guards notified
//! their condvars on each drop (a futex syscall, about 2 us a call). The patch notifies only threads that wait.
//! `set_notify_always(true)` brings back upstream's notify-on-every-drop at run time: the fallback, and the A/B switch.
//!
//! `set_checks_as_upstream` is the same switch for the patched godot-core (rust/vendor/godot-core): the class name looked
//! up before every liveness check, and the engine asked on every cast to `Object`.

use std::sync::atomic::Ordering;

use godot::prelude::*;

/// Static switch for the instance-binding cell's notify mode (process-wide).
#[derive(GodotClass)]
#[class(base = Object, no_init)]
pub struct GSSimCell;

#[godot_api]
impl GSSimCell {
    /// True: every binding drop notifies as upstream godot-cell does. False (the default): only when a thread waits.
    #[func]
    fn set_notify_always(on: bool) {
        crate::calls::hit("GSSimCell.set_notify_always");
        godot_cell::NOTIFY_ALWAYS.store(on, Ordering::Relaxed);
    }

    /// Whether binding drops notify always (upstream behaviour).
    #[func]
    fn notify_always() -> bool {
        crate::calls::hit("GSSimCell.notify_always");
        godot_cell::NOTIFY_ALWAYS.load(Ordering::Relaxed)
    }

    /// True: object checks cost what upstream godot-core's do. False (the default): the patched, cheaper path.
    #[func]
    fn set_checks_as_upstream(on: bool) {
        crate::calls::hit("GSSimCell.set_checks_as_upstream");
        godot_core::CHECKS_AS_UPSTREAM.store(on, Ordering::Relaxed);
    }

    /// Whether object checks run as upstream's.
    #[func]
    fn checks_as_upstream() -> bool {
        crate::calls::hit("GSSimCell.checks_as_upstream");
        godot_core::CHECKS_AS_UPSTREAM.load(Ordering::Relaxed)
    }
}
