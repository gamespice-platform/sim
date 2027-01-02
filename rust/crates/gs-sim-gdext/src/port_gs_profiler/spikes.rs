//! `GSSimSpikeTally`: what `GSProfiler` does with a frame over its budget: names the cause, keeps the count, worst and
//! beat of each cause, and asks the script for a warning no more often than its settings allow.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Time;
use godot::prelude::*;

use super::period::Times;
use crate::game_frame::{float, num};
use crate::profiler_frames::{PHASES, inner, number, rows};

/// Spike times kept per cause.
const KEEP: usize = 64;

struct Cause {
    name: String,
    times: Times,
    spikes: i64,
    worst_ms: f64,
    /// Seconds; when this cause was last warned about, and the spikes left out since.
    warned: f64,
    skipped: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpikeTally {
    #[init(val = 0.12)]
    tolerance: f64,
    #[init(val = 4)]
    min_spikes: i64,
    seen: i64,
    last: VarDictionary,
    all: Times,
    /// In the order they were first seen.
    causes: Vec<Cause>,
}

#[godot_api]
impl GSSimSpikeTally {
    /// The beat's settings: `GSProfilerPeriod.tolerance` and `min_spikes`.
    #[func]
    fn limits(&mut self, tolerance: f64, min_spikes: i64) {
        crate::calls::hit("GSSimSpikeTally.limits");
        self.tolerance = tolerance;
        self.min_spikes = min_spikes;
    }

    #[func]
    fn seen(&self) -> i64 {
        crate::calls::hit("GSSimSpikeTally.seen");
        self.seen
    }

    /// The last spike, as [method attribute] gave it.
    #[func]
    fn last(&self) -> VarDictionary {
        crate::calls::hit("GSSimSpikeTally.last");
        self.last.clone()
    }

    /// {cause: {spikes, worst_ms, period}}.
    #[func]
    fn by_cause(&self) -> VarDictionary {
        crate::calls::hit("GSSimSpikeTally.by_cause");
        let mut out = VarDictionary::new();
        for cause in &self.causes {
            let mut row = VarDictionary::new();
            row.set("spikes", cause.spikes);
            row.set("worst_ms", cause.worst_ms);
            row.set("period", self.beat_text(&cause.times).as_str());
            out.set(cause.name.as_str(), &row.to_variant());
        }
        out
    }

    /// The beat of the spikes blamed on [param cause] ("" for all), or {}.
    #[func]
    fn beat(&self, cause: GString) -> VarDictionary {
        crate::calls::hit("GSSimSpikeTally.beat");
        let cause = cause.to_string();
        let times = if cause.is_empty() {
            Some(&self.all)
        } else {
            let row = self.causes.iter().find(|row| row.name == cause);
            row.map(|row| &row.times)
        };
        times
            .and_then(|times| times.detect(self.tolerance, self.min_spikes))
            .map_or_else(VarDictionary::new, |beat| beat.table())
    }

    /// `GSProfilerReport.attribute`: the system that took at least [param cause_share] of the frame [param rec], else
    /// "engine.<phase>", plus hints from its counter deltas, marks and new nodes.
    #[func]
    fn attribute(rec: VarDictionary, cause_share: f64) -> VarDictionary {
        crate::calls::hit("GSSimSpikeTally.attribute");
        attributed(&rec, cause_share).0
    }
}

impl GSSimSpikeTally {
    /// One frame `rec` over the budget of `profiler`. No borrow is held across a script call: a listener of `spike` may
    /// read the tally.
    pub(crate) fn note(
        mut this: Gd<Self>,
        profiler: &mut Gd<Object>,
        config: &Gd<Object>,
        rec: &VarDictionary,
        cause_share: f64,
    ) {
        let (mut info, name) = attributed(rec, cause_share);
        let ms = info.get("ms").map_or(0.0, |v| float(&v));
        let at = info.get("t").map_or(0.0, |v| float(&v));
        let row = this.bind_mut().count(&name, at, ms, &mut info);
        let told = info.to_variant();
        if profiler.get("_recording").booleanize() {
            profiler
                .get("_rec_spikes")
                .call("append", std::slice::from_ref(&told));
        }
        profiler.emit_signal("spike", std::slice::from_ref(&told));
        if !config.get("enabled").booleanize() {
            return;
        }
        let every = num(config, "warn_every_s");
        let Some(skipped) = this.bind_mut().warns(row, every) else {
            return;
        };
        profiler.call("_warn_spike", &[told, skipped.to_variant()]);
    }

    /// Counts the spike under its cause and writes the cause's beat into `info`. Gives the cause's row.
    fn count(&mut self, name: &str, at: f64, ms: f64, info: &mut VarDictionary) -> usize {
        self.seen += 1;
        self.all.add(at, KEEP);
        let known = self.causes.iter().position(|row| row.name == name);
        let row = known.unwrap_or_else(|| {
            self.causes.push(Cause {
                name: name.to_owned(),
                times: Times::default(),
                spikes: 0,
                worst_ms: 0.0,
                warned: f64::NEG_INFINITY,
                skipped: 0,
            });
            self.causes.len() - 1
        });
        let cause = &mut self.causes[row];
        cause.times.add(at, KEEP);
        cause.spikes += 1;
        cause.worst_ms = cause.worst_ms.max(ms);
        let period = self.beat_text(&self.causes[row].times);
        info.set("period", period.as_str());
        self.last = info.clone();
        row
    }

    /// The spikes left out since the last warning, when the cause is due another.
    fn warns(&mut self, row: usize, every_s: f64) -> Option<i64> {
        let now = Time::singleton().get_ticks_msec() as f64 / 1000.0;
        let cause = self.causes.get_mut(row)?;
        if now - cause.warned < every_s {
            cause.skipped += 1;
            return None;
        }
        cause.warned = now;
        Some(std::mem::take(&mut cause.skipped))
    }

    fn beat_text(&self, times: &Times) -> String {
        let found = times.detect(self.tolerance, self.min_spikes);
        found.map_or_else(String::new, |beat| beat.text())
    }
}

/// The spike `rec` is, and its cause.
fn attributed(rec: &VarDictionary, cause_share: f64) -> (VarDictionary, String) {
    let rec = rec.clone().upcast_any_dictionary();
    let ms = number(&rec, "ms");
    let systems = inner(&rec, "systems").map_or_else(Vec::new, |of| rows(&of));
    let mut spent = VarDictionary::new();
    let mut top: Option<(&str, &AnyDictionary)> = None;
    let mut top_ms = 0.0;
    for (name, row) in &systems {
        let took = number(row, "ms");
        spent.set(name.as_str(), took);
        if took > top_ms {
            top_ms = took;
            top = Some((name.as_str(), row));
        }
    }
    let (cause, what) = match top.filter(|(name, _)| !name.is_empty() && top_ms >= ms * cause_share)
    {
        Some((name, row)) => {
            let what = row.get("what").map(|v| v.stringify().to_string());
            (name.to_owned(), what.unwrap_or_default())
        }
        None => (format!("engine.{}", slowest(&rec)), String::new()),
    };
    let mut out = VarDictionary::new();
    out.set("t", number(&rec, "t"));
    out.set("ms", ms);
    out.set("cause", cause.as_str());
    out.set("what", what.as_str());
    out.set("hints", &hints(&rec).to_variant());
    out.set("period", "");
    for phase in PHASES {
        out.set(phase, number(&rec, phase));
    }
    out.set("systems", &spent.to_variant());
    (out, cause)
}

/// The slowest phase; script when nothing is slower.
fn slowest(rec: &AnyDictionary) -> &'static str {
    let mut phase = "script";
    for other in PHASES {
        if number(rec, other) > number(rec, phase) {
            phase = other;
        }
    }
    phase
}

fn hints(rec: &AnyDictionary) -> Array<GString> {
    let mut out = Array::<GString>::new();
    if let Some(deltas) = inner(rec, "deltas") {
        for (key, over, before, after) in [
            ("compile", 0, "", " shader compile(s)"),
            ("added", 0, "+", " nodes"),
            ("res", 0, "+", " resources"),
            ("kb", 512, "+", " KB static memory"),
            ("logs", 0, "", " log line(s)"),
        ] {
            let count = number(&deltas, key) as i64;
            if count > over {
                out.push(&GString::from(format!("{before}{count}{after}").as_str()));
            }
        }
    }
    for (key, label) in [("added", "new="), ("marks", "marks=")] {
        let list = rec.get(key).and_then(|v| v.try_to::<AnyArray>().ok());
        let Some(list) = list.filter(|list| !list.is_empty()) else {
            continue;
        };
        let mut names = Vec::new();
        for name in list.iter_shared().take(3) {
            names.push(name.stringify().to_string());
        }
        out.push(&GString::from(
            format!("{label}{}", names.join(", ")).as_str(),
        ));
    }
    out
}
