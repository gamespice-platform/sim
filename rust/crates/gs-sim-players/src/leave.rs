//! What a settled turn still changes on the player's own objects (`GSSimPlayerState.leave_walk`): the script writes only
//! what the flags name, as the turn before left the rest.

/// The turn before was not one answered here, so everything is written.
pub const FRESH: i32 = 1;
/// The feet are not where the turn before left them.
pub const MOVED: i32 = 2;
/// The command's buttons or wanted slot changed.
pub const COMMAND: i32 = 4;
/// The spread was not queued: the player holds sprint.
pub const SPRINT: i32 = 8;
/// The weapon cools; without it, it rests.
pub const COOL: i32 = 16;
/// Only the body's half is done: the weapon's tick is still to run.
pub const QUIET: i32 = 32;
/// The aim the turn left is held here (`crate::views`), for the caller to read when he needs it.
pub const VIEW: i32 = 64;

/// How a settled or quiet turn leaves a player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Left {
    pub tick: i64,
    pub feet: [f64; 3],
    pub buttons: i64,
    pub wanted: i64,
}

/// The last such turn of each player, by slot.
#[derive(Debug, Default)]
pub struct Leaves {
    rows: Vec<Option<Left>>,
}

impl Leaves {
    /// Books player `slot`'s turn; [`FRESH`], or [`MOVED`] and [`COMMAND`] against the tick before. Any other
    /// turn in between leaves a gap in the ticks.
    pub fn book(&mut self, slot: usize, now: Left) -> i32 {
        if self.rows.len() <= slot {
            self.rows.resize(slot + 1, None);
        }
        let Some(was) = self.rows[slot]
            .replace(now)
            .filter(|was| was.tick == now.tick - 1)
        else {
            return FRESH;
        };
        let moved = if was.feet == now.feet { 0 } else { MOVED };
        let told = (was.buttons, was.wanted) == (now.buttons, now.wanted);
        moved | if told { 0 } else { COMMAND }
    }

    /// Player `slot` is gone, or something else wrote what its last turn left.
    pub fn clear(&mut self, slot: usize) {
        if let Some(row) = self.rows.get_mut(slot) {
            *row = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_turn_of_the_tick_before_spares_a_write() {
        let mut leaves = Leaves::default();
        let at = |tick| Left {
            tick,
            feet: [1.0, 2.0, 3.0],
            buttons: 0,
            wanted: -1,
        };
        assert_eq!(leaves.book(3, at(10)), FRESH);
        assert_eq!(leaves.book(3, at(11)), 0);
        let feet = [1.0, 2.0, 3.5];
        assert_eq!(leaves.book(3, Left { feet, ..at(12) }), MOVED);
        assert_eq!(
            leaves.book(
                3,
                Left {
                    buttons: 2,
                    ..at(13)
                }
            ),
            MOVED | COMMAND
        );
        let slotted = Left {
            buttons: 2,
            wanted: 1,
            ..at(14)
        };
        assert_eq!(leaves.book(3, slotted), COMMAND);
        // A turn walked otherwise at 15, the same tick again, and another player's slot.
        assert_eq!(
            leaves.book(
                3,
                Left {
                    tick: 16,
                    ..slotted
                }
            ),
            FRESH
        );
        assert_eq!(
            leaves.book(
                3,
                Left {
                    tick: 16,
                    ..slotted
                }
            ),
            FRESH
        );
        assert_eq!(leaves.book(0, at(17)), FRESH);
        leaves.clear(3);
        leaves.clear(99);
        assert_eq!(
            leaves.book(
                3,
                Left {
                    tick: 17,
                    ..slotted
                }
            ),
            FRESH
        );
    }
}
