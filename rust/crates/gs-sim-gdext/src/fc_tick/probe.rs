//! `FcFrameProbe`, the game's static section clock, asked only while something records: a section that nobody reads
//! costs no script call.

use std::sync::{Mutex, PoisonError};

use godot::classes::{Script, Time};
use godot::prelude::*;

use super::{float, global, int, object};

/// The profiler's own totals, one of the clock's readers.
const FRAME_COST: &str = "res://addons/gs_core/profile/gs_frame_cost.gd";

/// The clock itself.
const CLOCK: &str = "res://game/fc_frame_probe.gd";

thread_local! {
    static TICK: StringName = StringName::from("_tick");
    static COST: Option<Gd<Script>> = try_load::<Script>(FRAME_COST).ok();
}

#[derive(Clone)]
pub(crate) struct Probe {
    script: Gd<Object>,
    pub(crate) fine: bool,
    records: bool,
    counts: bool,
}

impl Probe {
    /// Reads who records now; the answer holds for the tick.
    pub(crate) fn new(script: Gd<Object>) -> Self {
        let counts = float(&script.get("interval")) > 0.0 || int(&script.get("slow_tick_usec")) > 0;
        let cost = COST.with(|cost| cost.as_ref().is_none_or(|c| c.get("enabled").booleanize()));
        let traced =
            object(&script, "FcLoadTimeline").is_some_and(|line| line.get("tracing").booleanize());
        Self {
            fine: script.get("fine").booleanize(),
            records: counts || cost || traced,
            counts,
            script,
        }
    }

    pub(crate) fn now() -> i64 {
        Time::singleton().get_ticks_usec() as i64
    }

    /// The clock while the fine sections record, else 0.
    pub(crate) fn lap_start(&self) -> i64 {
        if self.fine { Self::now() } else { 0 }
    }

    /// Charges `section` since `since` while the fine sections record; the clock now.
    pub(crate) fn lap(&mut self, section: &str, since: i64) -> i64 {
        if !self.fine {
            return 0;
        }
        let section = StringName::from(section).to_variant();
        int(&self.script.call("lap", &[section, since.to_variant()]))
    }

    pub(crate) fn add(&mut self, section: &str, since: i64) {
        if self.records {
            let section = StringName::from(section).to_variant();
            self.script.call("add", &[section, since.to_variant()]);
        }
    }

    pub(crate) fn count(&mut self, event: &str, amount: Variant) {
        if self.counts {
            let event = StringName::from(event).to_variant();
            self.script.call("count", &[event, amount]);
        }
    }

    /// `of.name.tick(args)` when there is one, charged to `section`.
    pub(crate) fn ticked(
        &mut self,
        of: &Gd<Object>,
        name: &str,
        args: &[Variant],
        section: &str,
        since: &mut i64,
    ) {
        if let Some(mut system) = object(of, name) {
            system.call("tick", args);
            *since = self.lap(section, *since);
        }
    }
}

/// The clock as the bots' world reads it, looked up once a tick; brains ask from worker threads too.
#[derive(Default)]
pub(crate) struct TickProbe(Mutex<(Option<i64>, Option<Probe>)>);

impl TickProbe {
    /// The clock of the world's tick; `None` while nothing records.
    pub(crate) fn at(&self, world: &Gd<Object>) -> Option<Probe> {
        let tick = TICK.with(|name| int(&world.get(name)));
        {
            let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if held.0 == Some(tick) {
                return held.1.clone();
            }
        }
        let probe = global(CLOCK)
            .map(Probe::new)
            .filter(|probe| probe.records || probe.fine);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = (Some(tick), probe.clone());
        probe
    }
}
