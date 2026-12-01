//! The ticks bots sit out their think, found for every bot of a tick at once from packed schedule columns
//! (gs-bot's `GSBotScheduleColumns`): which bots coast and the view each holds (see [`crate::coast`]).

use crate::coast::coast_view;

/// Rows of `every` (ticks a think covers when its bot may coast, 0 or 1 when not), `last_think` (that think's tick,
/// negative for none) and `view` (from yaw, from pitch, to yaw, to pitch per row) that coast at `tick`, as
/// `row, yaw, pitch` per coasting row in row order. `None` when the columns do not line up.
pub fn gate(every: &[i32], last_think: &[i64], view: &[f32], tick: i64) -> Option<Vec<f64>> {
    let n = every.len();
    if last_think.len() != n || view.len() != n * 4 {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..n {
        let (ticks, last) = (every[i] as i64, last_think[i]);
        if ticks <= 1 || last < 0 || tick <= last || tick - last >= ticks {
            continue;
        }
        let (yaw, pitch) = coast_view(
            (view[i * 4], view[i * 4 + 1]),
            (view[i * 4 + 2], view[i * 4 + 3]),
            tick - last,
            ticks,
        );
        out.push(i as f64);
        out.push(yaw);
        out.push(pitch);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coasting_rows_and_views() {
        let every = [4, 1, 3, 0];
        let last = [10, 10, 11, 10];
        let view = [
            350.0, 5.0, 10.0, -5.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 90.0, 30.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let got = gate(&every, &last, &view, 12).unwrap();
        assert_eq!(got.len(), 6);
        assert_eq!(got[0], 0.0);
        assert_eq!(got[1], 365.0);
        assert_eq!(got[2], -2.5);
        assert_eq!(got[3], 2.0);
        assert_eq!((got[4], got[5]), coast_view((0.0, 0.0), (90.0, 30.0), 1, 3));
    }

    #[test]
    fn window_ends() {
        let (every, last, view) = ([4], [10], [0.0f32; 4]);
        assert!(gate(&every, &last, &view, 10).unwrap().is_empty());
        assert!(gate(&every, &last, &view, 14).unwrap().is_empty());
        assert_eq!(gate(&every, &last, &view, 13).unwrap().len(), 3);
        assert!(gate(&every, &[-1], &view, 11).unwrap().is_empty());
    }

    #[test]
    fn misaligned_columns() {
        assert!(gate(&[4, 4], &[1], &[0.0; 8], 2).is_none());
        assert!(gate(&[4], &[1], &[0.0; 3], 2).is_none());
    }
}
