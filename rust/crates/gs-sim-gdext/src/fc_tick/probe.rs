//! `FcFrameProbe`, the game's static section clock, asked only while something records: a section that nobody reads
//! costs no script call.

use godot::classes::{Script, Time};
use godot::prelude::*;

use super::{float, int, object};

/// The profiler's own totals, one of the clock's readers.
const FRAME_COST: &str = "res://addons/gs_core/profile/gs_frame_cost.gd";

thread_local! {
    static COST: Option<Gd<Script>> = try_load::<Script>(FRAME_COST).ok();
}

pub(super) struct Probe {
    script: Gd<Object>,
    pub(super) fine: bool,
    records: bool,
    counts: bool,
}

impl Probe {
    /// Reads who records now; the answer holds for the tick.
    pub(super) fn new(script: Gd<Object>) -> Self {
        let counts =
            float(&script.get("interval")) > 0.0 || int(&script.get("slow_tick_usec")) > 0;
        let cost =
            COST.with(|cost| cost.as_ref().is_none_or(|c| c.get("enabled").booleanize()));
        let traced = object(&script, "FcLoadTimeline")
            .is_some_and(|line| line.get("tracing").booleanize());
        Self {
            fine: script.get("fine").booleanize(),
            records: counts || cost || traced,
            counts,
            script,
        }
    }

    pub(super) fn now() -> i64 {
        Time::singleton().get_ticks_usec() as i64
    }

    pub(super) fn script(&self) -> Gd<Object> {
        self.script.clone()
    }

    /// The clock while the fine sections record, else 0.
    pub(super) fn lap_start(&self) -> i64 {
        if self.fine { Self::now() } else { 0 }
    }

    /// Charges `section` since `since` while the fine sections record; the clock now.
    pub(super) fn lap(&mut self, section: &str, since: i64) -> i64 {
        if !self.fine {
            return 0;
        }
        let section = StringName::from(section).to_variant();
        int(&self.script.call("lap", &[section, since.to_variant()]))
    }

    pub(super) fn add(&mut self, section: &str, since: i64) {
        if self.records {
            let section = StringName::from(section).to_variant();
            self.script.call("add", &[section, since.to_variant()]);
        }
    }

    pub(super) fn count(&mut self, event: &str, amount: Variant) {
        if self.counts {
            let event = StringName::from(event).to_variant();
            self.script.call("count", &[event, amount]);
        }
    }

    /// `of.name.tick(args)` when there is one, charged to `section`.
    pub(super) fn ticked(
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
