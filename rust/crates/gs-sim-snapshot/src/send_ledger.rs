//! What gs-net's server keeps per peer between snapshots for its sends, bit for bit with the script:
//! the acknowledgements (`GSNetManager._acks`, `_acked_rings`, `_ack_wired`) and the counters of
//! `GSNetBudget.PeerBudget` with its one-second window. The accumulators are `net_core::BudgetStore`.

use crate::to_int;

/// The peer's build reads unchanged-entity runs (`FEATURE_UNCHANGED_RUNS`).
pub const COMPACT: i64 = 1;
/// The peer's build reads its input lead (`FEATURE_INPUT_LEAD`).
pub const LEADS: i64 = 2;

/// Counters in [`SendPeer::counters`].
pub const COUNTERS: usize = 8;
/// What `GSNetBudget.remaining` answers without a budget.
const UNLIMITED: i64 = 1 << 20;
/// `GSNetBudget._roll_window`'s window.
const WINDOW_MS: i64 = 1000;

/// A peer whose budget ran out or keeps up again (`GSNetBudget.begin_tick`'s log line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub starving: bool,
    pub starved: i64,
    pub bytes: i64,
    pub total: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SendPeer {
    pub acked: i64,
    /// Tick `t` at `t % len`, -1 empty.
    pub ring: Vec<i64>,
    /// It has acknowledged something, so an unconfirmed send is lost rather than assumed delivered.
    pub strict: bool,
    /// [`COMPACT`] and [`LEADS`].
    pub flags: i64,
    bytes: i64,
    packets: i64,
    window_ms: i64,
    bytes_per_sec: f64,
    packets_per_sec: f64,
    starved: i64,
    total_starved: i64,
    was_starving: bool,
}

impl SendPeer {
    /// `receive_ack` past its checks: `size` is the ring's size when the ack arrived.
    pub fn ack(&mut self, tick: i64, size: i64) {
        let Ok(size) = usize::try_from(size) else {
            return;
        };
        if size == 0 || tick < 0 {
            return;
        }
        self.strict = true;
        self.acked = self.acked.max(tick);
        if self.ring.len() != size {
            self.ring.clear();
            self.ring.resize(size, -1);
        }
        self.ring[tick as usize % size] = tick;
    }

    /// Bytes, packets, window start, bytes and packets a second, starved this tick, starved in all,
    /// was starving: what [`Self::set_counters`] takes.
    pub fn counters(&self) -> [f64; COUNTERS] {
        [
            self.bytes as f64,
            self.packets as f64,
            self.window_ms as f64,
            self.bytes_per_sec,
            self.packets_per_sec,
            self.starved as f64,
            self.total_starved as f64,
            f64::from(u8::from(self.was_starving)),
        ]
    }

    pub fn set_counters(&mut self, c: &[f64; COUNTERS]) {
        self.bytes = to_int(c[0]);
        self.packets = to_int(c[1]);
        self.window_ms = to_int(c[2]);
        self.bytes_per_sec = c[3];
        self.packets_per_sec = c[4];
        self.starved = to_int(c[5]);
        self.total_starved = to_int(c[6]);
        self.was_starving = c[7] != 0.0;
    }

    /// `begin_tick`.
    pub fn begin(&mut self) -> Option<Edge> {
        let starving = self.starved > 0;
        let edge = (starving != self.was_starving).then_some(Edge {
            starving,
            starved: self.starved,
            bytes: self.bytes,
            total: self.total_starved,
        });
        self.was_starving = starving;
        self.starved = 0;
        edge
    }

    /// `remaining`; the window rolls only when there is a budget, as in the script.
    pub fn remaining(&mut self, budget: i64, now_ms: i64) -> i64 {
        if budget <= 0 {
            return UNLIMITED;
        }
        self.roll(now_ms);
        (budget - self.bytes).max(0)
    }

    /// One build's outcome, then `note_packet` for each part sent. `spent` goes in before the first
    /// roll, so a window that ends here counts it.
    pub fn sent(
        &mut self,
        starved: i64,
        spent: i64,
        parts: impl Iterator<Item = usize>,
        now_ms: i64,
    ) {
        self.starved += starved;
        self.total_starved += starved;
        self.bytes += spent;
        for size in parts {
            self.roll(now_ms);
            self.packets += 1;
            self.bytes += size as i64;
        }
    }

    fn roll(&mut self, now_ms: i64) {
        let elapsed = now_ms - self.window_ms;
        if elapsed < WINDOW_MS {
            return;
        }
        let seconds = elapsed as f64 / 1000.0;
        self.bytes_per_sec = self.bytes as f64 / seconds;
        self.packets_per_sec = self.packets as f64 / seconds;
        self.bytes = 0;
        self.packets = 0;
        self.window_ms = now_ms;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acks_keep_the_newest_and_restart_a_resized_ring() {
        let mut p = SendPeer::default();
        p.ack(9, 4);
        p.ack(6, 4);
        assert_eq!((p.acked, p.strict), (9, true));
        assert_eq!(p.ring, [-1, 9, 6, -1]);
        p.ack(10, 3);
        assert_eq!(p.ring, [-1, 10, -1]);
        let kept = p.clone();
        p.ack(11, 0);
        p.ack(-1, 3);
        assert_eq!(p, kept);
    }

    #[test]
    fn replaying_acks_over_their_own_result_changes_nothing() {
        let mut p = SendPeer::default();
        let acks = [(3, 4), (7, 4), (5, 4), (8, 6), (9, 6)];
        acks.iter().for_each(|&(t, s)| p.ack(t, s));
        let once = p.clone();
        acks.iter().for_each(|&(t, s)| p.ack(t, s));
        assert_eq!(p, once);
    }

    #[test]
    fn the_window_rolls_where_the_script_rolls_it() {
        let mut p = SendPeer::default();
        p.set_counters(&[500.0, 4.0, 1000.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(p.remaining(800, 1999), 300);
        // Without a budget the spent bytes are counted into the window the first part closes.
        assert_eq!(p.remaining(0, 3000), 1 << 20);
        p.sent(0, 100, [60, 40].into_iter(), 3000);
        assert_eq!(
            p.counters(),
            [100.0, 2.0, 3000.0, 300.0, 2.0, 0.0, 0.0, 0.0]
        );
        // With one, the window has rolled before the build.
        p.set_counters(&[500.0, 4.0, 1000.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(p.remaining(800, 3000), 800);
        p.sent(0, 100, [60, 40].into_iter(), 3000);
        assert_eq!(
            p.counters(),
            [200.0, 2.0, 3000.0, 250.0, 2.0, 0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn starvation_reports_its_edges_only() {
        let mut p = SendPeer::default();
        assert_eq!(p.begin(), None);
        p.sent(3, 10, std::iter::empty(), 0);
        let edge = p.begin().expect("ran out");
        assert_eq!((edge.starving, edge.starved, edge.bytes), (true, 3, 10));
        p.sent(2, 0, std::iter::empty(), 0);
        assert_eq!(p.begin(), None);
        let edge = p.begin().expect("keeps up");
        assert_eq!((edge.starving, edge.total), (false, 5));
    }
}
