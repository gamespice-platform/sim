//! What one use leaves in a weapon and when it may be used again, and what the end of a switch's clock moves:
//! gs-weapon's `GSWeaponArsenalReload._spend` and the clocks of its `_advance_switch`, in whole numbers.

/// Where a use's rounds come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The use costs nothing, ever.
    Free,
    Magazine,
    /// The reserve, never less for it.
    Endless,
    Reserve,
}

impl Source {
    pub fn of(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::Free),
            1 => Some(Self::Magazine),
            2 => Some(Self::Endless),
            3 => Some(Self::Reserve),
            _ => None,
        }
    }
}

/// Numbers of a use's row.
pub const LEN: usize = 7;

/// One use on `tick`: the rounds in the magazine and the reserve before it, what it costs, what the next one will, and
/// the ticks to that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Use {
    pub tick: i64,
    pub source: Source,
    pub magazine: i64,
    pub reserve: i64,
    pub cost: i64,
    pub next_cost: i64,
    pub cadence: i64,
}

/// What a use leaves: both counts, the tick of the next use and whether it can be paid for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub magazine: i64,
    pub reserve: i64,
    pub next_use: i64,
    pub can_pay: bool,
}

impl Use {
    pub fn read(row: &[i64]) -> Option<Self> {
        let &[tick, source, magazine, reserve, cost, next_cost, cadence] = row else {
            return None;
        };
        Some(Self {
            tick,
            source: Source::of(source)?,
            magazine,
            reserve,
            cost,
            next_cost,
            cadence,
        })
    }

    pub fn spend(&self) -> Left {
        let (mut magazine, mut reserve) = (self.magazine, self.reserve);
        if self.cost > 0 {
            match self.source {
                Source::Magazine => magazine = magazine.saturating_sub(self.cost).max(0),
                Source::Reserve => reserve -= self.cost.min(reserve),
                Source::Free | Source::Endless => {}
            }
        }
        Left {
            magazine,
            reserve,
            next_use: self.tick.saturating_add(self.cadence.max(1)),
            can_pay: match self.source {
                Source::Free | Source::Endless => true,
                Source::Magazine => magazine >= self.next_cost,
                Source::Reserve => reserve >= self.next_cost,
            },
        }
    }
}

/// The clocks after a switch's clock ends on `tick`: the tick it is next due (-1: the switch is over) and the tick of
/// the next use. `deploy` is the ticks the new weapon takes to come up (0 with empty hands), `None` when it is up now.
pub fn switched(tick: i64, deploy: Option<i64>, held: bool, next_use: i64) -> (i64, i64) {
    match deploy {
        Some(ticks) => (tick.saturating_add(ticks), next_use),
        None if held => (-1, next_use.max(tick)),
        None => (-1, next_use),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(source: i64, magazine: i64, reserve: i64, cost: i64) -> Left {
        Use::read(&[100, source, magazine, reserve, cost, 2, 6])
            .expect("a whole row")
            .spend()
    }

    #[test]
    fn a_magazine_pays_and_never_goes_under_nothing() {
        let l = left(1, 5, 90, 2);
        assert_eq!((l.magazine, l.reserve, l.next_use), (3, 90, 106));
        assert!(l.can_pay);
        let l = left(1, 3, 90, 2);
        assert!(l.magazine == 1 && !l.can_pay, "one round pays for no pair");
        assert_eq!(left(1, 1, 90, 4).magazine, 0);
    }

    #[test]
    fn a_reserve_pays_what_it_has() {
        let l = left(3, 0, 5, 2);
        assert!(l.reserve == 3 && l.can_pay);
        let l = left(3, 0, 1, 2);
        assert!(l.reserve == 0 && !l.can_pay);
        assert_eq!(left(2, 0, 1, 2).reserve, 1);
        assert!(left(2, 0, 0, 2).can_pay && left(0, 0, 0, 2).can_pay);
    }

    #[test]
    fn a_free_use_keeps_the_rounds_and_waits_a_tick() {
        assert_eq!(left(1, 5, 9, 0).magazine, 5);
        assert_eq!(left(3, 5, 9, -3).reserve, 9);
        let quick = Use::read(&[100, 1, 5, 9, 1, 1, 0]).expect("a whole row");
        assert_eq!(quick.spend().next_use, 101);
    }

    #[test]
    fn a_short_or_strange_row_answers_nothing() {
        assert_eq!(Use::read(&[100, 1, 5, 9, 1, 1]), None);
        assert_eq!(Use::read(&[100, 4, 5, 9, 1, 1, 6]), None);
    }

    #[test]
    fn a_switch_lowers_then_raises() {
        assert_eq!(switched(50, Some(12), true, 70), (62, 70));
        assert_eq!(switched(62, None, true, 40), (-1, 62));
        assert_eq!(switched(62, None, true, 70), (-1, 70));
        assert_eq!(switched(62, None, false, 40), (-1, 40));
    }
}
