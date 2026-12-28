//! What a camera on a walking body still owes its eye: the rise of a stair step taken this tick, let out over a few
//! frames, and a landing held until the drawn eye reaches the floor. `f64` as a script computes, positions `f32`.

use gs_sim_math::Vec3;

/// The most of a frame that releases the held step, seconds: a 73 ms frame would let most of a step out at once.
const RELEASE_MAX_DELTA: f64 = 1.0 / 30.0;
/// A held step smaller than this is none, metres.
const REST: f64 = 0.0005;
/// More ticks than this between two frames is a jump, not a walk.
const SKIPPED_MAX: i64 = 64;

/// The body at the last tick, as the eye needs it.
#[derive(Clone, Copy, Debug)]
pub struct Tick {
    pub tick: i64,
    pub grounded: bool,
    pub before: Vec3,
    pub now: Vec3,
}

/// What counts as a stair step rather than a slope.
#[derive(Clone, Copy, Debug)]
pub struct Stair {
    pub max_slope: f64,
    pub step_height: f64,
}

impl Stair {
    /// The rise from `from` to `to` over `ticks` ticks when it is a step's, else 0.
    pub fn rise(&self, from: Vec3, to: Vec3, ticks: i64) -> f64 {
        let rise = f64::from(to.y) - f64::from(from.y);
        let (x, z) = (to.x - from.x, to.z - from.z);
        let across = f64::from((x * x + z * z).sqrt());
        let slope = across * self.max_slope.tan() + 0.01;
        if rise > slope && rise <= self.step_height * ticks as f64 + 0.01 {
            rise
        } else {
            0.0
        }
    }
}

/// The recent stair steps not shown yet.
#[derive(Clone, Copy, Debug)]
pub struct StairEye {
    offset: f64,
    tick: i64,
    rise: f64,
    drawn: f64,
    seen: Option<Vec3>,
}

impl Default for StairEye {
    fn default() -> Self {
        Self {
            offset: 0.0,
            tick: -1,
            rise: 0.0,
            drawn: 0.0,
            seen: None,
        }
    }
}

impl StairEye {
    /// Metres the eye is held under where the body is.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// A spawn or a teleport at `tick`: the eye jumps with the body.
    pub fn forget(&mut self, tick: i64) {
        (self.offset, self.rise, self.drawn, self.tick) = (0.0, 0.0, 0.0, tick);
    }

    /// One frame, drawn `alpha` of the way through `at`'s tick; `smooth` is the easing's time, seconds (above 0).
    pub fn frame(&mut self, at: Tick, stair: Stair, alpha: f64, smooth: f64, delta: f64) -> f64 {
        if at.tick != self.tick {
            // Moving on to a new tick drew whatever of the last tick's step was left.
            self.offset += self.rise - self.drawn;
            let skipped = at.tick - self.tick - 1;
            (self.tick, self.rise, self.drawn) = (at.tick, 0.0, 0.0);
            if at.grounded {
                // The ticks before the last one are drawn whole this frame: a step among them is taken up here.
                if let Some(seen) = self.seen
                    && skipped > 0
                    && skipped < SKIPPED_MAX
                {
                    self.offset += stair.rise(seen, at.before, skipped);
                }
                self.rise = stair.rise(at.before, at.now, 1);
            }
            self.seen = Some(at.now);
        }
        let through = alpha.clamp(0.0, 1.0) * self.rise;
        self.offset += through - self.drawn;
        self.drawn = through;
        let half_life = smooth * std::f64::consts::LN_2;
        let gone = 1.0 - 0.5_f64.powf(delta.clamp(0.0, RELEASE_MAX_DELTA) / half_life);
        self.offset += (0.0 - self.offset) * gone;
        if self.offset.abs() < REST {
            self.offset = 0.0;
        }
        self.offset
    }
}

/// A landing the eye has not reached yet. The tick that lands says so while the frames after it still draw the fall.
#[derive(Clone, Copy, Debug, Default)]
pub struct Landing {
    impact: f64,
    tick: i64,
}

impl Landing {
    pub fn note(&mut self, impact: f64, tick: i64) {
        self.impact = self.impact.max(impact);
        self.tick = tick;
    }

    pub fn forget(&mut self) {
        self.impact = 0.0;
    }

    /// The impact, once, when the eye drawn at `drawn` is down on the body's `floor` at `tick`.
    pub fn take(&mut self, drawn: f32, floor: f32, tick: i64) -> Option<f64> {
        let falling = f64::from(drawn) > f64::from(floor) + 0.005 && tick <= self.tick + 1;
        if self.impact <= 0.0 || falling {
            return None;
        }
        Some(std::mem::take(&mut self.impact))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAIR: Stair = Stair {
        max_slope: 0.8,
        step_height: 0.45,
    };

    fn at(tick: i64, from: f32, to: f32) -> Tick {
        Tick {
            tick,
            grounded: true,
            before: Vec3::new(0.0, from, 0.0),
            now: Vec3::new(0.1, to, 0.0),
        }
    }

    #[test]
    fn a_step_is_held_and_let_out() {
        let mut eye = StairEye::default();
        eye.forget(4);
        let first = eye.frame(at(5, 0.0, 0.36), STAIR, 1.0, 0.05, 1.0 / 144.0);
        assert!(first > 0.28 && first < 0.36, "{first}");
        let mut left = first;
        for _ in 0..200 {
            let next = eye.frame(at(5, 0.0, 0.36), STAIR, 1.0, 0.05, 1.0 / 144.0);
            assert!(next <= left);
            left = next;
        }
        assert_eq!(left, 0.0);
    }

    #[test]
    fn a_slope_and_a_fall_hold_nothing() {
        let mut eye = StairEye::default();
        assert_eq!(eye.frame(at(1, 0.0, 0.05), STAIR, 1.0, 0.05, 0.01), 0.0);
        assert_eq!(eye.frame(at(2, 0.05, -0.4), STAIR, 1.0, 0.05, 0.01), 0.0);
        assert_eq!(STAIR.rise(Vec3::ZERO, Vec3::new(0.0, 0.6, 0.0), 1), 0.0);
    }

    #[test]
    fn a_step_among_skipped_ticks_is_taken_up() {
        let mut eye = StairEye::default();
        eye.frame(at(1, 0.0, 0.0), STAIR, 1.0, 0.05, 0.01);
        let held = eye.frame(at(4, 0.36, 0.36), STAIR, 1.0, 0.05, 0.0);
        assert!((held - 0.36).abs() < 1e-6, "{held}");
    }

    #[test]
    fn a_landing_waits_for_the_eye() {
        let mut landing = Landing::default();
        assert_eq!(landing.take(0.0, 0.0, 3), None);
        landing.note(4.0, 7);
        landing.note(2.0, 7);
        assert_eq!(landing.take(0.3, 0.0, 7), None);
        assert_eq!(landing.take(0.0, 0.0, 7), Some(4.0));
        assert_eq!(landing.take(0.0, 0.0, 8), None);
        landing.note(1.0, 9);
        assert_eq!(landing.take(0.3, 0.0, 11), Some(1.0));
    }
}
