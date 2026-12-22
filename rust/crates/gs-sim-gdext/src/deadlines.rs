//! `GSSimDeadlines`: expiry ticks the script pushes on write, so a per-tick expiry walk is one call.

use godot::prelude::*;
use gs_sim_timer::deadlines::Deadlines;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeadlines {
    held: Deadlines,
}

#[godot_api]
impl GSSimDeadlines {
    /// Sets or moves [param key]'s due tick; a held key keeps its place in the order.
    #[func]
    fn set_due(&mut self, key: i64, due: i64) {
        crate::calls::hit("GSSimDeadlines.set_due");
        self.held.set(key, due);
    }

    #[func]
    fn clear(&mut self, key: i64) {
        crate::calls::hit("GSSimDeadlines.clear");
        self.held.clear(key);
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimDeadlines.reset");
        self.held.reset();
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimDeadlines.size");
        self.held.len() as i64
    }

    /// The keys due at [param tick] or before, in first-set order. They stay held until cleared.
    #[func]
    fn due(&self, tick: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimDeadlines.due");
        self.held.due(tick).collect()
    }
}
