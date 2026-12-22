//! The server's resident weapon rows: per player slot, the arsenal's packed lane row ([`crate::lanes`]) and the command
//! in force, both written when they change. [`Hands::lane`] answers a tick's lane question from them alone.

use crate::lanes::{self, Ask, LEN, Rules, SLOT_REV, WAIT_UNTIL};

/// The stored row: the required columns and the optional due tick.
const STORED: usize = WAIT_UNTIL + 1;

/// One player's row; the default is one never written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Hand {
    row: Option<[i64; STORED]>,
    buttons: i64,
    slot: i64,
    prev_buttons: i64,
    cool_ok: bool,
}

/// Every player's row, by the player table's slot.
#[derive(Debug, Default)]
pub struct Hands {
    pub rules: Option<Rules>,
    rows: Vec<Hand>,
}

impl Hands {
    fn at(&mut self, slot: usize) -> &mut Hand {
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, Hand::default());
        }
        &mut self.rows[slot]
    }

    /// The arsenal's lane row, its slot columns read at the revision it carries; false for a short one.
    pub fn set_row(&mut self, slot: usize, row: &[i64]) -> bool {
        if row.len() < LEN {
            return false;
        }
        let mut stored = [-1; STORED];
        let n = row.len().min(STORED);
        stored[..n].copy_from_slice(&row[..n]);
        self.at(slot).row = Some(stored);
        true
    }

    /// The command the next weapon tick runs and the buttons of the one before (-1: none).
    pub fn set_command(
        &mut self,
        slot: usize,
        buttons: i64,
        wanted: i64,
        prev: i64,
        cool_ok: bool,
    ) {
        let hand = self.at(slot);
        hand.buttons = buttons;
        hand.slot = wanted;
        hand.prev_buttons = prev;
        hand.cool_ok = cool_ok;
    }

    /// Forgets a player: the slot answers [`lanes::SCRIPT`] until its row is written again.
    pub fn clear(&mut self, slot: usize) {
        if let Some(hand) = self.rows.get_mut(slot) {
            *hand = Hand::default();
        }
    }

    /// [`lanes::lane`] of a player on `tick`, sprinting left to the caller (it only turns a
    /// [`lanes::COOL`] down); [`lanes::SCRIPT`] with no row or no rules.
    pub fn lane(&self, slot: usize, tick: i64) -> i64 {
        let (Some(rules), Some(hand)) = (&self.rules, self.rows.get(slot)) else {
            return lanes::SCRIPT;
        };
        let Some(row) = &hand.row else {
            return lanes::SCRIPT;
        };
        let ask = Ask {
            revision: row[SLOT_REV],
            buttons: hand.buttons,
            slot: hand.slot,
            prev_buttons: hand.prev_buttons,
            tick,
            sprinting: false,
            blocks_fire: false,
            cool_ok: hand.cool_ok,
        };
        lanes::lane(rules, row, &ask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lanes::{COOL, IDLE, NONE, SCRIPT};

    const ROW: [i64; LEN] = [1, 0, 1, -1, 0, 0, -1, -1, 100, 1, 7, 1, 1, 0, 1];

    #[test]
    fn a_row_answers_until_it_is_cleared() {
        let mut hands = Hands::default();
        assert!(hands.set_row(2, &ROW));
        assert_eq!(hands.lane(2, 5), SCRIPT, "no rules yet");
        hands.rules = Some(Rules {
            attack: 1,
            refused: 14,
            charge: 3,
            burst: 2,
            auto: 1,
            hold: 4,
            wide: false,
        });
        assert_eq!(hands.lane(2, 5), IDLE);
        hands.set_command(2, 1, 0, 0, true);
        assert_eq!(hands.lane(2, 5), NONE, "a fresh press");
        hands.set_command(2, 1, 0, 1, true);
        assert_eq!(hands.lane(2, 5), COOL);
        assert_eq!(hands.lane(2, 100), NONE, "the cadence is over");
        hands.set_command(2, 1, 0, 1, false);
        assert_eq!(hands.lane(2, 5), NONE);
        assert_eq!(hands.lane(0, 5), SCRIPT, "never written");
        assert_eq!(hands.lane(9, 5), SCRIPT);
        hands.clear(2);
        assert_eq!(hands.lane(2, 5), SCRIPT);
        assert!(!hands.set_row(2, &ROW[..3]));
    }
}
