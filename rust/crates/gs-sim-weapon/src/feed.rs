//! The server's resident reloads: per player slot, what the weapon in hand holds and draws from while it reloads
//! (`GSWeaponArsenal`'s magazine and reserve), written as the reload's clock ends, and [`Feeds::finish`] for the tick its
//! clock ends: `_fill_script` of `gs_weapon_arsenal_reload.gd`.

/// A reloading weapon's rounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    pub magazine: i64,
    pub capacity: i64,
    /// Rounds left in the pool it draws from; not read when `endless`.
    pub reserve: i64,
    /// It draws from no pool, or from one that never runs down.
    pub endless: bool,
    pub per_round: bool,
    /// Ticks to the next round of a per-round reload.
    pub round_ticks: i64,
}

/// Number of values in a packed row: owner, revision, then [`Feed`]'s fields in order.
pub const LEN: usize = 8;

/// What a reload clock's end put in: the rounds taken (0: nothing to do, the reload stops), the magazine and the reserve
/// after them, and the tick of the next round, or -1 when the reload is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filled {
    pub took: i64,
    pub magazine: i64,
    pub reserve: i64,
    pub next: i64,
}

impl Feed {
    /// The reload clock ends on `tick`.
    pub fn finish(&mut self, tick: i64) -> Filled {
        let want = if self.per_round {
            1
        } else {
            self.capacity.saturating_sub(self.magazine)
        };
        let took = if self.endless {
            want
        } else {
            want.min(self.reserve)
        };
        if took <= 0 {
            return self.filled(0, -1);
        }
        self.magazine = self.magazine.saturating_add(took);
        if !self.endless {
            self.reserve -= took;
        }
        let more =
            self.per_round && self.magazine < self.capacity && (self.endless || self.reserve >= 1);
        self.filled(
            took,
            if more {
                tick.saturating_add(self.round_ticks)
            } else {
                -1
            },
        )
    }

    fn filled(&self, took: i64, next: i64) -> Filled {
        Filled {
            took,
            magazine: self.magazine,
            reserve: self.reserve,
            next,
        }
    }
}

/// Every reloading player's feed with whose it is and the revision it was written at, by the player table's slot.
#[derive(Debug, Default)]
pub struct Feeds {
    rows: Vec<Option<(i64, i64, Feed)>>,
}

impl Feeds {
    /// `row` as [`LEN`] says; false, with nothing written, when it is short.
    pub fn set(&mut self, slot: usize, row: &[i64]) -> bool {
        let &[
            owner,
            rev,
            magazine,
            capacity,
            reserve,
            endless,
            per_round,
            round_ticks,
            ..,
        ] = row
        else {
            return false;
        };
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, None);
        }
        let feed = Feed {
            magazine,
            capacity,
            reserve,
            endless: endless != 0,
            per_round: per_round != 0,
            round_ticks,
        };
        self.rows[slot] = Some((owner, rev, feed));
        true
    }

    /// The clock of `owner`'s reload ends on `tick`; `None`, with nothing done, unless its feed was written at `rev`. A
    /// feed answers once: the rounds it put in move the revision, so the next one is written again.
    pub fn finish(&mut self, slot: usize, owner: i64, rev: i64, tick: i64) -> Option<Filled> {
        let row = self.rows.get_mut(slot)?;
        let (_, _, mut feed) = row.take_if(|(o, r, _)| *o == owner && *r == rev)?;
        Some(feed.finish(tick))
    }

    pub fn clear(&mut self, slot: usize) {
        if let Some(row) = self.rows.get_mut(slot) {
            *row = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIFLE: Feed = Feed {
        magazine: 4,
        capacity: 30,
        reserve: 90,
        endless: false,
        per_round: false,
        round_ticks: 9,
    };

    fn filled(took: i64, magazine: i64, reserve: i64, next: i64) -> Filled {
        Filled {
            took,
            magazine,
            reserve,
            next,
        }
    }

    #[test]
    fn a_magazine_fills_from_what_the_reserve_has() {
        assert_eq!(RIFLE.clone().finish(5), filled(26, 30, 64, -1));
        let mut low = Feed {
            reserve: 7,
            ..RIFLE
        };
        assert_eq!(low.finish(5), filled(7, 11, 0, -1));
        assert_eq!(low.finish(6), filled(0, 11, 0, -1), "dry");
        let mut endless = Feed {
            reserve: 0,
            endless: true,
            ..RIFLE
        };
        assert_eq!(endless.finish(5), filled(26, 30, 0, -1));
        assert_eq!(endless.finish(5), filled(0, 30, 0, -1), "full");
        let mut over = Feed {
            magazine: 31,
            ..RIFLE
        };
        assert_eq!(over.finish(5), filled(0, 31, 90, -1), "overfull");
    }

    #[test]
    fn a_per_round_reload_goes_on_until_full_or_dry() {
        let shells = Feed {
            magazine: 6,
            capacity: 8,
            reserve: 2,
            per_round: true,
            ..RIFLE
        };
        let mut full = shells;
        assert_eq!(full.finish(10), filled(1, 7, 1, 19));
        assert_eq!(full.finish(19), filled(1, 8, 0, -1));
        let mut dry = Feed {
            magazine: 1,
            reserve: 1,
            ..shells
        };
        assert_eq!(dry.finish(10), filled(1, 2, 0, -1));
        assert_eq!(dry.finish(11), filled(0, 2, 0, -1));
    }

    #[test]
    fn a_feed_answers_its_owner_once_at_its_revision() {
        let mut feeds = Feeds::default();
        let row = [77, 3, 4, 30, 90, 0, 0, 9];
        assert!(!feeds.set(1, &row[..7]));
        assert_eq!(feeds.finish(1, 77, 3, 5), None);
        assert!(feeds.set(1, &row));
        assert_eq!(feeds.finish(1, 78, 3, 5), None, "another arsenal");
        assert_eq!(feeds.finish(1, 77, 4, 5), None, "it changed since");
        assert_eq!(feeds.finish(1, 77, 3, 5), Some(filled(26, 30, 64, -1)));
        assert_eq!(feeds.finish(1, 77, 3, 5), None, "answered");
        assert!(feeds.set(1, &row));
        feeds.clear(1);
        feeds.clear(9);
        assert_eq!(feeds.finish(1, 77, 3, 5), None);
    }
}
