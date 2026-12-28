//! How a stride takes a standing foot over and how high a foot that travels passes over the floor.

use crate::{Legs, smoothstep};
use gs_sim_math::maxf;

/// What a stride does with its feet beside holding them; all off at the start.
#[derive(Clone, Copy, Debug, Default)]
pub struct StepTune {
    /// A foot that travels across the floor without being planted passes this high over it, metres. 0: as posed.
    pub clearance: f64,
    /// A foot standing when the body strides off is held where it stands until its clip lifts it, and one down when
    /// the body stops stays where the stride left it.
    pub keep: bool,
}

/// Seconds a foot takes up to its clearance, and back down onto the pose.
const CLEAR_SECONDS: f64 = 0.06;
/// A foot at this many times the planting speed has the whole clearance.
const CLEAR_SPEED: f64 = 3.0;

impl Legs {
    /// Sets [`StepTune`].
    pub fn set_step(&mut self, tune: StepTune) {
        self.step = tune;
        self.cleared = [0.0; 2];
    }

    /// How far foot `k` is lifted this frame, metres: `low` over the floor and moving `flat` m/s as posed.
    pub(crate) fn clear_step(
        &mut self,
        k: usize,
        planted: bool,
        low: f64,
        flat: f64,
        settle: f64,
        dt: f64,
    ) -> f64 {
        if self.step.clearance <= 0.0 {
            return 0.0;
        }
        let to = if planted || !flat.is_finite() {
            0.0
        } else {
            smoothstep(settle, settle * CLEAR_SPEED, flat)
        };
        let by = dt / CLEAR_SECONDS;
        self.cleared[k] += (to - self.cleared[k]).clamp(-by, by);
        self.cleared[k] * maxf(self.step.clearance - low, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_travelling_foot_clears_the_floor_and_a_planted_one_stands_on_it() {
        let mut legs = Legs::default();
        let up = |legs: &mut Legs, planted, low, flat| {
            (0..10)
                .map(|_| legs.clear_step(0, planted, low, flat, 1.0, 1.0 / 60.0))
                .fold(0.0, |_, y| y)
        };
        assert_eq!(up(&mut legs, false, 0.01, 4.0), 0.0);
        legs.set_step(StepTune {
            clearance: 0.05,
            keep: true,
        });
        assert!((up(&mut legs, false, 0.01, 4.0) - 0.04).abs() < 1e-9);
        assert_eq!(up(&mut legs, false, 0.08, 4.0), 0.0);
        assert!(up(&mut legs, true, 0.01, 4.0).abs() < 1e-9);
        assert!(up(&mut legs, false, 0.01, 0.5).abs() < 1e-9);
    }
}
