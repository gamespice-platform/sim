//! gs-spawn's mover watch (`GSSpawnWatch`) on resident rows: who is stuck, off the navigation,
//! fallen out, cut off or lost. The script class is the specification; the verdicts, their order and
//! their numbers are its own.
//!
//! A tick has two halves. [`Watch::open`] takes the living ids, moves the clock and says which rows
//! are due; which are due hangs on clocks and order alone, so a mover's place and whether it is going
//! anywhere are asked for only when it is sampled. [`Watch::judge`] takes those and gives the verdicts.

use std::collections::{HashMap, HashSet};

/// Stuck spots remembered, `GSSpawnWatch.SPOTS_KEPT`.
const SPOTS_KEPT: usize = 64;

/// `GSSpawnVerdict.Category`, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    FellOut,
    Stuck,
    OffNav,
    Unreachable,
    Far,
}

/// `GSSpawnCullRules`, what the watch reads of it.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub enabled: bool,
    pub sample_sec: f64,
    pub max_per_tick: i64,
    pub kill_y: f64,
    pub stuck_radius: f64,
    pub stuck_sec: f64,
    pub probe_sec: f64,
    pub off_nav_sec: f64,
    pub unreachable_sec: f64,
    pub far_distance: f64,
    pub far_sec: f64,
}

/// What a wanted row's mover is doing now. The probes are `None` when nobody was asked.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub at: [f32; 3],
    pub kind: u8,
    pub has_goal: bool,
    pub off_nav: Option<bool>,
    pub blocked: Option<bool>,
}

/// One verdict: the wanted row it is about, what, and for how long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    pub row: usize,
    pub category: Category,
    pub seconds: f64,
}

/// Seconds with a goal, seconds stuck and the longest stretch of one kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KindStats {
    pub kind: u8,
    pub goal_sec: f64,
    pub stuck_sec: f64,
    pub longest: f64,
}

#[derive(Clone, Debug)]
struct Track {
    id: i64,
    /// The tick this mover was last named in.
    stamp: u64,
    /// Not placed yet: its first [`Seen`] sets the anchor.
    fresh: bool,
    anchor: [f32; 3],
    anchor_time: f64,
    last_sample: f64,
    last_probe: f64,
    off_nav_since: f64,
    unreachable_since: f64,
    far_since: f64,
}

#[derive(Default)]
pub struct Watch {
    now: f64,
    stamp: u64,
    rows: Vec<Track>,
    index: HashMap<i64, usize>,
    /// The ids of the last tick, in the order they were named.
    named: Vec<i64>,
    gone: Vec<i64>,
    cursor: usize,
    /// Rows asked for by the last [`Watch::open`]: `due` first, then the newcomers not due.
    wanted: Vec<usize>,
    due: usize,
    /// `due` of the last open, still read after judge has cleared it.
    visited: usize,
    kinds: Vec<KindStats>,
    spots: Vec<([f32; 3], i64)>,
    ever_stuck: HashSet<i64>,
}

impl Watch {
    pub fn now(&self) -> f64 {
        self.now
    }

    pub fn tracked(&self) -> usize {
        self.rows.len()
    }

    /// The ids the last [`Watch::open`] no longer found.
    pub fn gone(&self) -> &[i64] {
        &self.gone
    }

    /// How many of the wanted rows are due; the rest are newcomers that only need a place.
    #[allow(clippy::misnamed_getters)]
    pub fn due(&self) -> usize {
        self.visited
    }

    pub fn kinds(&self) -> &[KindStats] {
        &self.kinds
    }

    /// Stuck spots snapped to 4 m with their counts, in the order first seen.
    pub fn spots(&self) -> &[([f32; 3], i64)] {
        &self.spots
    }

    pub fn ever_stuck(&self) -> usize {
        self.ever_stuck.len()
    }

    /// The first half of a tick: `ids` are every living mover. Returns the ids whose [`Seen`]
    /// [`Watch::judge`] needs, in its order.
    pub fn open(&mut self, ids: &[i64], delta: f64, rules: &Rules) -> Vec<i64> {
        self.stamp += 1;
        self.wanted.clear();
        self.gone.clear();
        self.due = 0;
        let before = std::mem::take(&mut self.named);

        for &id in ids {
            let row = *self.index.entry(id).or_insert_with(|| {
                self.rows.push(Track {
                    id,
                    stamp: 0,
                    fresh: true,
                    anchor: [0.0; 3],
                    anchor_time: self.now,
                    last_sample: self.now,
                    last_probe: -1e9,
                    off_nav_since: -1.0,
                    unreachable_since: -1.0,
                    far_since: -1.0,
                });
                self.rows.len() - 1
            });
            if self.rows[row].stamp != self.stamp {
                self.rows[row].stamp = self.stamp;
                self.named.push(id);
            }
        }

        for id in before {
            if self.rows[self.index[&id]].stamp != self.stamp {
                self.forget(id);
                self.gone.push(id);
            }
        }

        self.now += delta;

        if rules.enabled && !self.rows.is_empty() {
            self.pick_due(delta, rules);
        }

        self.due = self.wanted.len();
        self.visited = self.due;
        // Every newcomer is among the last rows pushed, but forgetting swaps rows about.
        for (row, track) in self.rows.iter().enumerate() {
            if track.fresh && !self.wanted[..self.due].contains(&row) {
                self.wanted.push(row);
            }
        }

        self.wanted.iter().map(|&row| self.rows[row].id).collect()
    }

    fn pick_due(&mut self, delta: f64, rules: &Rules) {
        let size = self.rows.len();
        let share = (size as f64 * delta / rules.sample_sec).ceil() as i64;
        let mut quota = share.saturating_add(1);
        if rules.max_per_tick > 0 {
            quota = quota.min(rules.max_per_tick);
        }

        for _ in 0..quota.clamp(0, size as i64) {
            if self.cursor >= size {
                self.cursor = 0;
            }
            if self.now - self.rows[self.cursor].last_sample >= rules.sample_sec - 0.0001 {
                self.wanted.push(self.cursor);
            }
            self.cursor += 1;
        }
    }

    fn forget(&mut self, id: i64) {
        if let Some(row) = self.index.remove(&id) {
            self.rows.swap_remove(row);
            if let Some(moved) = self.rows.get(row) {
                self.index.insert(moved.id, row);
            }
        }
    }

    /// Whether each due row's navigation and path are to be probed this time.
    pub fn probing(&self, rules: &Rules) -> Vec<bool> {
        self.wanted[..self.due]
            .iter()
            .map(|&row| self.now - self.rows[row].last_probe >= rules.probe_sec)
            .collect()
    }

    /// The second half: `seen` has one entry per id [`Watch::open`] returned. Nothing is judged
    /// when it has not.
    pub fn judge(&mut self, seen: &[Seen], players: &[[f32; 3]], rules: &Rules) -> Vec<Verdict> {
        let mut out = Vec::new();
        if seen.len() != self.wanted.len() {
            return out;
        }

        let wanted = std::mem::take(&mut self.wanted);
        for (i, (&row, s)) in wanted.iter().zip(seen).enumerate() {
            let track = &mut self.rows[row];
            if track.fresh {
                track.fresh = false;
                track.anchor = s.at;
            }
            if i < self.due {
                self.sample(row, i, s, players, rules, &mut out);
            }
        }
        self.due = 0;
        out
    }

    fn sample(
        &mut self,
        row: usize,
        i: usize,
        s: &Seen,
        players: &[[f32; 3]],
        rules: &Rules,
        out: &mut Vec<Verdict>,
    ) {
        let now = self.now;
        let track = &mut self.rows[row];
        let dt = now - track.last_sample;
        track.last_sample = now;
        let mut say = |category, seconds| {
            out.push(Verdict {
                row: i,
                category,
                seconds,
            })
        };

        if !s.at.iter().all(|v| v.is_finite()) || f64::from(s.at[1]) < rules.kill_y {
            say(Category::FellOut, 0.0);
            return;
        }

        let k = match self.kinds.iter().position(|k| k.kind == s.kind) {
            Some(k) => k,
            None => {
                self.kinds.push(KindStats {
                    kind: s.kind,
                    goal_sec: 0.0,
                    stuck_sec: 0.0,
                    longest: 0.0,
                });
                self.kinds.len() - 1
            }
        };
        let k = &mut self.kinds[k];

        if s.has_goal {
            k.goal_sec += dt;
        }

        if !s.has_goal || f64::from(gap2(s.at, track.anchor).sqrt()) > rules.stuck_radius {
            track.anchor = s.at;
            track.anchor_time = now;
        } else {
            let held = now - track.anchor_time;
            if held >= rules.stuck_sec {
                k.stuck_sec += dt;
                k.longest = k.longest.max(held);
                self.ever_stuck.insert(track.id);
                note_spot(&mut self.spots, s.at);
                say(Category::Stuck, held);
            }
        }

        if now - track.last_probe >= rules.probe_sec {
            track.last_probe = now;
            if let Some(off) = s.off_nav {
                track.off_nav_since = since(track.off_nav_since, off, now);
            }
            if let Some(blocked) = s.blocked {
                track.unreachable_since = since(track.unreachable_since, blocked, now);
            }
        }

        if track.off_nav_since >= 0.0 && now - track.off_nav_since >= rules.off_nav_sec {
            say(Category::OffNav, now - track.off_nav_since);
        }
        if track.unreachable_since >= 0.0 && now - track.unreachable_since >= rules.unreachable_sec
        {
            say(Category::Unreachable, now - track.unreachable_since);
        }

        let far2 = rules.far_distance * rules.far_distance;
        let lost =
            !players.is_empty() && !players.iter().any(|&p| f64::from(gap2(s.at, p)) <= far2);
        track.far_since = since(track.far_since, lost, now);
        if track.far_since >= 0.0 && now - track.far_since >= rules.far_sec {
            say(Category::Far, now - track.far_since);
        }
    }
}

fn since(since: f64, bad: bool, now: f64) -> f64 {
    match (bad, since < 0.0) {
        (false, _) => -1.0,
        (true, true) => now,
        (true, false) => since,
    }
}

/// `Vector3.distance_squared_to`, in the engine's order.
fn gap2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y, z) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    x * x + y * y + z * z
}

fn note_spot(spots: &mut Vec<([f32; 3], i64)>, at: [f32; 3]) {
    let snap = |v: f32| ((f64::from(v) / 4.0 + 0.5).floor() * 4.0) as f32;
    let cell = [snap(at[0]), 0.0, snap(at[2])];
    if let Some(spot) = spots.iter_mut().find(|s| s.0 == cell) {
        spot.1 += 1;
    } else if spots.len() < SPOTS_KEPT {
        spots.push((cell, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        enabled: true,
        sample_sec: 0.5,
        max_per_tick: 0,
        kill_y: -30.0,
        stuck_radius: 0.75,
        stuck_sec: 4.0,
        probe_sec: 2.0,
        off_nav_sec: 3.0,
        unreachable_sec: 3.0,
        far_distance: 30.0,
        far_sec: 5.0,
    };

    fn seen(at: [f32; 3]) -> Seen {
        Seen {
            at,
            kind: 0,
            has_goal: true,
            off_nav: None,
            blocked: None,
        }
    }

    /// Runs `ticks` of 1/60 s with every mover at `at`, and returns the verdicts with their ids.
    fn run(
        w: &mut Watch,
        ids: &[i64],
        ticks: usize,
        s: Seen,
        players: &[[f32; 3]],
    ) -> Vec<(i64, Category, f64)> {
        let mut out = Vec::new();
        for _ in 0..ticks {
            let want = w.open(ids, 1.0 / 60.0, &RULES);
            let rows = vec![s; want.len()];
            for v in w.judge(&rows, players, &RULES) {
                out.push((want[v.row], v.category, v.seconds));
            }
        }
        out
    }

    #[test]
    fn a_standing_walker_is_stuck_after_its_seconds() {
        let mut w = Watch::default();
        let got = run(&mut w, &[7], 60 * 5, seen([9.0, 0.0, -3.0]), &[]);
        assert!(!got.is_empty());
        assert!(
            got.iter()
                .all(|v| v.0 == 7 && v.1 == Category::Stuck && v.2 >= 4.0)
        );
        assert_eq!(w.ever_stuck(), 1);
        assert_eq!(w.spots(), &[([8.0, 0.0, -4.0], got.len() as i64)]);
    }

    #[test]
    fn a_mover_with_nowhere_to_go_is_not_stuck() {
        let mut w = Watch::default();
        let idle = Seen {
            has_goal: false,
            ..seen([0.0; 3])
        };
        assert!(run(&mut w, &[1, 2], 600, idle, &[]).is_empty());
        assert_eq!(w.kinds()[0].goal_sec, 0.0);
    }

    #[test]
    fn the_first_place_is_the_anchor() {
        let mut w = Watch::default();
        assert_eq!(w.open(&[4], 1.0 / 60.0, &RULES), vec![4]);
        assert_eq!(w.due(), 0);
        assert!(w.judge(&[seen([5.0, 0.0, 0.0])], &[], &RULES).is_empty());
        assert_eq!(w.rows[0].anchor, [5.0, 0.0, 0.0]);
        assert!(w.open(&[4], 1.0 / 60.0, &RULES).is_empty());
    }

    #[test]
    fn a_share_is_asked_for_each_tick_and_everyone_in_turn() {
        let mut w = Watch::default();
        let ids: Vec<i64> = (0..120).collect();
        run(&mut w, &ids, 60, seen([0.0; 3]), &[]);
        let mut asked = HashSet::new();
        // A lap is 24 ticks and a row is due after 30, so everyone is asked for within two laps.
        for _ in 0..48 {
            let want = w.open(&ids, 1.0 / 60.0, &RULES);
            assert!(want.len() <= 5);
            asked.extend(want.iter().copied());
            w.judge(&vec![seen([0.0; 3]); want.len()], &[], &RULES);
        }
        assert_eq!(asked.len(), 120);
    }

    #[test]
    fn the_missing_are_forgotten_and_the_rest_keep_their_rows() {
        let mut w = Watch::default();
        run(&mut w, &[1, 2, 3], 10, seen([0.0; 3]), &[]);
        w.open(&[2, 3, 9], 1.0 / 60.0, &RULES);
        assert_eq!(w.gone(), &[1]);
        assert_eq!(w.tracked(), 3);
        for (id, &row) in &w.index {
            assert_eq!(w.rows[row].id, *id);
        }
    }

    #[test]
    fn fallen_far_and_probed() {
        let mut w = Watch::default();
        let got = run(&mut w, &[1], 60, seen([0.0, -31.0, 0.0]), &[]);
        assert!(got.iter().all(|v| v.1 == Category::FellOut) && !got.is_empty());
        assert!(w.kinds().is_empty());

        let mut w = Watch::default();
        let away = Seen {
            has_goal: false,
            off_nav: Some(true),
            blocked: Some(false),
            ..seen([100.0, 0.0, 0.0])
        };
        let got = run(&mut w, &[1], 60 * 8, away, &[[0.0; 3]]);
        assert!(got.iter().any(|v| v.1 == Category::Far));
        assert!(got.iter().any(|v| v.1 == Category::OffNav));
        assert!(!got.iter().any(|v| v.1 == Category::Unreachable));
    }

    #[test]
    fn a_short_answer_judges_nothing() {
        let mut w = Watch::default();
        w.open(&[1, 2], 1.0, &RULES);
        assert!(w.judge(&[seen([0.0; 3])], &[], &RULES).is_empty());
    }
}
