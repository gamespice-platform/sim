//! The server's resident weapon rows: per player slot, the arsenal's packed lane row ([`crate::lanes`]) and the command
//! in force, both written when they change. [`Hands::lane`] answers a tick's lane question from them alone, and
//! [`Hands::rests`] whether the weapon's whole tick is only its lent spread state's.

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
    /// The arsenal changed since the row was written: nothing is answered from it.
    stale: bool,
    /// The command stored is the one last compared ([`Hands::moved`]).
    told: bool,
    /// Moves with every write of the row or the command.
    rev: u64,
    /// The revision and tick of the last lent spread tick.
    idle: Option<(u64, i64)>,
    /// The revision a cooling clock was answered at, and the first tick it has work on.
    cool: Option<(u64, i64)>,
}

/// Every player's row, by the player table's slot.
#[derive(Debug, Default)]
pub struct Hands {
    pub rules: Option<Rules>,
    rows: Vec<Hand>,
    /// What [`Hands::cooling`] was last told.
    cooling: Option<bool>,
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
        let hand = self.at(slot);
        hand.row = Some(stored);
        hand.stale = false;
        hand.rev += 1;
        true
    }

    /// The arsenal changed: its row must be written again before it answers.
    pub fn set_stale(&mut self, slot: usize) {
        self.at(slot).stale = true;
    }

    /// Whether `slot`'s row was never written, or not since the arsenal last changed.
    pub fn wants_row(&self, slot: usize) -> bool {
        self.rows
            .get(slot)
            .is_none_or(|hand| hand.stale || hand.row.is_none())
    }

    /// The weapon's lent spread state ran `tick` as the row and the command stand.
    pub fn idled(&mut self, slot: usize, tick: i64) {
        let hand = self.at(slot);
        hand.idle = Some((hand.rev, tick));
    }

    /// As the row and the command stand, a cooling tick before `until` only counts.
    pub fn set_cool(&mut self, slot: usize, until: i64) {
        let hand = self.at(slot);
        hand.cool = Some((hand.rev, until));
    }

    /// Whether `tick`, whose [`Hands::lane`] is `lane`, changes only the weapon's lent spread state: the tick before was
    /// such a one with the same row and command, no button moved, and a cooling weapon has nothing due.
    pub fn rests(&self, slot: usize, tick: i64, lane: i64) -> bool {
        let Some(hand) = self.rows.get(slot) else {
            return false;
        };
        if hand.stale
            || hand.prev_buttons != hand.buttons
            || hand.idle != Some((hand.rev, tick - 1))
        {
            return false;
        }
        match lane {
            lanes::IDLE => hand.buttons == 0,
            lanes::COOL => hand
                .cool
                .is_some_and(|(rev, until)| rev == hand.rev && tick < until),
            _ => false,
        }
    }

    /// The buttons of the command in force.
    pub fn buttons(&self, slot: usize) -> i64 {
        self.rows.get(slot).map_or(0, |hand| hand.buttons)
    }

    /// The weapon slot that command asks for.
    pub fn wanted(&self, slot: usize) -> i64 {
        self.rows.get(slot).map_or(-1, |hand| hand.slot)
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
        hand.told = true;
        hand.rev += 1;
    }

    /// Whether the caller takes the cooling lane; true when that is not what it said last, so no command stands.
    pub fn cooling(&mut self, on: bool) -> bool {
        self.cooling.replace(on) != Some(on)
    }

    /// Whether `slot`'s command must be written again to stand for `buttons` and `wanted`: another command, none yet,
    /// one forgotten, or one whose predecessor held other buttons (the weapon tick since made it its own).
    /// Asking settles it: the caller writes what it is told to.
    pub fn moved(&mut self, slot: usize, buttons: i64, wanted: i64) -> bool {
        let hand = self.at(slot);
        !std::mem::replace(&mut hand.told, true)
            || hand.buttons != buttons
            || hand.slot != wanted
            || hand.prev_buttons != hand.buttons
    }

    /// The weapon may tick with a command nobody wrote: [`Hands::moved`] is true next.
    pub fn forget_command(&mut self, slot: usize) {
        if let Some(hand) = self.rows.get_mut(slot) {
            hand.told = false;
        }
    }

    /// Forgets a player: the slot answers [`lanes::SCRIPT`] until its row is written again.
    pub fn clear(&mut self, slot: usize) {
        if let Some(hand) = self.rows.get_mut(slot) {
            *hand = Hand::default();
        }
    }

    /// [`lanes::lane`] of a player on `tick`, sprinting left to the caller (it only turns a
    /// [`lanes::COOL`] down); [`lanes::SCRIPT`] with no row, a stale one or no rules.
    pub fn lane(&self, slot: usize, tick: i64) -> i64 {
        let (Some(rules), Some(hand)) = (&self.rules, self.rows.get(slot)) else {
            return lanes::SCRIPT;
        };
        let Some(row) = hand.row.as_ref().filter(|_| !hand.stale) else {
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

    const RULES: Rules = Rules {
        attack: 1,
        refused: 14,
        charge: 3,
        burst: 2,
        auto: 1,
        hold: 4,
        wide: false,
    };

    #[test]
    fn a_stale_row_answers_nothing_until_it_is_written_again() {
        let mut hands = Hands {
            rules: Some(RULES),
            ..Hands::default()
        };
        assert!(hands.wants_row(1), "never written");
        assert!(hands.set_row(1, &ROW));
        assert!(!hands.wants_row(1));
        hands.idled(1, 4);
        assert!(hands.rests(1, 5, IDLE));
        hands.set_stale(1);
        assert!(hands.wants_row(1));
        assert_eq!(hands.lane(1, 5), SCRIPT);
        assert!(!hands.rests(1, 5, IDLE));
        assert!(hands.set_row(1, &ROW));
        assert_eq!(hands.lane(1, 5), IDLE);
        assert!(!hands.rests(1, 5, IDLE), "the row moved since it idled");
    }

    #[test]
    fn a_weapon_rests_only_on_the_tick_after_the_same_one() {
        let mut hands = Hands {
            rules: Some(RULES),
            ..Hands::default()
        };
        assert!(hands.set_row(0, &ROW));
        assert!(!hands.rests(0, 5, IDLE), "it never idled");
        hands.idled(0, 4);
        assert!(hands.rests(0, 5, IDLE));
        assert!(!hands.rests(0, 6, IDLE), "a tick is missing");
        assert!(!hands.rests(0, 5, NONE));
        hands.set_command(0, 1, 0, 1, true);
        hands.idled(0, 4);
        assert!(!hands.rests(0, 5, IDLE), "a button is down");
        assert!(!hands.rests(0, 5, COOL), "no clock");
        hands.set_cool(0, 6);
        assert!(hands.rests(0, 5, COOL));
        hands.idled(0, 5);
        assert!(!hands.rests(0, 6, COOL), "its clock has work");
        hands.set_command(0, 1, 2, 1, true);
        hands.idled(0, 4);
        assert!(!hands.rests(0, 5, COOL), "the clock was another command's");
    }

    #[test]
    fn a_command_stands_until_it_or_the_one_before_it_moves() {
        let mut hands = Hands::default();
        assert!(hands.cooling(true), "never told");
        assert!(!hands.cooling(true));
        assert!(hands.cooling(false));
        assert!(hands.moved(1, 0, 0), "none written");
        hands.set_command(1, 1, 0, 0, true);
        assert!(hands.moved(1, 1, 0), "a fresh press");
        hands.set_command(1, 1, 0, 1, true);
        assert!(!hands.moved(1, 1, 0));
        assert!(hands.moved(1, 0, 0));
        assert!(hands.moved(1, 1, 2));
        hands.forget_command(1);
        assert!(hands.moved(1, 1, 0));
        assert!(!hands.moved(1, 1, 0), "asking settled it");
        hands.clear(1);
        assert!(hands.moved(1, 0, 0));
    }

    #[test]
    fn a_row_answers_until_it_is_cleared() {
        let mut hands = Hands::default();
        assert!(hands.set_row(2, &ROW));
        assert_eq!(hands.lane(2, 5), SCRIPT, "no rules yet");
        hands.rules = Some(RULES);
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
