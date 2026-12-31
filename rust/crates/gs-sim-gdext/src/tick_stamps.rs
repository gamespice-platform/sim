//! `GSSimTickStamps`: when each physics tick began and when its scripts were done, for GameSpice Profiler.

use godot::classes::Time;
use godot::prelude::*;

/// Kept unread past this many numbers (a profiler that stopped reading), the stamps are dropped.
const LIMIT: usize = 8192;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimTickStamps {
    /// Pairs of tick start and scripts end in microseconds; an end of 0 was not seen.
    stamps: Vec<i64>,
}

fn now() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

#[godot_api]
impl GSSimTickStamps {
    /// A tick begins: connected to `SceneTree.physics_frame`.
    #[func]
    fn begin(&mut self) {
        crate::calls::hit("GSSimTickStamps.begin");
        if self.stamps.len() >= LIMIT {
            self.stamps.clear();
        }
        self.stamps.extend([now(), 0]);
    }

    /// The tick's scripts are done.
    #[func]
    pub(crate) fn end(&mut self) {
        crate::calls::hit("GSSimTickStamps.end");
        if let Some(last) = self.stamps.last_mut() {
            *last = now();
        }
    }

    /// The ticks stamped since the last call, and forgets them.
    #[func]
    pub(crate) fn take(&mut self) -> PackedInt64Array {
        crate::calls::hit("GSSimTickStamps.take");
        PackedInt64Array::from(std::mem::take(&mut self.stamps))
    }
}
