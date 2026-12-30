//! Running totals of counter readings between two looks at them: gs-stats' `GSStatsTracker.record_later`. A total starts
//! from the value the script stored, and each reading is added in the order it came, so the sum has the script's bits.

/// The counter a reading adds to and the breakdown cells it also lands in, as key handles.
struct Kind {
    stat: usize,
    cells: Vec<usize>,
    limit: Limit,
}

/// What [`Tally::offer`] refuses, as `GSStatsDef` declares it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limit {
    /// The least and the most the session total may come to.
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Growth per minute; 0 is any.
    pub rate: f64,
    pub whole: bool,
    /// No reading below nothing.
    pub positive: bool,
}

/// What became of a reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Held,
    /// Not for here: the reading does not fit its stat's type, or a total has no start yet (see [`Tally::prime`]).
    Ask,
    OverRate,
    BelowMin,
    AboveMax,
}

impl Offer {
    /// The script's word for a refusal.
    pub fn why(self) -> &'static str {
        match self {
            Self::Held | Self::Ask => "",
            Self::OverRate => "over_rate",
            Self::BelowMin => "below_min",
            Self::AboveMax => "above_max",
        }
    }
}

/// How much of a counter's rate is unspent, and since when.
struct Bucket {
    stat: usize,
    tokens: f64,
    at: f64,
}

struct Total {
    key: usize,
    session: f64,
    delta: f64,
}

#[derive(Default)]
struct Player {
    live: bool,
    /// In the order first touched.
    totals: Vec<Total>,
    /// Key handle to its place in `totals`, plus one; 0 when not held.
    at: Vec<usize>,
    /// Counters read since the last [`Tally::fresh`], in the order first touched.
    fresh: Vec<usize>,
    buckets: Vec<Bucket>,
}

impl Player {
    fn place(&self, key: usize) -> Option<usize> {
        self.at.get(key).copied().unwrap_or(0).checked_sub(1)
    }

    fn add(&mut self, key: usize, value: f64) {
        if let Some(i) = self.place(key) {
            self.totals[i].session += value;
            self.totals[i].delta += value;
        }
    }

    /// Spends `value` of what `rate` a minute allows; the whole minute's is there at the start.
    fn spend(&mut self, stat: usize, value: f64, rate: f64, now: f64) -> bool {
        let i = match self.buckets.iter().position(|b| b.stat == stat) {
            Some(i) => i,
            None => {
                self.buckets.push(Bucket {
                    stat,
                    tokens: rate,
                    at: now,
                });
                self.buckets.len() - 1
            }
        };
        let bucket = &mut self.buckets[i];
        bucket.tokens = rate.min(bucket.tokens + (now - bucket.at) * rate / 60.0);
        bucket.at = now;
        if value > bucket.tokens {
            return false;
        }
        bucket.tokens -= value;
        true
    }
}

/// One changed counter: the player's slot, the counter's key handle and its session total.
pub type Fresh = (usize, usize, f64);
/// One held total: the key handle, the session value and the delta value.
pub type Held = (usize, f64, f64);

#[derive(Default)]
pub struct Tally {
    kinds: Vec<Kind>,
    players: Vec<Player>,
    /// Slots with something in `fresh`, in the order first touched.
    waiting: Vec<usize>,
}

impl Tally {
    /// The lowest free slot.
    pub fn add_player(&mut self) -> usize {
        let slot = match self.players.iter().position(|p| !p.live) {
            Some(slot) => slot,
            None => {
                self.players.push(Player::default());
                self.players.len() - 1
            }
        };
        self.players[slot].live = true;
        slot
    }

    pub fn remove_player(&mut self, slot: usize) {
        if let Some(p) = self.players.get_mut(slot) {
            *p = Player::default();
            self.waiting.retain(|&s| s != slot);
        }
    }

    pub fn add_kind(&mut self, stat: usize, cells: Vec<usize>) -> usize {
        self.kinds.push(Kind {
            stat,
            cells,
            limit: Limit::default(),
        });
        self.kinds.len() - 1
    }

    /// What a kind's readings must keep to. Kinds of one counter get the same.
    pub fn limit(&mut self, kind: usize, limit: Limit) {
        if let Some(k) = self.kinds.get_mut(kind) {
            k.limit = limit;
        }
    }

    /// Forgets every kind and total; the players keep their slots.
    pub fn reset(&mut self) {
        self.kinds.clear();
        self.waiting.clear();
        for p in &mut self.players {
            *p = Player {
                live: p.live,
                ..Player::default()
            };
        }
    }

    /// [`Tally::hold`] for a counter with limits, checked against the running total. `now` is in seconds and only asked
    /// when a rate needs it.
    pub fn offer(
        &mut self,
        slot: usize,
        kind: usize,
        value: f64,
        now: impl FnOnce() -> f64,
    ) -> Offer {
        let (Some(p), Some(k)) = (self.players.get_mut(slot), self.kinds.get(kind)) else {
            return Offer::Ask;
        };
        let Limit {
            min,
            max,
            rate,
            whole,
            positive,
        } = k.limit;
        if !p.live
            || !value.is_finite()
            || (whole && value != value.floor())
            || (positive && value < 0.0)
            || k.cells.iter().any(|&key| p.place(key).is_none())
        {
            return Offer::Ask;
        }
        let Some(i) = p.place(k.stat) else {
            return Offer::Ask;
        };
        let total = p.totals[i].session + value;
        if min.is_some_and(|min| total < min) {
            return Offer::BelowMin;
        }
        if max.is_some_and(|max| total > max) {
            return Offer::AboveMax;
        }
        if rate > 0.0 && value > 0.0 && !p.spend(k.stat, value, rate, now()) {
            return Offer::OverRate;
        }
        if self.hold(slot, kind, value) {
            Offer::Held
        } else {
            Offer::Ask
        }
    }

    /// Adds one reading. False, and nothing added, when a total it lands in has no start yet (see [`Tally::prime`]).
    pub fn hold(&mut self, slot: usize, kind: usize, value: f64) -> bool {
        let (Some(p), Some(k)) = (self.players.get_mut(slot), self.kinds.get(kind)) else {
            return false;
        };
        if !p.live || p.place(k.stat).is_none() || k.cells.iter().any(|&key| p.place(key).is_none())
        {
            return false;
        }
        p.add(k.stat, value);
        for &key in &k.cells {
            p.add(key, value);
        }
        if p.fresh.is_empty() {
            self.waiting.push(slot);
        }
        if !p.fresh.contains(&k.stat) {
            p.fresh.push(k.stat);
        }
        true
    }

    /// Gives the totals of `kind` their starting values, the counter's first and then each cell's. One already held
    /// keeps its running total.
    pub fn prime(&mut self, slot: usize, kind: usize, session: &[f64], delta: &[f64]) {
        let (Some(p), Some(k)) = (self.players.get_mut(slot), self.kinds.get(kind)) else {
            return;
        };
        let keys = std::iter::once(&k.stat).chain(&k.cells);
        for ((&key, &session), &delta) in keys.zip(session).zip(delta) {
            if p.place(key).is_some() {
                continue;
            }
            if p.at.len() <= key {
                p.at.resize(key + 1, 0);
            }
            p.totals.push(Total {
                key,
                session,
                delta,
            });
            p.at[key] = p.totals.len();
        }
    }

    pub fn holds(&self, slot: usize, key: usize) -> bool {
        self.players
            .get(slot)
            .is_some_and(|p| p.place(key).is_some())
    }

    /// How many players have a counter that changed since it was last taken.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    fn take(p: &mut Player, slot: usize, out: &mut Vec<Fresh>) {
        for key in std::mem::take(&mut p.fresh) {
            if let Some(i) = p.place(key) {
                out.push((slot, key, p.totals[i].session));
            }
        }
    }

    /// Takes every counter that changed since the last call, player by player.
    pub fn fresh(&mut self) -> Vec<Fresh> {
        let mut out = Vec::new();
        for slot in std::mem::take(&mut self.waiting) {
            Self::take(&mut self.players[slot], slot, &mut out);
        }
        out
    }

    /// [`Tally::fresh`] for one player.
    pub fn fresh_of(&mut self, slot: usize) -> Vec<Fresh> {
        let mut out = Vec::new();
        if let Some(p) = self.players.get_mut(slot) {
            Self::take(p, slot, &mut out);
            self.waiting.retain(|&s| s != slot);
        }
        out
    }

    /// Hands a player's totals back and forgets them, so whoever stores them may change them.
    pub fn settle(&mut self, slot: usize) -> Vec<Held> {
        let Some(p) = self.players.get_mut(slot) else {
            return Vec::new();
        };
        p.at.clear();
        p.fresh.clear();
        self.waiting.retain(|&s| s != slot);
        p.totals
            .drain(..)
            .map(|t| (t.key, t.session, t.delta))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> (Tally, usize, usize) {
        let mut t = Tally::default();
        let slot = t.add_player();
        let kind = t.add_kind(0, vec![1, 2]);
        (t, slot, kind)
    }

    #[test]
    fn a_reading_needs_its_starts() {
        let (mut t, p, k) = one();
        assert!(!t.hold(p, k, 1.0));
        assert_eq!(t.waiting(), 0);
        t.prime(p, k, &[10.0, 4.0, 0.0], &[1.0, 1.0, 0.0]);
        assert!(t.hold(p, k, 2.5));
        assert_eq!(t.waiting(), 1);
        assert_eq!(t.fresh(), vec![(p, 0, 12.5)]);
        assert_eq!(t.waiting(), 0);
        assert_eq!(
            t.settle(p),
            vec![(0, 12.5, 3.5), (1, 6.5, 3.5), (2, 2.5, 2.5)]
        );
        assert!(!t.hold(p, k, 1.0), "a settled total starts over");
    }

    #[test]
    fn an_offer_keeps_to_the_limits() {
        let (mut t, p, k) = one();
        t.limit(
            k,
            Limit {
                min: Some(0.0),
                max: Some(100.0),
                rate: 60.0,
                whole: true,
                positive: false,
            },
        );
        assert_eq!(t.offer(p, k, 1.0, || 0.0), Offer::Ask);
        t.prime(p, k, &[5.0, 0.0, 0.0], &[0.0; 3]);
        assert_eq!(t.offer(p, k, 0.5, || 0.0), Offer::Ask);
        assert_eq!(t.offer(p, k, f64::NAN, || 0.0), Offer::Ask);
        assert_eq!(t.offer(p, k, -6.0, || 0.0), Offer::BelowMin);
        assert_eq!(t.offer(p, k, 96.0, || 0.0), Offer::AboveMax);
        assert_eq!(t.offer(p, k, 50.0, || 0.0), Offer::Held);
        assert_eq!(t.offer(p, k, 11.0, || 0.0), Offer::OverRate);
        assert_eq!(t.offer(p, k, 11.0, || 1.0), Offer::Held);
        assert_eq!(t.offer(p, k, 1.0, || 1.0), Offer::OverRate);
        // The bucket outlives a settle.
        assert_eq!(t.settle(p)[0].1, 66.0);
        t.prime(p, k, &[66.0, 0.0, 0.0], &[0.0; 3]);
        assert_eq!(t.offer(p, k, 1.0, || 1.0), Offer::OverRate);
        assert_eq!(t.offer(p, k, 1.0, || 2.0), Offer::Held);
    }

    #[test]
    fn sums_run_in_the_order_they_came() {
        let (mut t, p, k) = one();
        t.prime(p, k, &[0.3, 0.0, 0.0], &[0.0; 3]);
        let mut want = 0.3_f64;
        for i in 0..5000 {
            let v = f64::from(i) * 0.1 + 0.7;
            want += v;
            assert!(t.hold(p, k, v));
            if i % 7 == 0 {
                let _ = t.fresh();
            }
        }
        assert_eq!(t.settle(p)[0].1.to_bits(), want.to_bits());
    }

    #[test]
    fn kinds_share_a_counter() {
        let (mut t, p, k) = one();
        let other = t.add_kind(0, vec![3]);
        t.prime(p, k, &[0.0; 3], &[0.0; 3]);
        assert!(t.hold(p, k, 1.0));
        assert!(!t.hold(p, other, 1.0));
        // The counter is running already: its stale start is ignored.
        t.prime(p, other, &[0.0, 5.0], &[0.0, 0.0]);
        assert!(t.hold(p, other, 1.0));
        assert_eq!(t.fresh_of(p), vec![(p, 0, 2.0)]);
        assert!(t.holds(p, 3) && !t.holds(p, 4));
        assert_eq!(t.settle(p)[3], (3, 6.0, 1.0));
    }

    #[test]
    fn a_slot_is_reused_empty() {
        let (mut t, p, k) = one();
        t.prime(p, k, &[0.0; 3], &[0.0; 3]);
        assert!(t.hold(p, k, 1.0));
        t.remove_player(p);
        assert_eq!((t.waiting(), t.fresh().len()), (0, 0));
        assert!(!t.hold(p, k, 1.0));
        assert_eq!(t.add_player(), p);
        assert!(!t.holds(p, 0));
        assert_eq!(t.add_player(), p + 1);
        t.reset();
        t.prime(p, k, &[0.0], &[0.0]);
        assert!(!t.hold(p, k, 1.0), "the kind is gone");
    }
}
