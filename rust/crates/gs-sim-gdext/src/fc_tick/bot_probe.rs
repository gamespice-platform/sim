//! The bot tick's profiling sections, timed here and handed to FcFrameProbe in one call a tick.

use std::cell::{Cell, RefCell};

use godot::classes::Time;
use godot::prelude::*;

use super::bot_commands::count_at;
use super::bots::GSSimFcBotTick;
use crate::names::{held, names, read};

names!(Names {
    add_rows,
    enabled,
    fine,
    interval,
    phase_timers,
    slow_tick_usec,
    timeline = "FcLoadTimeline",
    tracing,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// What reads the clocks this tick, and what they gathered.
#[derive(Default)]
pub(super) struct Probe {
    /// The sub-spans are recorded ([method lap]).
    fine: Cell<bool>,
    /// Something reads the sections: a recording, the slow-tick report, the frame cost or the load timeline.
    on: Cell<bool>,
    /// FcBotThreads.phase_timers.
    timers: Cell<bool>,
    /// The frame cost records.
    cost: Cell<bool>,
    spent: RefCell<Vec<(&'static str, i64)>>,
}

pub(super) fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

impl GSSimFcBotTick {
    /// Reads which clocks run this tick.
    pub(super) fn open_probe(&self) {
        NAMES.with(|k| {
            let (probe, cost) = (self.script("probe"), self.script("cost"));
            let cost = read::<bool>(&cost, &k.enabled);
            self.clocks.cost.set(cost);
            self.clocks.fine.set(read(&probe, &k.fine));
            self.clocks.on.set(
                cost || read::<f64>(&probe, &k.interval) > 0.0
                    || read::<i64>(&probe, &k.slow_tick_usec) > 0
                    || held::<Object>(&probe, &k.timeline)
                        .is_some_and(|line| read(&line, &k.tracing)),
            );
            self.clocks
                .timers
                .set(read(&self.script("threads"), &k.phase_timers));
        });
    }

    /// Whether the frame cost records.
    pub(super) fn costed(&self) -> bool {
        self.clocks.cost.get()
    }

    /// The clock a run of laps starts from; 0 while the sub-spans are off.
    pub(super) fn lap_start(&self) -> i64 {
        if self.clocks.fine.get() { usec() } else { 0 }
    }

    /// Charges the time since `since` to the sub-span `section`; the clock for the next lap, 0 while they are off.
    pub(super) fn lap(&self, section: &'static str, since: i64) -> i64 {
        if since == 0 || !self.clocks.fine.get() {
            return 0;
        }
        let now = usec();
        self.clocks.spent.borrow_mut().push((section, now - since));
        now
    }

    /// Charges the time since `since` to `section`, while something reads it.
    pub(super) fn probe(&self, section: &'static str, since: i64) {
        if self.clocks.on.get() {
            self.clocks
                .spent
                .borrow_mut()
                .push((section, usec() - since));
        }
    }

    /// The clock [method phase] counts from; 0 while the phase timers are off.
    pub(super) fn phase_start(&self) -> i64 {
        if self.clocks.timers.get() { usec() } else { 0 }
    }

    /// Charges the time since `since` to part `part` of FcBotThreads.phase_us.
    pub(super) fn phase(&self, part: i64, since: i64) {
        if self.clocks.timers.get() {
            count_at(
                &mut self.script("threads"),
                "phase_us",
                part,
                usec() - since,
            );
        }
    }

    /// Hands every section gathered since the last call over at once.
    pub(super) fn close_probe(&self) {
        let spent = self.clocks.spent.take();
        if spent.is_empty() {
            return;
        }
        let sections: Array<StringName> = spent
            .iter()
            .map(|&(name, _)| StringName::from(name))
            .collect();
        let times: PackedInt64Array = spent.iter().map(|&(_, time)| time).collect();
        NAMES.with(|k| {
            self.script("probe")
                .call(&k.add_rows, &[sections.to_variant(), times.to_variant()]);
        });
    }
}
