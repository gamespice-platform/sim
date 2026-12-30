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

/// Who reads the clock this tick, and the tables they read (`FcFrameProbe._sections` and `_tick_spans`,
/// `GSFrameCost._rows`): written here, so a recording costs no script call a section.
#[derive(Clone)]
pub(crate) struct Probe {
    pub(crate) fine: bool,
    /// Section to `[usec, calls, most]` while a report gathers.
    sections: Option<VarDictionary>,
    /// Section to `[usec, calls]` of this tick, while slow ticks are dumped.
    spans: Option<VarDictionary>,
    cost: Option<Cost>,
    /// `FcLoadTimeline` while it traces.
    timeline: Option<Gd<Object>>,
}

/// The profiler's totals while it records.
#[derive(Clone)]
struct Cost {
    script: Gd<Script>,
    /// `None` while it keeps a trace too: each span is then its script's to write.
    rows: Option<VarDictionary>,
}

/// Adds `amount` to `key`'s row of `N` numbers: the sum, the calls and, in a row of three, the most.
fn bump<const N: usize>(rows: &mut VarDictionary, key: &StringName, amount: i64) {
    let mut row = rows
        .get(key)
        .and_then(|row| row.try_to::<PackedInt64Array>().ok())
        .filter(|row| row.len() >= N)
        .unwrap_or_else(|| PackedInt64Array::from([0_i64; N]));
    if let [sum, calls, most @ ..] = row.as_mut_slice() {
        *sum += amount;
        *calls += 1;
        if let Some(most) = most.first_mut() {
            *most = amount.max(*most);
        }
    }
    rows.set(key, &row.to_variant());
}

impl Probe {
    /// Reads who records now; the answer holds for the tick.
    pub(crate) fn new(script: Gd<Object>) -> Self {
        let table = |name: &str| script.get(name).try_to::<VarDictionary>().ok();
        let cost = COST.with(|cost| {
            let script = cost
                .as_ref()
                .filter(|c| c.get("enabled").booleanize())?
                .clone();
            let rows = if script.get("trace").booleanize() {
                None
            } else {
                script.get("_rows").try_to().ok()
            };
            Some(Cost { script, rows })
        });
        Self {
            fine: script.get("fine").booleanize(),
            sections: if float(&script.get("interval")) > 0.0 {
                table("_sections")
            } else {
                None
            },
            spans: if int(&script.get("slow_tick_usec")) > 0 {
                table("_tick_spans")
            } else {
                None
            },
            cost,
            timeline: object(&script, "FcLoadTimeline")
                .filter(|line| line.get("tracing").booleanize()),
        }
    }

    pub(crate) fn now() -> i64 {
        Time::singleton().get_ticks_usec() as i64
    }

    fn records(&self) -> bool {
        self.counts() || self.cost.is_some() || self.timeline.is_some()
    }

    fn counts(&self) -> bool {
        self.sections.is_some() || self.spans.is_some()
    }

    /// The clock while the fine sections record, else 0.
    pub(crate) fn lap_start(&self) -> i64 {
        if self.fine { Self::now() } else { 0 }
    }

    /// Charges `section` since `since` while the fine sections record; the clock after its own bookkeeping.
    pub(crate) fn lap(&mut self, section: &str, since: i64) -> i64 {
        if !self.fine {
            return 0;
        }
        let spent = Self::now() - since;
        self.charge(&StringName::from(section), spent, "lap");
        Self::now()
    }

    pub(crate) fn add(&mut self, section: &str, since: i64) {
        if self.records() {
            let spent = Self::now() - since;
            self.charge(&StringName::from(section), spent, "section");
        }
    }

    /// [`Self::add`] with the time already measured.
    pub(crate) fn add_spent(&mut self, section: &StringName, spent: i64) {
        if self.records() {
            self.charge(section, spent, "section");
        }
    }

    pub(crate) fn count(&mut self, event: &str, amount: Variant) {
        if self.counts() {
            self.tally(&StringName::from(event), int(&amount));
        }
    }

    fn tally(&mut self, key: &StringName, amount: i64) {
        if let Some(spans) = &mut self.spans {
            bump::<2>(spans, key, amount);
        }
        if let Some(sections) = &mut self.sections {
            bump::<3>(sections, key, amount);
        }
    }

    fn charge(&mut self, section: &StringName, spent: i64, kind: &str) {
        if let Some(line) = &mut self.timeline
            && spent >= int(&line.get("SLOW_SECTION_USEC"))
        {
            let said = format!("{kind} {section} {} ms", spent / 1000);
            line.call("mark", &[said.to_variant()]);
        }
        if let Some(cost) = &mut self.cost {
            let system = StringName::from(format!("arena.{section}").as_str());
            match &mut cost.rows {
                Some(rows) => bump::<3>(rows, &system, spent),
                None => {
                    let args = [system.to_variant(), spent.to_variant()];
                    cost.script.call("add_usec", &args);
                }
            }
        }
        self.tally(section, spent);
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
            .filter(|probe| probe.records() || probe.fine);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = (Some(tick), probe.clone());
        probe
    }
}
