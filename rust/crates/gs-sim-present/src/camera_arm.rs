//! How far out a camera hangs from its pivot (GameSpice Core's `GSCameraProbe.resolve`): a hard limit every frame, an
//! ease towards the nearest limit the line will meet over the look-ahead, slower back out. The sweeps are the caller's.

use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

/// Moments over the look-ahead that are swept, each along a turned and a slid line.
const SAMPLES: u32 = 6;

/// The settings of a `GSCameraProbe`.
#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    pub look_ahead: f64,
    pub pull_in: f64,
    pub ease_out: f64,
    pub cut_distance: f64,
    pub still_recheck: f64,
}

/// What a probe keeps between frames. A `distance` below 0 starts at the next answer.
#[derive(Clone, Copy, Debug)]
pub struct Arm {
    pub distance: f64,
    /// The last hard limit, how far it cut the eased answer short, and the length asked for.
    pub hard: f64,
    pub snapped: f64,
    pub length: f64,
    pivot: Vec3,
    wanted: Vec3,
    still_left: f64,
    hard_valid: bool,
}

impl Default for Arm {
    fn default() -> Self {
        let zero = Vec3::new(0.0, 0.0, 0.0);
        Self {
            distance: -1.0,
            hard: 0.0,
            snapped: 0.0,
            length: 0.0,
            pivot: zero,
            wanted: zero,
            still_left: 0.0,
            hard_valid: false,
        }
    }
}

impl Arm {
    /// The next answer starts where the sweep says.
    pub fn reset(&mut self) {
        self.distance = -1.0;
        self.hard_valid = false;
    }

    /// Where the camera may be. `clear` is how far a sphere gets from one point to another.
    pub fn resolve(
        &mut self,
        pivot: Vec3,
        wanted: Vec3,
        delta: f64,
        t: &Tuning,
        clear: &mut impl FnMut(Vec3, Vec3) -> f64,
    ) -> Vec3 {
        let offset = wanted - pivot;
        let length = f64::from(offset.length());
        if length < 0.0001 {
            self.distance = 0.0;
            self.moved(pivot, wanted);
            return wanted;
        }
        let direction = offset.div_scalar(length);
        let cut = self.distance < 0.0 || f64::from(pivot.distance_to(self.pivot)) > t.cut_distance;
        let still = self.hard_valid && delta > 0.0 && pivot == self.pivot && wanted == self.wanted;
        let mut hard = self.hard;
        let mut target = hard;
        let mut pace = 0.0;
        if still && self.still_left > 0.0 {
            self.still_left -= delta;
        } else {
            self.still_left = if still { t.still_recheck } else { 0.0 };
            hard = clear(pivot, wanted);
            target = hard;
            if !cut && delta > 0.0 && t.look_ahead > 0.0 {
                (target, pace) = self.ahead(pivot, wanted, length, delta, hard, t, clear);
            }
        }
        let mut eased = target;
        if !cut {
            let time = if target < self.distance {
                t.pull_in
            } else {
                t.ease_out
            };
            let part = 1.0 - (-maxf(delta, 0.0) / maxf(time, 0.001)).exp();
            eased = self.distance + (target - self.distance) * part;
            // Inside every predicted limit by the moment it was predicted for, where the ease alone is still short.
            if pace > 0.0 {
                eased = minf(eased, self.distance - pace * delta);
            }
        }
        self.distance = clampf(eased, 0.0, minf(hard, length));
        self.snapped = if !cut && eased <= length {
            maxf(eased - self.distance, 0.0)
        } else {
            0.0
        };
        self.moved(pivot, wanted);
        self.hard = hard;
        self.length = length;
        self.hard_valid = true;
        pivot + direction.scale(self.distance)
    }

    /// The line's ends this frame, for the next one's motion.
    pub fn moved(&mut self, pivot: Vec3, wanted: Vec3) {
        self.pivot = pivot;
        self.wanted = wanted;
    }

    /// The nearest limit over the look-ahead, as a length of this line, and the slowest steady pull-in (metres a
    /// second) that is inside each limit in time.
    #[allow(clippy::too_many_arguments)]
    fn ahead(
        &self,
        pivot: Vec3,
        wanted: Vec3,
        length: f64,
        delta: f64,
        hard: f64,
        t: &Tuning,
        clear: &mut impl FnMut(Vec3, Vec3) -> f64,
    ) -> (f64, f64) {
        let offset = wanted - pivot;
        let direction = offset.div_scalar(length);
        let step = (pivot - self.pivot).div_scalar(delta);
        let slide = (wanted - self.wanted).div_scalar(delta);
        // An orbit turns: a straight line cuts the arc's corner, so the offset is turned and stretched at its rates.
        let last = self.wanted - self.pivot;
        let across = last.cross(offset);
        let (axis, turn) = if f64::from(across.length_squared()) > 1e-10 {
            (
                across.normalized(),
                f64::from(last.angle_to(offset)) / delta,
            )
        } else {
            (Vec3::new(0.0, 1.0, 0.0), 0.0)
        };
        let stretch = (length - f64::from(last.length())) / delta;
        let (mut target, mut pace) = (hard, 0.0);
        for i in 1..=SAMPLES {
            let seconds = t.look_ahead * f64::from(i) / f64::from(SAMPLES);
            let from = pivot + step.scale(seconds);
            if f64::from(from.distance_to(pivot)) > t.cut_distance {
                break;
            }
            let reach = maxf(length + stretch * seconds, 0.0);
            let turned =
                Xform::from_axis_angle(axis, (turn * seconds) as f32).basis_xform(direction);
            for to in [from + turned.scale(reach), wanted + slide.scale(seconds)] {
                let soon = f64::from(from.distance_to(to));
                if soon < 0.0001 {
                    continue;
                }
                let limit = clear(from, to) / soon * length;
                target = minf(target, limit);
                if self.distance > limit {
                    pace = maxf(pace, (self.distance - limit) / seconds);
                }
            }
        }
        (target, pace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Tuning = Tuning {
        look_ahead: 0.2,
        pull_in: 0.1,
        ease_out: 0.3,
        cut_distance: 4.0,
        still_recheck: 0.1,
    };

    fn at(x: f32, z: f32) -> Vec3 {
        Vec3::new(x, 0.0, z)
    }

    /// A wall across z = 2 for x above 1.
    fn wall(from: Vec3, to: Vec3) -> f64 {
        let length = f64::from(from.distance_to(to));
        if to.x > 1.0 && to.z > 2.0 {
            length * f64::from((2.0 - from.z) / (to.z - from.z))
        } else {
            length
        }
    }

    #[test]
    fn a_cut_starts_at_the_limit_and_a_freed_line_eases_out() {
        let mut arm = Arm::default();
        let got = arm.resolve(at(2.0, 0.0), at(2.0, 3.0), 0.0, &T, &mut wall);
        assert!((got.z - 2.0).abs() < 1e-5);
        let mut open = |a: Vec3, b: Vec3| f64::from(a.distance_to(b));
        let got = arm.resolve(at(2.0, 0.0), at(2.0, 3.0), 0.016, &T, &mut open);
        assert!(got.z > 2.0 && got.z < 2.2);
    }

    #[test]
    fn a_strafe_into_a_wall_is_pulled_in_before_it_with_no_snap() {
        // A snap is a cut of 0.3 m, as gs-core's camera_selftest counts them.
        let worst = |t: &Tuning| {
            let (mut arm, mut worst, mut x) = (Arm::default(), 0.0, 0.0);
            while x < 1.5 {
                let got = arm.resolve(at(x, 0.0), at(x, 3.0), 0.016, t, &mut wall);
                worst = maxf(worst, arm.snapped);
                assert!(x <= 1.0 || got.z <= 2.0001);
                x += 0.08;
            }
            worst
        };
        assert!(worst(&T) < 0.3);
        let blind = Tuning {
            look_ahead: 0.0,
            ..T
        };
        assert!(worst(&blind) > 0.3);
    }

    #[test]
    fn a_still_camera_reuses_its_sweep() {
        let mut arm = Arm::default();
        let mut asked = 0;
        for _ in 0..6 {
            arm.resolve(at(0.0, 0.0), at(0.0, 3.0), 0.02, &T, &mut |a, b| {
                asked += 1;
                f64::from(a.distance_to(b))
            });
        }
        // One for the cut, one with the look-ahead (the slid and turned lines), then the kept answer.
        assert_eq!(asked, 1 + 1 + 12);
    }
}
