//! The idle spread states lent to the player table: while a carrier stands idle, its weapon's [`State`] lives here with
//! the tuning and frame it ticks under, so an idle tick touches no script object. The script takes the state back
//! before anything else reads or writes it.

use crate::{Frame, Posture, State, Tuning, rest, rests, tick};

/// One weapon's lent state and everything its idle tick reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loan {
    pub tuning: Tuning,
    pub frame: Frame,
    pub state: State,
    /// A settled carrier may skip the tick ([`rests`]).
    pub rest_ok: bool,
    /// Ticks a second, for the flinch window.
    pub rate: i64,
    /// The last cone a tick computed; `None` when every tick rested.
    pub shown: Option<f64>,
    /// The last tick rested, so [`Self::shown`] is behind the state.
    pub rested: bool,
    /// Idle ticks run since it was lent: what a held trigger's count moved by.
    pub ran: i64,
    /// Which lending this is: a taker with another number gets nothing.
    pub serial: i64,
}

impl Loan {
    /// One idle tick, as `GSSimWeaponSpread.idle` runs it with rest = `rest_ok` and `still`.
    pub fn idle(&mut self, posture: &Posture, still: bool) {
        self.ran += 1;
        self.rested = still && self.rest_ok && rests(&self.tuning, &self.frame, &self.state);
        if self.rested {
            rest(&mut self.state);
        } else {
            self.shown = tick(&self.tuning, Some(posture), &self.frame, &mut self.state).shown;
        }
    }
}

/// The loans by player slot.
#[derive(Debug, Default)]
pub struct Loans {
    rows: Vec<Option<Loan>>,
    serial: i64,
}

impl Loans {
    /// Holds `loan` for `slot` (over an earlier one) and returns its serial, 1 or more.
    pub fn lend(&mut self, slot: usize, loan: Loan) -> i64 {
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, None);
        }
        self.serial += 1;
        self.rows[slot] = Some(Loan {
            serial: self.serial,
            ..loan
        });
        self.serial
    }

    pub fn get_mut(&mut self, slot: usize) -> Option<&mut Loan> {
        self.rows.get_mut(slot)?.as_mut()
    }

    /// Whether `slot`'s state is lent.
    pub fn held(&self, slot: usize) -> bool {
        self.rows.get(slot).is_some_and(Option::is_some)
    }

    /// Ends loan `serial` of `slot`; `None` when it is not the one held.
    pub fn take(&mut self, slot: usize, serial: i64) -> Option<Loan> {
        self.rows
            .get_mut(slot)?
            .take_if(|loan| loan.serial == serial)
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

    fn loan() -> Loan {
        let tuning = Tuning {
            spread: 1.0,
            bloom: 0.5,
            bloom_recovery: 0.25,
            ..Tuning::default()
        };
        let state = State {
            since: Some(3),
            bloom: Some(0.5),
            ..State::default()
        };
        Loan {
            tuning,
            state,
            rest_ok: true,
            rate: 66,
            ..Loan::default()
        }
    }

    #[test]
    fn ticks_as_the_plain_calls_do() {
        let mut lent = loan();
        let (t, f, mut s) = (lent.tuning, lent.frame, lent.state);
        for _ in 0..5 {
            lent.idle(&Posture::SETTLED, true);
            if rests(&t, &f, &s) {
                rest(&mut s);
                assert!(lent.rested);
            } else {
                assert_eq!(
                    lent.shown,
                    tick(&t, Some(&Posture::SETTLED), &f, &mut s).shown
                );
                assert!(!lent.rested);
            }
            assert_eq!(lent.state, s);
        }
        assert!(lent.rested && lent.shown.is_some());
        assert_eq!(lent.ran, 5);
        lent.idle(&Posture::SETTLED, false);
        assert!(!lent.rested);
    }

    #[test]
    fn only_the_lender_takes_it_back() {
        let mut loans = Loans::default();
        let first = loans.lend(2, loan());
        let second = loans.lend(2, loan());
        assert!(loans.held(2) && !loans.held(1) && !loans.held(9));
        assert_eq!(loans.take(2, first), None);
        assert_eq!(loans.take(2, second).map(|l| l.serial), Some(second));
        assert_eq!(loans.take(2, second), None);
        assert!(!loans.held(2));
        let third = loans.lend(0, loan());
        loans.clear(0);
        assert_eq!(loans.take(0, third), None);
        assert!(loans.get_mut(9).is_none());
    }
}
