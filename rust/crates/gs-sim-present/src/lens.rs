//! How far a kill replay's lens is held off the wall behind its eye: at once when a wall comes nearer, eased back when
//! it goes (Fatal Contact's `fc_kill_pov_view.gd` `_clear_lens`).

use gs_sim_math::Vec3;

/// `Vector3.move_toward`.
pub fn move_toward(from: Vec3, to: Vec3, step: f64) -> Vec3 {
    let way = to - from;
    let length = way.length();
    let step = step as f32;
    if length <= step || length < 0.00001 {
        return to;
    }
    let part = |a: f32, w: f32| a + w / length * step;
    Vec3::new(
        part(from.x, way.x),
        part(from.y, way.y),
        part(from.z, way.z),
    )
}

/// The lens offset kept between frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct Push {
    pub now: Vec3,
}

impl Push {
    /// The offset this frame, `step` being the one that clears the wall now.
    pub fn step(&mut self, step: Vec3, speed: f64, delta: f64) -> Vec3 {
        self.now = if step.length() >= self.now.length() {
            step
        } else {
            move_toward(self.now, step, speed * delta)
        };
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_pushes_at_once_and_lets_go_slowly() {
        let mut push = Push::default();
        let far = Vec3::new(0.6, 0.0, 0.0);
        let none = Vec3::new(0.0, 0.0, 0.0);
        assert_eq!(push.step(far, 6.0, 0.01), far);
        assert!((push.step(none, 6.0, 0.01).x - 0.54).abs() < 1e-6);
        assert_eq!(push.step(none, 6.0, 1.0), none);
    }
}
