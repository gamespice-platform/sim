//! Drawn legs that follow the posed ones with a bounded acceleration ([`Track`]).
//!
//! A turn rate cap holds a leg behind its pose for as long as the pose is quicker than the cap, and snaps it
//! on a landing. This follows the pose at any speed and bounds only how fast that speed may
//! change: a bone matches a steady swing with no lag, and a cut, a landing or a reversal becomes a short curve.
use crate::quat_xform;
use gs_sim_math::{Quat, Vec3, quat_mul, quat_normalized};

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
    /// Seconds more of it per metre a second along the ground over `slow_speed`, up to [`WINDOW_MOST`] in all: a
    /// sprinter's foot is down for three or four frames, and a mean of more than that never lets it stop.
    pub window_speed: f64,
    /// `accel` for a leg on the floor, from `land_time` after it came down: a stride's foot stops on the floor in a
    /// frame or two, and a leg that cannot swings past it and drags. Under `accel` is `accel`.
    pub floor_accel: f64,
    /// Metres a second along the ground past which `floor_accel` grows with the square of the speed, as the turn a
    /// stride needs does with its cadence; 0 leaves it.
    pub floor_speed: f64,
    /// The most any of these gives the leg and the shoe as they are drawn, after everything else turned them
    /// ([`TrackTune::last`]); 0 is no bound, and leaves the shoe as posed.
    pub last_accel: f64,
}

/// The most seconds [`TrackTune::window_speed`] grows the mean to.
const WINDOW_MOST: f64 = 0.065;

/// The most `brake` of a leg whose foot is not held: planning a harder stop, a swing foot is still quick when its
/// pose turns down, and is thrown up past it.
const SWING_BRAKE: f64 = 0.15;

/// How far off its rest a shoe may swing past its pose, radians.
const FOLDS: f64 = 38.0 * std::f64::consts::PI / 180.0;

/// How much harder a leg whose foot has to clear the floor may speed up its turn (1.0: twice as hard).
const LIFTS: f64 = 1.0;

/// How much harder legs on the floor may turn while a second track follows them: the two lags add up, so the
/// first is left little of its own.
const FOLLOWED: f64 = 2.0;

/// The most times `floor_speed` a stride counts as: past it a leg is as good as drawn as posed.
const QUICKEST: f64 = 2.0;

impl TrackTune {
    /// The tune of a leg on the floor under a body moving at `speed`; an `accel` of 0 stays off.
    pub fn on_floor(&self, speed: f64) -> Self {
        let quick = if self.floor_speed > 0.0 {
            (speed / self.floor_speed).clamp(1.0, QUICKEST)
        } else {
            1.0
        };
        Self {
            accel: if self.accel > 0.0 {
                self.accel.max(self.floor_accel * quick * quick)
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

    /// The tune of a leg whose foot is not held, for the last track that follows it. `need` (0 to 1): how far the foot
    /// is under the height it has to clear. It brakes softly where it is clear, and gets out of the floor quickly.
    pub fn swung(&self, need: f64) -> Self {
        let need = need.clamp(0.0, 1.0);
        let soft = self.brake.min(SWING_BRAKE);
        Self {
            brake: soft + (self.brake - soft) * need,
            accel: self.accel * (1.0 + LIFTS * need),
            ..*self
        }
    }

    /// The tune of legs on the floor that a second track follows ([`crate::last_word::LastWord`]).
    pub fn followed(&self) -> Self {
        Self {
            accel: self.accel * FOLLOWED,
            ..*self
        }
    }

    /// The tune of the last track before a leg is drawn, whatever its speed or its foot asked for.
    pub fn last(&self) -> Self {
        let accel = if self.last_accel > 0.0 {
            self.accel.min(self.last_accel)
        } else {
            self.accel
        };
        Self { accel, ..*self }
    }

    /// The seconds to take the mean over for a body moving at `speed`.
    pub fn window_at(&self, speed: f64) -> f64 {
        if self.window <= 0.0 {
            return 0.0;
        }
        let more = self.window_speed.max(0.0) * (speed - self.slow_speed).max(0.0);
        (self.window + more).min(WINDOW_MOST.max(self.window))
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

    /// This bone taken as on its pose: a track that starts from it goes on turning.
    pub fn settled(&self) -> Self {
        Self {
            posed: self.drawn,
            ..*self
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

    /// The turn it makes in `dt` seconds at the speed it has.
    pub(crate) fn turning(&self, dt: f64) -> [f64; 3] {
        scale(self.speed, dt)
    }

    /// Turns it by `turn` over `dt` seconds, toward `pose`.
    pub(crate) fn turn_by(&mut self, turn: [f64; 3], pose: Quat, dt: f64) -> Quat {
        self.drawn = quat_normalized(quat_mul(turned_by(turn), self.drawn));
        self.posed = pose;
        self.speed = scale(turn, 1.0 / dt);
        self.drawn
    }

    /// Call after [`Track::step`]: holds a knee back so that it can stop at straight within `tune.accel`, instead of
    /// swinging through and bending backwards. `straight` is the shin's direction in the thigh's frame when the leg is
    /// straight, `shin` in its own, `hinge` the axis (thigh's frame) it bends about from there; `was` is the rotation
    /// drawn before the step.
    pub fn stop_straight(&mut self, was: Quat, knee: &Knee, tune: &TrackTune, dt: f64) -> Quat {
        let most = tune.accel * dt * dt;
        if most <= 0.0 {
            return self.drawn;
        }
        let (from, to) = (knee.bend(was).max(0.0), knee.bend(self.drawn));
        let least = from - closes(from, most);
        if to < least {
            let back = scale(knee.hinge, least - to);
            self.drawn = quat_normalized(quat_mul(turned_by(back), self.drawn));
            self.speed = scale(turn_of(quat_mul(self.drawn, conj(was))), 1.0 / dt);
        }
        self.drawn
    }

    /// Call after [`Track::step`]: holds a shoe back so that it can stop within `tune.accel` before it is [`FOLDS`] off
    /// `rest`, or as far as `pose` is, instead of swinging on past a pose that turned back. `was` is the rotation drawn
    /// before the step; a `rest` of all 0 is not known, and holds nothing.
    pub fn stop_folding(
        &mut self,
        was: Quat,
        rest: Quat,
        pose: Quat,
        tune: &TrackTune,
        dt: f64,
    ) -> Quat {
        let most = tune.accel * dt * dt;
        if most <= 0.0 || rest == [0.0; 4] {
            return self.drawn;
        }
        let off = |q: Quat| turn_of(quat_mul(q, conj(rest)));
        let end = length(off(pose)).max(FOLDS);
        let from = length(off(was));
        let turn = off(self.drawn);
        let to = length(turn);
        let farthest = from + closes((end - from).max(0.0), most);
        if to > farthest {
            self.drawn = quat_normalized(quat_mul(turned_by(scale(turn, farthest / to)), rest));
            self.speed = scale(turn_of(quat_mul(self.drawn, conj(was))), 1.0 / dt);
        }
        self.drawn
    }
}

/// The quickest a step may close `from` and still stop there in `n` steps, each `most` slower.
fn closes(from: f64, most: f64) -> f64 {
    let n = (((1.0 + 8.0 * from / most).sqrt() - 1.0) * 0.5)
        .ceil()
        .max(1.0);
    from / n + most * (n - 1.0) * 0.5
}

/// How a knee bends, for [`Track::stop_straight`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knee {
    pub straight: [f64; 3],
    pub shin: Vec3,
    pub hinge: [f64; 3],
}

impl Knee {
    /// The knee whose shin hangs from `at` in the thigh's frame, bent as `pose` is; none when that is too straight to
    /// tell which way it bends.
    pub fn of(at: Vec3, shin: Vec3, pose: Quat) -> Option<Self> {
        let straight = unit(wide(at))?;
        let axis = cross(straight, unit(wide(quat_xform(pose, shin)))?);
        (length(axis) > BENT).then(|| Self {
            straight,
            shin,
            hinge: scale(axis, 1.0 / length(axis)),
        })
    }

    /// The bend at `q`, radians; under 0 it bends backwards.
    fn bend(&self, q: Quat) -> f64 {
        let shin = wide(quat_xform(q, self.shin));
        dot(cross(self.straight, shin), self.hinge).atan2(dot(self.straight, shin))
    }
}

/// The sine of the bend a pose tells the hinge from.
const BENT: f64 = 0.1;

pub(crate) fn wide(v: Vec3) -> [f64; 3] {
    [v.x as f64, v.y as f64, v.z as f64]
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let n = length(v);
    (n > 1e-6).then(|| scale(v, 1.0 / n))
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

pub(crate) fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub(crate) fn length(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// The rotation as an axis times its angle, the short way round.
pub(crate) fn turn_of(q: Quat) -> [f64; 3] {
    let s = if q[3] < 0.0 { -1.0 } else { 1.0 };
    let v = [q[0] as f64 * s, q[1] as f64 * s, q[2] as f64 * s];
    let n = length(v);
    if n < 1e-9 {
        return scale(v, 2.0);
    }
    scale(v, 2.0 * n.atan2((q[3] as f64 * s).max(0.0)) / n)
}

pub(crate) fn turned_by(v: [f64; 3]) -> Quat {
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
        floor_speed: 5.0,
        last_accel: 0.0,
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
    fn a_swing_foot_too_low_turns_harder_than_one_that_is_clear() {
        let tune = TrackTune {
            brake: 0.6,
            accel: 100.0,
            ..TrackTune::default()
        };
        let (clear, low) = (tune.swung(f64::NEG_INFINITY), tune.swung(1.0));
        assert_eq!((clear.brake, clear.accel), (SWING_BRAKE, 100.0));
        assert_eq!((low.brake, low.accel), (0.6, 200.0));
        assert_eq!(tune.swung(5.0).accel, low.accel);
    }

    #[test]
    fn a_knee_that_whips_straight_stops_there_instead_of_bending_backwards() {
        let down = Vec3::new(0.0, -0.45, 0.0);
        let tune = TrackTune {
            accel: 28000f64.to_radians(),
            brake: 0.6,
            ..TrackTune::default()
        };
        let most = tune.accel * DT * DT;
        // Out to straight at 20 degrees a frame and back at once, as a sprinter's knee does.
        let poses = (0..24i32).map(|n| ((n - 6).abs().min(6) as f64 * 20.0 + 3.0).to_radians());
        let knee = Knee::of(down, down, about_x(1.0)).unwrap();
        assert!(Knee::of(down, down, about_x(0.01)).is_none());
        for stops in [false, true] {
            let (mut t, mut speed, mut least) = (Track::at(about_x(2.1)), 0.0, f64::INFINITY);
            for a in poses.clone() {
                let was = t.drawn();
                t.step(about_x(a), &tune, DT);
                if stops {
                    t.stop_straight(was, &knee, &tune, DT);
                }
                let turn = turn_of(quat_mul(t.drawn(), conj(was)))[0];
                assert!((turn - speed).abs() <= most + 1e-3, "{turn} after {speed}");
                speed = turn;
                least = least.min(knee.bend(t.drawn()));
            }
            assert_eq!(least > -1e-3, stops, "bent to {least}");
        }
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
    fn a_swing_foot_is_not_thrown_past_its_pose() {
        let poses: Vec<f64> = (0..40)
            .map(|n| {
                0.6 * (std::f64::consts::PI * n.min(16) as f64 / 16.0)
                    .sin()
                    .powi(2)
            })
            .collect();
        let top = |held| {
            let slow = TrackTune {
                accel: 90.0,
                ..TUNE
            };
            let tune = if held { slow } else { slow.swung(0.0) };
            let mut t = Track::at(about_x(0.0));
            poses
                .iter()
                .map(|&a| turn_of(t.step(about_x(a), &tune, DT))[0])
                .fold(0.0, f64::max)
        };
        assert!(
            top(false) < top(true) - 0.03,
            "{} {}",
            top(false),
            top(true)
        );
        assert_eq!(TUNE.followed().accel, TUNE.accel * FOLLOWED);
    }

    #[test]
    fn a_leg_on_the_floor_takes_the_floor_accel() {
        assert_eq!(TUNE.on_floor(2.6).accel, 1047.0);
        // The slow one is under it, and does not hold it back.
        assert_eq!(TUNE.on_floor(2.6).at_speed(true, 2.6).accel, 1047.0);
        let with = |accel, floor_accel| TrackTune {
            accel,
            floor_accel,
            ..TUNE
        };
        assert_eq!(with(471.0, 0.0).on_floor(2.6).accel, 471.0);
        assert_eq!(with(0.0, 1047.0).on_floor(2.6).accel, 0.0);
        // Half again the speed turns 2.25 times as hard.
        assert_eq!(TUNE.on_floor(5.0).accel, 1047.0);
        assert_eq!(TUNE.on_floor(7.5).accel, 2.25 * 1047.0);
        assert_eq!(TUNE.on_floor(f64::INFINITY).accel, 4.0 * 1047.0);
        let steady = TrackTune {
            floor_speed: 0.0,
            ..TUNE
        };
        assert_eq!(steady.on_floor(10.0).accel, 1047.0);
    }

    #[test]
    fn the_last_accel_bounds_what_the_floor_grew_to() {
        let bound = TrackTune {
            last_accel: 1100.0,
            ..TUNE
        };
        assert_eq!(bound.on_floor(7.5).last().accel, 1100.0);
        assert_eq!(bound.last().accel, TUNE.accel);
        // 0 is no bound.
        assert_eq!(TUNE.on_floor(7.5).last().accel, 2.25 * 1047.0);
    }

    #[test]
    fn the_window_grows_with_speed_and_0_is_none() {
        assert_eq!(TUNE.window_at(2.0), 0.05);
        assert!((TUNE.window_at(3.3) - 0.06).abs() < 1e-12);
        assert_eq!(TUNE.window_at(7.2), WINDOW_MOST);
        let long = TrackTune {
            window: 0.1,
            ..TUNE
        };
        assert_eq!(long.window_at(7.2), 0.1);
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
