//! gs-props' `GSPropBody.sense`: a knock heard from how sharply a toy's moving part turned, with no contact to ask.
//! Times and thresholds are `f64` as in the script; positions and velocities are `f32`.

use gs_sim_math::{Vec3, clampf};

/// A turn sharper than this (metres a second) is a knock; gravity alone changes far less in a tick.
const SHARP: f64 = 1.6;
/// The part has to have been moving this fast before it.
const MOVING: f64 = 0.9;
/// Seconds before the same toy knocks again.
const QUIET: f64 = 0.12;

/// What one toy remembers between two looks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Knock {
    last: Option<Vec3>,
    velocity: Vec3,
    wait: f64,
}

impl Knock {
    /// Moves the memory on to `at`; the loudness (0.15 to 1) when that was a knock and the toy `hears` one.
    pub fn step(&mut self, at: Vec3, delta: f64, hears: bool) -> Option<f64> {
        self.wait -= delta;
        let last = self.last.replace(at)?;
        let velocity = (at - last).div_scalar(delta);
        let change = f64::from((velocity - self.velocity).length());
        let before = f64::from(self.velocity.length());
        self.velocity = velocity;
        if !hears || self.wait > 0.0 || change <= SHARP || before <= MOVING {
            return None;
        }
        self.wait = QUIET;
        Some(clampf(change / 8.0, 0.15, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_knocks_once() {
        let mut k = Knock::default();
        let at = |x: f32| Vec3::new(x, 0.0, 0.0);
        assert_eq!(k.step(at(0.0), 0.1, true), None);
        assert_eq!(k.step(at(0.4), 0.1, true), None);
        let loud = k.step(at(0.4), 0.1, true).expect("a knock");
        assert!((loud - 0.5).abs() < 1e-6);
        assert_eq!(k.step(at(0.8), 0.1, true), None);
    }

    #[test]
    fn a_toy_without_a_sound_only_remembers() {
        let mut k = Knock::default();
        for x in [0.0, 0.4, 0.4] {
            assert_eq!(k.step(Vec3::new(x, 0.0, 0.0), 0.1, false), None);
        }
    }
}
