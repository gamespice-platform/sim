//! `GSProfilerPeriod`: the fixed interval spikes repeat on.

use std::collections::{BTreeSet, VecDeque};

use godot::prelude::*;

/// The interval most gaps are a whole multiple of.
pub(crate) struct Beat {
    period_s: f64,
    beats: usize,
    spikes: usize,
    phase_s: f64,
}

impl Beat {
    /// "every 1.00 s (8 of 9 gaps)".
    pub(crate) fn text(&self) -> String {
        line(self.period_s, self.beats as i64, self.spikes as i64)
    }

    pub(crate) fn table(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("period_s", self.period_s);
        out.set("beats", self.beats as i64);
        out.set("spikes", self.spikes as i64);
        out.set("phase_s", self.phase_s);
        out
    }
}

fn line(period_s: f64, beats: i64, spikes: i64) -> String {
    format!("every {period_s:.2} s ({beats} of {} gaps)", spikes - 1)
}

/// Spike times, newest last.
#[derive(Default)]
pub(crate) struct Times(VecDeque<f64>);

impl Times {
    pub(crate) fn add(&mut self, at: f64, keep: usize) {
        self.0.push_back(at);
        while self.0.len() > keep {
            self.0.pop_front();
        }
    }

    /// `tolerance` is how far from a whole number of periods a gap may be, as a fraction of the period.
    pub(crate) fn detect(&self, tolerance: f64, min_spikes: i64) -> Option<Beat> {
        let last = *self.0.back()?;
        if (self.0.len() as i64) < min_spikes {
            return None;
        }
        let mut gaps = Vec::with_capacity(self.0.len());
        for (from, to) in self.0.iter().zip(self.0.iter().skip(1)) {
            if to - from > 0.0 {
                gaps.push(to - from);
            }
        }
        if (gaps.len() as i64) < min_spikes - 1 {
            return None;
        }
        let share = (gaps.len() as f64 * 0.75).ceil() as i64;
        let needed = share.max(min_spikes - 1);
        let mut best: Option<(f64, usize)> = None;
        let mut tried = BTreeSet::new();
        for gap in &gaps {
            // Every gap is a candidate, and so is its half and third, for a beat whose spikes skip.
            for part in [1.0, 2.0, 3.0] {
                let candidate = gap / part;
                if candidate < 0.05 || !tried.insert((candidate * 200.0).round() as i64) {
                    continue;
                }
                let (period, beats) = fit(&gaps, candidate, tolerance);
                let better =
                    best.is_none_or(|(had, most)| beats > most || (beats == most && period > had));
                if beats as i64 >= needed && better {
                    best = Some((period, beats));
                }
            }
        }
        best.map(|(period_s, beats)| Beat {
            period_s,
            beats,
            spikes: self.0.len(),
            phase_s: last % period_s,
        })
    }
}

/// The period refined from the gaps that fit `candidate`, so 0.98, 1.02 and 2.01 give 1.00, and how many fit.
fn fit(gaps: &[f64], candidate: f64, tolerance: f64) -> (f64, usize) {
    let (mut beats, mut sum, mut periods) = (0, 0.0, 0.0);
    for gap in gaps {
        let whole = (gap / candidate).round();
        if !(1.0..=4.0).contains(&whole) || (gap / candidate - whole).abs() > tolerance {
            continue;
        }
        beats += 1;
        sum += gap;
        periods += whole;
    }
    let period = if periods > 0.0 {
        sum / periods
    } else {
        candidate
    };
    (period, beats)
}

/// The spike times behind a script's `GSProfilerPeriod`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpikePeriod {
    times: Times,
}

#[godot_api]
impl GSSimSpikePeriod {
    /// Records a spike at [param t_s] seconds and keeps the newest [param keep].
    #[func]
    fn add(&mut self, t_s: f64, keep: i64) {
        crate::calls::hit("GSSimSpikePeriod.add");
        self.times.add(t_s, usize::try_from(keep).unwrap_or(0));
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimSpikePeriod.clear");
        self.times.0.clear();
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimSpikePeriod.count");
        self.times.0.len() as i64
    }

    /// {period_s, beats, spikes, phase_s}, or {} when nothing repeats.
    #[func]
    fn detect(&self, tolerance: f64, min_spikes: i64) -> VarDictionary {
        crate::calls::hit("GSSimSpikePeriod.detect");
        let found = self.times.detect(tolerance, min_spikes);
        found.map_or_else(VarDictionary::new, |beat| beat.table())
    }

    /// The line for a result of [method detect] that is not empty.
    #[func]
    fn describe_found(period_s: f64, beats: i64, spikes: i64) -> GString {
        crate::calls::hit("GSSimSpikePeriod.describe_found");
        GString::from(line(period_s, beats, spikes).as_str())
    }
}
