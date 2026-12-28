//! Whether a carrier's weapon presentation has anything new to say this tick: fc-weapons' `AwWeaponRig` tells its view
//! and world models the same resting numbers every tick (no deploy, no reload, no charge, the same magazine). [`Show`]
//! keeps what was told last, read off the arsenal's packed lane row, and says when telling it again would change nothing.

use crate::lanes::{CHARGE_STARTED, CURRENT, LEN, RELOADING, SWITCH_DONE};

/// Quiet ticks in a row before everything is told once more: a model that lost its state by itself (built late, a
/// person's carry found late) or an overridden getter is put right within this many ticks.
pub const LEASE: u32 = 16;

/// What the models were last told, for one carrier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Show {
    /// The slot in hand, the arsenal revision and whether the trigger is down; `None`: tell everything.
    told: Option<(i64, i64, bool)>,
    left: u32,
}

impl Show {
    /// True when this tick's telling may be skipped. `busy` is the caller's own motion (a switch or charge it is still
    /// timing, a spinning barrel, a model that was reset). The first tick after any motion is told, so the models
    /// always get the resting numbers once.
    pub fn quiet(&mut self, row: &[i64], revision: i64, trigger: bool, busy: bool) -> bool {
        let moving = busy
            || row.len() < LEN
            || row[SWITCH_DONE] >= 0
            || row[RELOADING] != 0
            || row[CHARGE_STARTED] >= 0;
        if moving {
            self.told = None;
            return false;
        }
        let now = Some((row[CURRENT], revision, trigger));
        if self.told == now && self.left > 0 {
            self.left -= 1;
            return true;
        }
        self.told = now;
        self.left = LEASE;
        false
    }

    /// Whether the last tick told was one at rest.
    #[must_use]
    pub fn resting(&self) -> bool {
        self.told.is_some()
    }

    /// The next tick tells everything.
    pub fn forget(&mut self) {
        self.told = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> [i64; 16] {
        [1, 0, 2, -1, 0, 0, -1, -1, 0, 1, 5, 1, 0, 0, 1, -1]
    }

    #[test]
    fn tells_once_then_rests_for_the_lease() {
        let mut s = Show::default();
        assert!(!s.quiet(&row(), 5, false, false));
        for _ in 0..LEASE {
            assert!(s.quiet(&row(), 5, false, false));
        }
        assert!(!s.quiet(&row(), 5, false, false));
        assert!(s.quiet(&row(), 5, false, false));
    }

    #[test]
    fn a_change_is_told() {
        let mut s = Show::default();
        s.quiet(&row(), 5, false, false);
        assert!(!s.quiet(&row(), 6, false, false), "revision");
        assert!(!s.quiet(&row(), 6, true, false), "trigger");
        let mut other = row();
        other[CURRENT] = 3;
        assert!(!s.quiet(&other, 6, true, false), "slot");
        assert!(s.quiet(&other, 6, true, false));
        s.forget();
        assert!(!s.quiet(&other, 6, true, false), "forgotten");
    }

    #[test]
    fn motion_is_told_every_tick_and_once_after() {
        for (column, value) in [(SWITCH_DONE, 40), (RELOADING, 1), (CHARGE_STARTED, 7)] {
            let mut s = Show::default();
            s.quiet(&row(), 5, false, false);
            let mut moving = row();
            moving[column] = value;
            assert!(!s.quiet(&moving, 5, false, false));
            assert!(!s.quiet(&moving, 5, false, false));
            assert!(!s.quiet(&row(), 5, false, false), "the resting numbers");
            assert!(s.quiet(&row(), 5, false, false));
        }
        let mut s = Show::default();
        s.quiet(&row(), 5, false, false);
        assert!(!s.quiet(&row(), 5, false, true));
        assert!(!s.quiet(&row(), 5, false, false));
    }

    #[test]
    fn a_short_row_is_never_quiet() {
        let mut s = Show::default();
        assert!(!s.quiet(&[], 5, false, false));
        assert!(!s.quiet(&[], 5, false, false));
    }
}
