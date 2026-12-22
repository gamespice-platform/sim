//! What is remembered per predicted entity, and the counters.

use std::collections::{BTreeMap, HashMap};

/// Most emptied rows kept for reuse.
const SPARE_MAX: usize = 256;

/// Why a server tick had no prediction, in the order the script asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Unpredicted,
    Repeat,
    NoneKept,
    Ahead,
    Forgotten,
    Hole,
}

impl Reason {
    /// The script's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Reason::Unpredicted => "unpredicted",
            Reason::Repeat => "repeat",
            Reason::NoneKept => "none_kept",
            Reason::Ahead => "ahead",
            Reason::Forgotten => "forgotten",
            Reason::Hole => "hole",
        }
    }
}

/// `GSNetConfig`'s correction settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuning {
    pub epsilon: f64,
    pub smooth_sec: f64,
    pub snap: f64,
    pub large_ease_sec: f64,
    pub large_snap: f64,
}

impl Tuning {
    fn limit(&self) -> f64 {
        if self.large_ease_sec > 0.0 {
            max(self.snap, self.large_snap)
        } else {
            self.snap
        }
    }

    fn ease_sec(&self, size: f64) -> f64 {
        if size > self.snap && self.large_ease_sec > 0.0 {
            self.large_ease_sec
        } else {
            self.smooth_sec
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Correction {
    offset: [f32; 3],
    at_ms: i64,
    sec: f64,
}

#[derive(Debug)]
struct Track<V> {
    /// Tick -> a value per slot; none where the entity had no such property.
    kept: BTreeMap<i64, Vec<Option<V>>>,
    last_predicted: Option<i64>,
    last_reconciled: Option<i64>,
    was_predicting: Option<bool>,
    correction: Option<Correction>,
}

impl<V> Default for Track<V> {
    fn default() -> Self {
        Self {
            kept: BTreeMap::new(),
            last_predicted: None,
            last_reconciled: None,
            was_predicting: None,
            correction: None,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Counters {
    pub replays: i64,
    pub corrections: i64,
    pub snaps: i64,
    pub last_replay_ticks: i64,
    pub skipped: i64,
    pub ticks_jumped: i64,
    pub ticks_repredicted: i64,
    pub replay_gaps: i64,
    pub unpredicted: i64,
    pub unpredicted_moves: i64,
    pub worst_snap: f64,
    pub worst_error: f64,
}

/// What a finished replay moved the entity by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settled {
    pub error: f64,
    pub snapped: bool,
}

/// `GSNetPredictor`'s state. `V` is a kept value.
#[derive(Debug)]
pub struct Predictor<V> {
    tracks: HashMap<i64, Track<V>>,
    spare: Vec<Vec<Option<V>>>,
    reasons: Vec<(Reason, i64)>,
    reconciled_before: i64,
    pub counters: Counters,
}

impl<V> Default for Predictor<V> {
    fn default() -> Self {
        Self {
            tracks: HashMap::new(),
            spare: Vec::new(),
            reasons: Vec::new(),
            reconciled_before: -1,
            counters: Counters::default(),
        }
    }
}

fn max(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

fn length(v: [f32; 3]) -> f64 {
    f64::from((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt())
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl<V> Predictor<V> {
    fn track(&mut self, id: i64) -> &mut Track<V> {
        self.tracks.entry(id).or_default()
    }

    /// `tick` was simulated for `id`.
    pub fn note_predicted(&mut self, id: i64, tick: i64) {
        let last = self
            .track(id)
            .last_predicted
            .replace(tick)
            .filter(|&t| t >= 0);
        if let Some(last) = last {
            if tick > last + 1 {
                self.counters.ticks_jumped += tick - last - 1;
            } else if tick <= last {
                self.counters.ticks_repredicted += 1;
            }
        }
    }

    /// An empty row of `slots`, reused when one was dropped.
    pub fn row(&mut self, slots: usize) -> Vec<Option<V>> {
        let mut row = self.spare.pop().unwrap_or_default();
        row.resize_with(slots, || None);
        row
    }

    fn recycle(spare: &mut Vec<Vec<Option<V>>>, mut row: Vec<Option<V>>) {
        if spare.len() < SPARE_MAX {
            row.clear();
            spare.push(row);
        }
    }

    /// Keeps what `tick` produced, bounded by `history` ticks.
    pub fn keep(&mut self, id: i64, tick: i64, row: Vec<Option<V>>, history: i64) {
        let track = self.tracks.entry(id).or_default();
        if let Some(old) = track.kept.insert(tick, row) {
            Self::recycle(&mut self.spare, old);
        }
        if track.kept.len() as i64 > history {
            let newer = track.kept.split_off(&(tick - history));
            for (_, old) in std::mem::replace(&mut track.kept, newer) {
                Self::recycle(&mut self.spare, old);
            }
        }
    }

    /// Takes a kept tick out to compare it; [`Self::put_back`] returns it. None when it holds no value.
    pub fn take_kept(&mut self, id: i64, tick: i64) -> Option<Vec<Option<V>>> {
        let kept = &mut self.tracks.get_mut(&id)?.kept;
        if kept.get(&tick)?.iter().all(Option::is_none) {
            return None;
        }
        kept.remove(&tick)
    }

    pub fn put_back(&mut self, id: i64, tick: i64, row: Vec<Option<V>>) {
        self.track(id).kept.entry(tick).or_insert(row);
    }

    /// Drops the kept ticks through `through`.
    pub fn forget_through(&mut self, id: i64, through: i64) {
        if let Some(track) = self.tracks.get_mut(&id) {
            let newer = track.kept.split_off(&through.saturating_add(1));
            for (_, old) in std::mem::replace(&mut track.kept, newer) {
                Self::recycle(&mut self.spare, old);
            }
        }
    }

    /// Drops the kept ticks from `from` on.
    pub fn forget_from(&mut self, id: i64, from: i64) {
        if let Some(track) = self.tracks.get_mut(&id) {
            for (_, old) in track.kept.split_off(&from) {
                Self::recycle(&mut self.spare, old);
            }
        }
    }

    pub fn begin_reconcile(&mut self, id: i64, server_tick: i64) {
        let track = self.track(id);
        let before = track.last_reconciled.unwrap_or(-1);
        track.last_reconciled = Some(before.max(server_tick));
        self.reconciled_before = before;
    }

    /// Counts and returns why `server_tick` had nothing kept.
    pub fn note_no_prediction(&mut self, id: i64, server_tick: i64) -> Reason {
        let before = self.reconciled_before;
        let track = self.track(id);
        let why = if !track.was_predicting.unwrap_or(true) {
            Reason::Unpredicted
        } else if server_tick <= before {
            Reason::Repeat
        } else {
            match track.kept.first_key_value() {
                None => Reason::NoneKept,
                Some(_) if server_tick > track.last_predicted.unwrap_or(-1) => Reason::Ahead,
                Some((&oldest, _)) if server_tick <= oldest => Reason::Forgotten,
                Some(_) => Reason::Hole,
            }
        };
        match self.reasons.iter_mut().find(|(r, _)| *r == why) {
            Some((_, n)) => *n += 1,
            None => self.reasons.push((why, 1)),
        }
        why
    }

    /// The reasons counted, first seen first.
    pub fn reasons(&self) -> &[(Reason, i64)] {
        &self.reasons
    }

    /// The prediction matched: nothing to rewind.
    pub fn skip(&mut self, id: i64, server_tick: i64) {
        self.forget_through(id, server_tick);
        self.track(id).was_predicting = Some(true);
        self.counters.skipped += 1;
        self.counters.last_replay_ticks = 0;
    }

    /// The last tick a replay runs: never past the newest predicted one.
    pub fn replay_through(&self, id: i64, current_tick: i64) -> i64 {
        let last = self.tracks.get(&id).and_then(|t| t.last_predicted);
        current_tick.min(last.unwrap_or(current_tick))
    }

    /// Records whether the entity predicts now; returns whether it did at its last reconcile.
    pub fn note_predicting(&mut self, id: i64, predicting: bool) -> bool {
        if !predicting {
            self.counters.unpredicted += 1;
        }
        self.track(id)
            .was_predicting
            .replace(predicting)
            .unwrap_or(true)
    }

    /// Counts the correction from `before` to `after` and starts easing it out, or snaps.
    pub fn settle(
        &mut self,
        id: i64,
        before: [f32; 3],
        after: [f32; 3],
        from_prediction: bool,
        now_ms: i64,
        tuning: &Tuning,
    ) -> Settled {
        let error = length(sub(after, before));
        if !from_prediction {
            if error > tuning.epsilon {
                self.counters.unpredicted_moves += 1;
            }
        } else {
            self.counters.worst_error = max(self.counters.worst_error, error);
            if error > tuning.epsilon {
                self.counters.corrections += 1;
            }
        }
        let mut out = Settled {
            error,
            snapped: false,
        };
        // NaN starts nothing, as in the script.
        if error.is_nan() || error <= 0.0 {
            return out;
        }
        let limit = tuning.limit();
        if error > limit {
            self.counters.snaps += 1;
            self.counters.worst_snap = max(self.counters.worst_snap, error);
            self.track(id).correction = None;
            out.snapped = true;
            return out;
        }
        let left = self.visual_offset(id, now_ms);
        let moved = sub(before, after);
        let offset = [left[0] + moved[0], left[1] + moved[1], left[2] + moved[2]];
        let size = length(offset);
        self.track(id).correction = (size <= limit).then(|| Correction {
            offset,
            at_ms: now_ms,
            sec: tuning.ease_sec(size),
        });
        out
    }

    /// What is left of the correction at `now_ms`; a finished one is dropped.
    pub fn visual_offset(&mut self, id: i64, now_ms: i64) -> [f32; 3] {
        let Some(track) = self.tracks.get_mut(&id) else {
            return [0.0; 3];
        };
        let Some(correction) = track.correction else {
            return [0.0; 3];
        };
        let elapsed = (now_ms - correction.at_ms) as f64 / 1000.0;
        if correction.sec <= 0.0 || elapsed >= correction.sec {
            track.correction = None;
            return [0.0; 3];
        }
        let remaining = 1.0 - elapsed / correction.sec;
        let scale = (remaining * remaining) as f32;
        correction.offset.map(|v| v * scale)
    }

    pub fn has_correction(&self, id: i64) -> bool {
        self.tracks.get(&id).is_some_and(|t| t.correction.is_some())
    }

    pub fn pending(&self) -> usize {
        self.tracks
            .values()
            .filter(|t| t.correction.is_some())
            .count()
    }

    /// `GSNetPredictor.clear`: the newest predicted ticks and the counters stay.
    pub fn clear(&mut self) {
        for track in self.tracks.values_mut() {
            *track = Track {
                last_predicted: track.last_predicted,
                ..Track::default()
            };
        }
    }

    pub fn forget(&mut self, id: i64) {
        self.tracks.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TUNING: Tuning = Tuning {
        epsilon: 0.01,
        smooth_sec: 0.1,
        snap: 2.0,
        large_ease_sec: 0.4,
        large_snap: 5.0,
    };

    fn kept(p: &Predictor<i32>, id: i64) -> Vec<i64> {
        p.tracks[&id].kept.keys().copied().collect()
    }

    fn fill(p: &mut Predictor<i32>, ticks: std::ops::RangeInclusive<i64>, history: i64) {
        for t in ticks {
            p.note_predicted(1, t);
            let mut row = p.row(2);
            row[0] = Some(t as i32);
            p.keep(1, t, row, history);
        }
    }

    #[test]
    fn counts_jumped_and_repeated_ticks() {
        let mut p = Predictor::<i32>::default();
        for t in [5, 6, 9, 9, 4] {
            p.note_predicted(1, t);
        }
        assert_eq!(p.counters.ticks_jumped, 2);
        assert_eq!(p.counters.ticks_repredicted, 2);
        assert_eq!(p.replay_through(1, 20), 4);
        assert_eq!(p.replay_through(2, 20), 20);
    }

    #[test]
    fn history_bounds_what_is_kept() {
        let mut p = Predictor::default();
        fill(&mut p, 1..=10, 4);
        // The script drops t < tick - history once more than history are held.
        assert_eq!(kept(&p, 1), vec![6, 7, 8, 9, 10]);
        p.forget_through(1, 7);
        p.forget_from(1, 10);
        assert_eq!(kept(&p, 1), vec![8, 9]);
        // A reused row comes back empty.
        assert_eq!(p.row(3), vec![None, None, None]);
    }

    #[test]
    fn a_taken_tick_goes_back() {
        let mut p = Predictor::default();
        fill(&mut p, 1..=2, 9);
        let row = p.take_kept(1, 2).unwrap();
        assert_eq!(row[0], Some(2));
        p.put_back(1, 2, row);
        assert_eq!(kept(&p, 1), vec![1, 2]);
        let empty = p.row(2);
        p.keep(1, 3, empty, 9);
        assert!(p.take_kept(1, 3).is_none());
        assert!(p.take_kept(7, 3).is_none());
    }

    #[test]
    fn names_why_nothing_was_kept() {
        let mut p = Predictor::default();
        p.begin_reconcile(1, 3);
        assert_eq!(p.note_no_prediction(1, 3), Reason::NoneKept);
        fill(&mut p, 5..=6, 9);
        fill(&mut p, 8..=8, 9);
        assert_eq!(p.note_no_prediction(1, 9), Reason::Ahead);
        assert_eq!(p.note_no_prediction(1, 4), Reason::Forgotten);
        assert_eq!(p.note_no_prediction(1, 7), Reason::Hole);
        p.begin_reconcile(1, 3);
        assert_eq!(p.note_no_prediction(1, 3), Reason::Repeat);
        assert!(p.note_predicting(1, false));
        assert!(!p.note_predicting(1, true));
        p.note_predicting(1, false);
        assert_eq!(p.note_no_prediction(1, 3), Reason::Unpredicted);
        assert_eq!(p.reasons()[0], (Reason::NoneKept, 1));
        assert_eq!(p.counters.unpredicted, 2);
    }

    #[test]
    fn eases_a_correction_out() {
        let mut p = Predictor::<i32>::default();
        let s = p.settle(1, [1.0, 0.0, 0.0], [0.0; 3], true, 1000, &TUNING);
        assert_eq!((s.error, s.snapped), (1.0, false));
        assert_eq!(p.visual_offset(1, 1000), [1.0, 0.0, 0.0]);
        assert_eq!(p.visual_offset(1, 1050), [0.25, 0.0, 0.0]);
        assert_eq!(p.pending(), 1);
        // The next one adds to what is left.
        p.settle(1, [1.0, 0.0, 0.0], [0.0; 3], true, 1050, &TUNING);
        assert_eq!(p.visual_offset(1, 1050), [1.25, 0.0, 0.0]);
        assert_eq!(p.visual_offset(1, 1150), [0.0; 3]);
        assert!(!p.has_correction(1));
        assert_eq!(p.counters.corrections, 2);
    }

    #[test]
    fn a_large_one_eases_longer_and_a_larger_one_snaps() {
        let mut p = Predictor::<i32>::default();
        p.settle(1, [3.0, 0.0, 0.0], [0.0; 3], true, 0, &TUNING);
        assert_eq!(p.visual_offset(1, 200), [0.75, 0.0, 0.0]);
        let s = p.settle(1, [6.0, 0.0, 0.0], [0.0; 3], true, 200, &TUNING);
        assert!(s.snapped);
        assert!(!p.has_correction(1));
        assert_eq!(p.counters.snaps, 1);
        assert_eq!(p.counters.worst_snap, 6.0);
        // Two that fit alone but not together: dropped without counting a snap.
        p.settle(1, [4.0, 0.0, 0.0], [0.0; 3], true, 300, &TUNING);
        p.settle(1, [4.0, 0.0, 0.0], [0.0; 3], true, 300, &TUNING);
        assert!(!p.has_correction(1));
        assert_eq!(p.counters.snaps, 1);
    }

    #[test]
    fn a_move_out_of_no_prediction_is_counted_apart() {
        let mut p = Predictor::<i32>::default();
        p.settle(1, [1.0, 0.0, 0.0], [0.0; 3], false, 0, &TUNING);
        assert_eq!(p.counters.unpredicted_moves, 1);
        assert_eq!(p.counters.corrections, 0);
        assert_eq!(p.counters.worst_error, 0.0);
    }

    #[test]
    fn clear_keeps_the_newest_predicted_tick() {
        let mut p = Predictor::default();
        fill(&mut p, 1..=3, 9);
        p.settle(1, [1.0, 0.0, 0.0], [0.0; 3], true, 0, &TUNING);
        p.clear();
        assert!(kept(&p, 1).is_empty());
        assert_eq!(p.pending(), 0);
        assert_eq!(p.replay_through(1, 9), 3);
        p.forget(1);
        assert_eq!(p.replay_through(1, 9), 9);
    }
}
