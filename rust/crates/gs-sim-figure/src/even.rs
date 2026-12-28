//! The even mean of a body's leg poses over a short time ([`Even`]).
//!
//! A clip's stride stops and starts a foot in one frame. Under a turn rate or an acceleration cap the leg cannot, and
//! drags the planted foot for as long as it takes to catch up. The mean over the last few hundredths of a second
//! spreads the same corner over that time. A planted foot sweeps back under its body at a steady speed, and the mean
//! of a steady sweep is the same sweep a little later: the foot still stands, and only the ends of its stance blend.
use gs_sim_math::{Quat, quat_normalized};

/// The most steps the mean looks back over; past it (over 700 steps a second) it is shorter.
pub const STEPS: usize = 64;

/// The last poses of a body's bones, a ring of [`STEPS`] rows of `bones` rotations.
#[derive(Clone, Debug, Default)]
pub struct Even {
    bones: usize,
    rows: Vec<Quat>,
    /// Seconds from the row before to each row.
    spans: Vec<f64>,
    newest: usize,
    len: usize,
}

impl Even {
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Takes the newest pose, one rotation per bone, `dt` seconds after the last. Another count of bones starts over.
    pub fn push(&mut self, pose: impl ExactSizeIterator<Item = Quat>, dt: f64) {
        if pose.len() != self.bones || self.rows.is_empty() {
            self.bones = pose.len();
            self.rows.clear();
            self.rows.resize(self.bones * STEPS, [0.0, 0.0, 0.0, 1.0]);
            self.spans.clear();
            self.spans.resize(STEPS, 0.0);
            self.len = 0;
        }
        // No time went by: the pose takes the place of the last one.
        if self.len == 0 || dt > 0.0 {
            self.newest = (self.newest + 1) % STEPS;
            self.spans[self.newest] = dt.max(0.0);
            self.len = (self.len + 1).min(STEPS);
        }
        let row = self.newest * self.bones;
        for (into, q) in self.rows[row..row + self.bones].iter_mut().zip(pose) {
            *into = q;
        }
    }

    /// `bone`'s mean over the last `window` seconds, the pose taken as turning evenly from step to step. The newest
    /// pose when `window` is 0 or there is none before it.
    pub fn mean(&self, bone: usize, window: f64) -> Quat {
        let row = |back: usize| self.rows[(self.newest + STEPS - back) % STEPS * self.bones + bone];
        let now = row(0);
        let mut sum = [0.0f64; 4];
        // Each rotation on the side of the newest, where the mean of their numbers is the mean turn.
        let mut take = |q: Quat, share: f64| {
            let dot: f64 = (0..4).map(|i| q[i] as f64 * now[i] as f64).sum();
            let share = if dot < 0.0 { -share } else { share };
            for i in 0..4 {
                sum[i] += q[i] as f64 * share;
            }
        };
        let mut left = window;
        for back in 1..self.len {
            let span = self.spans[(self.newest + STEPS + 1 - back) % STEPS];
            if left <= 1e-9 {
                break;
            }
            let part = left.min(span);
            // The mean of the last `part` of a step from the older row to the newer.
            let older = part * part / span * 0.5;
            take(row(back - 1), part - older);
            take(row(back), older);
            left -= part;
        }
        let size = sum.iter().map(|x| x * x).sum::<f64>().sqrt();
        if size < 1e-9 {
            return now;
        }
        quat_normalized(sum.map(|x| (x / size) as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{quat_angle_to, quat_axis_angle};
    use gs_sim_math::Vec3;

    fn about_x(a: f64) -> Quat {
        quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), a as f32)
    }

    fn angle(q: Quat) -> f64 {
        2.0 * (q[0] as f64).atan2(q[3] as f64)
    }

    #[test]
    fn a_steady_sweep_is_the_same_sweep_half_the_window_later_at_any_frame_times() {
        for dts in [
            [1.0 / 60.0; 4],
            [0.004; 4],
            [0.03; 4],
            [0.004, 0.021, 0.009, 0.016],
        ] {
            let mut even = Even::default();
            let mut t = 0.0;
            for n in 0..60 {
                let dt = dts[n % 4];
                t += dt;
                even.push([about_x(6.0 * t - 1.5)].into_iter(), dt);
                if t > 0.08 && t < 0.45 {
                    let late = 6.0 * (t - 0.025) - 1.5;
                    let drawn = angle(even.mean(0, 0.05));
                    assert!(
                        (drawn - late).abs() < 2e-3,
                        "{dts:?} {t}: {drawn} for {late}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_cut_is_spread_over_the_window() {
        let mut even = Even::default();
        let mut last = 0.0;
        for n in 0..20 {
            even.push(
                [about_x(if n < 10 { 0.0 } else { 0.6 })].into_iter(),
                1.0 / 60.0,
            );
            let drawn = angle(even.mean(0, 0.05));
            assert!(drawn - last < 0.21, "{n}: {last} to {drawn}");
            last = drawn;
        }
        assert!((last - 0.6).abs() < 1e-4);
    }

    #[test]
    fn no_window_no_history_or_other_bones_draw_the_newest() {
        let mut even = Even::default();
        even.push([about_x(0.3), about_x(0.1)].into_iter(), 0.016);
        assert!(quat_angle_to(even.mean(0, 0.05), about_x(0.3)) < 1e-3);
        even.push([about_x(0.9), about_x(0.2)].into_iter(), 0.016);
        assert!(quat_angle_to(even.mean(0, 0.0), about_x(0.9)) < 1e-3);
        // No time went by: the pose replaces the last.
        even.push([about_x(0.5), about_x(0.2)].into_iter(), 0.0);
        assert!((angle(even.mean(0, 0.032)) - 0.4).abs() < 0.06);
        even.push([about_x(1.0)].into_iter(), 0.016);
        assert!(quat_angle_to(even.mean(0, 0.05), about_x(1.0)) < 1e-3);
    }
}
