//! The settled players of a tick: the ones whose turn in FC's player walk changes nothing but their spread, which the
//! resident loan ticks (`gs_sim_weapon::loans`). It answers [`crate::post_head`]'s row for a player whose script gate
//! passed, and says no when its motor run left the volume slack or fell under the map's floor.

use crate::post_head;

/// Floats per input row: player slot, crouch height ratio, lowest height the feet may end at.
pub const IN: usize = 3;
/// Floats per output row: settled (1 or 0), height scale, end feet xyz.
pub const OUT: usize = 5;

/// One player: `ratio` and `floor` from its input row, `ran` its motor slot's `(before, new)` columns when it ran this
/// loop. Writes [`OUT`] floats to `out`, all zeros when the player must take its ordinary turn.
pub fn row(ratio: f64, floor: f64, slack: f64, ran: Option<(&[f64], &[f64])>, out: &mut [f64]) {
    let mut head = [0.0; post_head::OUT];
    post_head::row(&[0.0, 1.0, ratio], slack, ran, &mut head);
    // `head[1]` is 0 for a slot that did not run too; a NaN height is not above the floor.
    if head[1] != 0.0 && head[4] >= floor {
        out[0] = 1.0;
        out[1..OUT].copy_from_slice(&head[2..]);
    } else {
        out[..OUT].fill(0.0);
    }
}

/// The slot of an ask that names no player.
const NOBODY: usize = usize::MAX;

/// One tick's asked players with their answers, in the order they were asked, kept for the walk ([`Asks::reach`]).
#[derive(Default)]
pub struct Asks {
    rows: Vec<(usize, Option<[f64; 3]>)>,
}

impl Asks {
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// The next ask: player `slot` (`None`: a row that names nobody), `answer` its [`OUT`] floats, `settled` whether
    /// they say its whole turn is.
    pub fn push(&mut self, slot: Option<usize>, settled: bool, answer: &[f64]) {
        let feet = (settled && answer.len() >= OUT).then(|| [answer[2], answer[3], answer[4]]);
        self.rows.push((slot.unwrap_or(NOBODY), feet));
    }

    /// Walks the asks from `first` on, at most `count`, for as long as each one's settled answer still holds: `now`
    /// gives where the player's motor left it (`None`: dead, its spread not lent any more, or no motor run). `take`
    /// gets each one's ask and feet. Answers how many held; the one after them takes its ordinary turn.
    pub fn reach(
        &self,
        first: usize,
        count: usize,
        now: impl Fn(usize) -> Option<[f64; 3]>,
        mut take: impl FnMut(usize, [f64; 3]),
    ) -> usize {
        let mut held = 0;
        for (ask, &(slot, feet)) in self.rows.iter().enumerate().skip(first).take(count) {
            let Some(feet) = feet else { break };
            if now(slot) != Some(feet) {
                break;
            }
            take(ask, feet);
            held += 1;
        }
        held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_ends_at_the_first_ask_that_no_longer_holds() {
        let mut asks = Asks::default();
        for (slot, settled) in [(4, true), (2, true), (7, true), (1, false), (3, true)] {
            let x = slot as f64;
            asks.push(Some(slot), settled, &[2.0, 1.0, x, 0.0, -x]);
        }
        asks.push(None, true, &[2.0, 1.0, 0.0, 0.0, 0.0]);
        let still = |slot: usize| (slot < 100).then_some([slot as f64, 0.0, -(slot as f64)]);
        let walk = |first, count, now: &dyn Fn(usize) -> Option<[f64; 3]>| {
            let mut taken = vec![];
            let held = asks.reach(first, count, now, |ask, feet| taken.push((ask, feet[0])));
            assert_eq!(held, taken.len());
            taken
        };
        // The fourth ask was not settled.
        assert_eq!(walk(0, 9, &still), [(0, 4.0), (1, 2.0), (2, 7.0)]);
        assert_eq!(walk(1, 1, &still), [(1, 2.0)]);
        assert_eq!(walk(3, 9, &still), []);
        // The row that names nobody, past the end, and an empty span.
        assert_eq!(walk(4, 9, &still), [(4, 3.0)]);
        assert_eq!(walk(9, 9, &still), []);
        assert_eq!(walk(0, 0, &still), []);
        // Slot 2 was moved, then gone.
        assert_eq!(
            walk(0, 9, &|s| still(s).map(|f| if s == 2 {
                [9.0; 3]
            } else {
                f
            })),
            [(0, 4.0)]
        );
        assert_eq!(walk(0, 9, &|s| still(s).filter(|_| s != 2)), [(0, 4.0)]);
    }

    fn cols(x: f64, y: f64, crouch: f64) -> Vec<f64> {
        let mut c = vec![0.0; post_head::COLS_MIN];
        c[0] = x;
        c[1] = y;
        c[post_head::COL_CROUCH] = crouch;
        c
    }

    fn run(floor: f64, before: &[f64], new: &[f64]) -> [f64; OUT] {
        let mut out = [9.0; OUT];
        row(0.5, floor, 1.0, Some((before, new)), &mut out);
        out
    }

    #[test]
    fn answers_the_post_head_row() {
        let (before, new) = (cols(0.0, 0.0, 0.0), cols(0.5, 0.25, 0.5));
        let mut head = [0.0; post_head::OUT];
        post_head::row(&[0.0, 1.0, 0.5], 1.0, Some((&before, &new)), &mut head);
        let out = run(f64::NEG_INFINITY, &before, &new);
        assert_eq!(out[0], 1.0);
        assert_eq!(out[1..], head[2..]);
    }

    #[test]
    fn unrun_far_or_fallen_is_not_settled() {
        let mut out = [9.0; OUT];
        row(0.5, f64::NEG_INFINITY, 1.0, None, &mut out);
        assert_eq!(out, [0.0; OUT]);
        let start = cols(0.0, 0.0, 0.0);
        assert_eq!(
            run(f64::NEG_INFINITY, &start, &cols(1.5, 0.0, 0.0)),
            [0.0; OUT]
        );
        assert_eq!(run(0.0, &start, &cols(0.0, -0.5, 0.0)), [0.0; OUT]);
        assert_eq!(
            run(f64::NEG_INFINITY, &start, &cols(0.0, f64::NAN, 0.0)),
            [0.0; OUT]
        );
        // On the floor exactly is not below it.
        assert_eq!(run(-0.5, &start, &cols(0.0, -0.5, 0.0))[0], 1.0);
    }
}
