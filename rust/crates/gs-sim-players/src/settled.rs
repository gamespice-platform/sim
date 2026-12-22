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

#[cfg(test)]
mod tests {
    use super::*;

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
