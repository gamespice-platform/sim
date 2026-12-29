//! How a stride takes a standing foot over and how high a foot that travels passes over the floor.

use crate::{Legs, smoothstep};
use gs_sim_math::{Vec3, maxf};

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
/// A held foot its clip moves forward this much faster than the body, metres a second, has begun its swing. A clip
/// blended in from standing lifts it only later: held until then it is dragged a whole step along the floor.
const SWINGS_OFF: f64 = 0.5;

/// The stride's last frame, to tell a foot that swings from one the body leaves behind.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Gait {
    /// Where the body was, in the world; none before a stride's second frame.
    pub body: Option<Vec3>,
    /// Each ankle as posed, from the body.
    ankles: [Vec3; 2],
    /// Which feet swung off their hold while low.
    pub swung: [bool; 2],
}

impl Legs {
    /// Whether foot `k` has left its hold because the pose, `ankle` in the world, swings it forward past `body`; true
    /// until it stops doing so. Only with [`StepTune::keep`], and never for a body that stays where it is.
    pub(crate) fn swings_off(&mut self, k: usize, ankle: Vec3, body: Vec3, dt: f64) -> bool {
        let from = ankle - body;
        let was = std::mem::replace(&mut self.gait.ankles[k], from);
        let ahead = self.gait.body.map_or(Vec3::default(), |b| {
            Vec3::new(body.x - b.x, 0.0, body.z - b.z)
        });
        let went = ahead.length() as f64;
        self.gait.swung[k] = self.step.keep
            && went > SWINGS_OFF * dt
            && (self.holds[k].is_some() || self.gait.swung[k])
            && (from - was).dot(ahead) as f64 / went > SWINGS_OFF * dt;
        self.gait.swung[k]
    }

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

    #[test]
    fn a_held_foot_leaves_its_hold_once_the_pose_swings_it_past_the_body() {
        let run = |keep: bool, body: f32, foot: f32| {
            let mut legs = Legs::default();
            legs.set_step(StepTune {
                clearance: 0.0,
                keep,
            });
            legs.holds[0] = Some(Vec3::default());
            let mut off = false;
            for n in 0..4 {
                let to = Vec3::new(0.0, 0.0, -body * n as f32 / 60.0);
                let ankle = Vec3::new(0.0, 0.1, -foot * n as f32 / 60.0);
                off = legs.swings_off(0, ankle, to, 1.0 / 60.0);
                legs.gait.body = Some(to);
            }
            off
        };
        assert!(run(true, 1.0, 3.0));
        assert!(!run(true, 1.0, 0.0), "the body leaves it behind");
        assert!(!run(true, 1.0, 1.2), "it goes along with the body");
        assert!(!run(true, 0.0, 3.0), "a body on the spot");
        assert!(!run(false, 1.0, 3.0), "off");
    }
}
