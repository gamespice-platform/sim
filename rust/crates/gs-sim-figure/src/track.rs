//! Drawn legs that follow the posed ones with a bounded acceleration ([`Track`]).
//!
//! A turn rate cap holds a leg behind its pose for as long as the pose is quicker than the cap, and snaps it
//! on a landing. This follows the pose at any speed and bounds only how fast that speed may
//! change: a bone matches a steady swing with no lag, and a cut, a landing or a reversal becomes a short curve.
use gs_sim_math::{Quat, quat_mul, quat_normalized};

/// How drawn legs follow the pose. All are tunables; `accel` 0 is off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackTune {
    /// The most a bone's turn speed changes, radians a second squared; 0 leaves the legs to the rate cap.
    pub accel: f64,
    /// The share of `accel` a bone plans to brake with when it closes on its pose, above 0 up to 1: lower closes
    /// later and overshoots less.
    pub brake: f64,
    /// A stride's foot is planted within this of its rest height, metres, when that is under the caller's own.
    pub plant_height: f64,
    /// `accel` for a leg whose foot is held while the body moves under `slow_speed`: a slow stride's heel strike
    /// stops the foot in one frame, and a leg that cannot follow it drags the foot instead. Under `accel` is `accel`.
    pub slow_accel: f64,
    /// Metres a second along the ground.
    pub slow_speed: f64,
    /// Seconds after the floor a body's legs are still followed; 0 follows them in the air only.
    pub land_time: f64,
    /// Seconds the drawn legs are the mean pose of ([`crate::even::Even`]), followed on the floor and off it; 0 is
    /// none, and leaves the legs on the floor to the rate cap.
    pub window: f64,
    /// Seconds more of it per metre a second along the ground over `slow_speed`.
    pub window_speed: f64,
    /// `accel` for a leg on the floor, from `land_time` after it came down: a stride's foot stops on the floor in a
    /// frame or two, and a leg that cannot swings past it and drags. Under `accel` is `accel`.
    pub floor_accel: f64,
}

impl TrackTune {
    /// The tune of a leg on the floor; an `accel` of 0 stays off.
    pub fn on_floor(&self) -> Self {
        Self {
            accel: if self.accel > 0.0 {
                self.accel.max(self.floor_accel)
            } else {
                0.0
            },
            ..*self
        }
    }

    /// The tune of a leg whose foot is held (`held`) on a body moving at `speed`.
    pub fn at_speed(&self, held: bool, speed: f64) -> Self {
        let slow = held && speed < self.slow_speed;
        Self {
            accel: if slow {
                self.accel.max(self.slow_accel)
            } else {
                self.accel
            },
            ..*self
        }
    }

    /// The seconds to take the mean over for a body moving at `speed`.
    pub fn window_at(&self, speed: f64) -> f64 {
        if self.window <= 0.0 {
            return 0.0;
        }
        self.window + self.window_speed.max(0.0) * (speed - self.slow_speed).max(0.0)
    }
}

/// One bone: where it is drawn, the pose it last followed, and its turn speed (radians a second).
#[derive(Clone, Copy, Debug)]
pub struct Track {
    drawn: Quat,
    posed: Quat,
    speed: [f64; 3],
}

impl Track {
    /// A bone first drawn as posed, at rest.
    pub fn at(pose: Quat) -> Self {
        Self {
            drawn: pose,
            posed: pose,
            speed: [0.0; 3],
        }
    }

    /// A bone drawn at `drawn`, on its pose, that was at `was` `dt` seconds before.
    pub fn moving(was: Quat, drawn: Quat, dt: f64) -> Self {
        Self {
            drawn,
            posed: drawn,
            speed: scale(turn_of(quat_mul(drawn, conj(was))), 1.0 / dt),
        }
    }

    /// The rotation last drawn.
    pub fn drawn(&self) -> Quat {
        self.drawn
    }

    /// Takes `q` as the drawn rotation; the speed stays.
    pub fn draw(&mut self, q: Quat) {
        self.drawn = q;
    }

    /// Follows `pose` over `dt` seconds and returns the rotation to draw.
    pub fn step(&mut self, pose: Quat, tune: &TrackTune, dt: f64) -> Quat {
        if dt <= 0.0 {
            return self.drawn;
        }
        // Everything per step: a turn in radians, `most` the change of it one step allows.
        let most = tune.accel * dt * dt;
        let brake = tune.brake.clamp(0.01, 1.0) * most;
        let swing = turn_of(quat_mul(pose, conj(self.posed)));
        // How far the bone was off its pose before the pose moved on.
        let off = turn_of(quat_mul(
            turned_by(scale(swing, -1.0)),
            quat_mul(pose, conj(self.drawn)),
        ));
        let far = length(off);
        let close = if far > 1e-9 {
            ((brake * brake * 0.25 + 2.0 * brake * far).sqrt() - brake * 0.5).min(far) / far
        } else {
            0.0
        };
        let want = add(swing, scale(off, close));
        let last = scale(self.speed, dt);
        let change = add(want, scale(last, -1.0));
        let size = length(change);
        let turn = if size > most {
            add(last, scale(change, most / size))
        } else {
            want
        };
        self.drawn = quat_normalized(quat_mul(turned_by(turn), self.drawn));
        self.posed = pose;
        self.speed = scale(turn, 1.0 / dt);
        self.drawn
    }
}

fn conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn length(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// The rotation as an axis times its angle, the short way round.
fn turn_of(q: Quat) -> [f64; 3] {
    let s = if q[3] < 0.0 { -1.0 } else { 1.0 };
    let v = [q[0] as f64 * s, q[1] as f64 * s, q[2] as f64 * s];
    let n = length(v);
    if n < 1e-9 {
        return scale(v, 2.0);
    }
    scale(v, 2.0 * n.atan2((q[3] as f64 * s).max(0.0)) / n)
}

fn turned_by(v: [f64; 3]) -> Quat {
    let n = length(v);
    let k = if n < 1e-9 { 0.5 } else { (n * 0.5).sin() / n };
    quat_normalized([
        (v[0] * k) as f32,
        (v[1] * k) as f32,
        (v[2] * k) as f32,
        (n * 0.5).cos() as f32,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;
    const TUNE: TrackTune = TrackTune {
        accel: 471.0,
        brake: 0.5,
        plant_height: 0.02,
        slow_accel: 880.0,
        slow_speed: 2.8,
        land_time: 0.3,
        window: 0.05,
        window_speed: 0.02,
        floor_accel: 1047.0,
    };

    fn about_x(a: f64) -> Quat {
        turned_by([a, 0.0, 0.0])
    }

    fn follow(poses: impl Iterator<Item = f64>, dt: f64) -> Vec<f64> {
        let mut poses = poses;
        let mut t = Track::at(about_x(poses.next().unwrap()));
        poses
            .map(|a| turn_of(t.step(about_x(a), &TUNE, dt))[0])
            .collect()
    }

    #[test]
    fn a_cut_is_a_curve_that_ends_on_the_pose() {
        for dt in [DT, 1.0 / 30.0, 1.0 / 144.0] {
            let drawn = follow([0.0].into_iter().chain([1.4; 90]), dt);
            let most = TUNE.accel * dt * dt + 1e-3;
            let (mut at, mut speed) = (0.0, 0.0);
            for &a in &drawn {
                assert!((a - at - speed).abs() <= most, "{dt}: {a} after {at}");
                assert!(a <= 1.4 + most, "{dt}: overshot to {a}");
                speed = a - at;
                at = a;
            }
            assert!((at - 1.4).abs() < 1e-3, "{dt}: ended at {at}");
        }
    }

    #[test]
    fn a_steady_swing_is_followed_without_lag() {
        // 1146 degrees a second, well over the 700 the rate cap holds a leg to.
        let drawn = follow((0..9).map(|n| n as f64 * 20.0 * DT), DT);
        assert!((drawn[7] - 8.0 * 20.0 * DT).abs() < 2e-2, "{drawn:?}");
    }

    #[test]
    fn only_a_slow_held_leg_takes_the_slow_accel() {
        assert_eq!(TUNE.at_speed(true, 2.6).accel, 880.0);
        assert_eq!(TUNE.at_speed(true, 5.0).accel, 471.0);
        assert_eq!(TUNE.at_speed(false, 2.6).accel, 471.0);
    }

    #[test]
    fn a_leg_on_the_floor_takes_the_floor_accel() {
        assert_eq!(TUNE.on_floor().accel, 1047.0);
        // The slow one is under it, and does not hold it back.
        assert_eq!(TUNE.on_floor().at_speed(true, 2.6).accel, 1047.0);
        let with = |accel, floor_accel| TrackTune {
            accel,
            floor_accel,
            ..TUNE
        };
        assert_eq!(with(471.0, 0.0).on_floor().accel, 471.0);
        assert_eq!(with(0.0, 1047.0).on_floor().accel, 0.0);
    }

    #[test]
    fn the_window_grows_with_speed_and_0_is_none() {
        assert_eq!(TUNE.window_at(2.0), 0.05);
        assert!((TUNE.window_at(3.8) - 0.07).abs() < 1e-12);
        let off = TrackTune {
            window: 0.0,
            ..TUNE
        };
        assert_eq!(off.window_at(5.0), 0.0);
    }

    #[test]
    fn no_time_draws_the_same() {
        let mut t = Track::at(about_x(0.2));
        assert_eq!(t.step(about_x(1.0), &TUNE, 0.0), about_x(0.2));
    }
}
