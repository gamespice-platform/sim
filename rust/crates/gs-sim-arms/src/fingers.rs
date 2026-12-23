//! The first-person hand's fingers (gs-player-char `GSViewHand.pose`): five curls and a spread eased
//! toward a grip, and the joint rotations they make.

use gs_sim_math::{Quat, Vec3, Xform, clampf, lerp_f32, rotation_quaternion};

use crate::deg_to_rad;

/// A hand's eased grip and its joints' rests (thumb first, knuckle to tip).
#[derive(Clone, Debug)]
pub struct Fingers {
    pub rests: [Xform; 15],
    /// Degrees per joint.
    pub curls: [Vec3; 5],
    pub spread: f64,
    posed: bool,
}

impl Default for Fingers {
    fn default() -> Self {
        Self {
            rests: [Xform::IDENTITY; 15],
            curls: [Vec3::default(); 5],
            spread: 0.0,
            posed: false,
        }
    }
}

impl Fingers {
    /// Eases toward `want` and `spread` by `rate` (1: at once); whether the joints have to be posed again.
    pub fn ease(&mut self, want: &[Vec3; 5], spread: f64, rate: f64) -> bool {
        let t = clampf(rate, 0.0, 1.0);
        let was = (self.curls, self.spread);
        self.spread += (spread - self.spread) * t;
        let w = t as f32;
        for (c, to) in self.curls.iter_mut().zip(want) {
            *c = Vec3::new(
                lerp_f32(c.x, to.x, w),
                lerp_f32(c.y, to.y, w),
                lerp_f32(c.z, to.z, w),
            );
        }
        let moved = !self.posed || was != (self.curls, self.spread);
        self.posed = true;
        moved
    }

    /// Every joint's local rotation, in [`Fingers::rests`]' order.
    pub fn rotations(&self, right: bool) -> [Quat; 15] {
        let turn =
            |axis: Vec3, degrees: f64| Xform::from_axis_angle(axis, deg_to_rad(degrees) as f32);
        std::array::from_fn(|i| {
            let (f, j) = (i / 3, i % 3);
            let c = self.curls[f];
            let mut bend = turn(Vec3::new(1.0, 0.0, 0.0), [c.x, c.y, c.z][j] as f64);
            if j == 0 && f > 0 {
                let fan = self.spread * (f as f64 - 2.0) / 2.0;
                bend = turn(Vec3::new(0.0, 0.0, 1.0), if right { fan } else { -fan }).mul(&bend);
            }
            rotation_quaternion(&self.rests[i].mul(&bend).rows)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_grip_poses_once() {
        let mut hand = Fingers::default();
        let want = [Vec3::new(30.0, 20.0, 10.0); 5];
        assert!(hand.ease(&want, 4.0, 1.0));
        assert!(!hand.ease(&want, 4.0, 1.0));
        assert_eq!(hand.curls, want);
    }

    #[test]
    fn the_spread_fans_the_other_way_on_the_other_hand() {
        let mut hand = Fingers::default();
        hand.ease(&[Vec3::default(); 5], 10.0, 1.0);
        let (right, left) = (hand.rotations(true), hand.rotations(false));
        assert!(right[3][2] < 0.0 && left[3][2] > 0.0);
        assert_eq!(right[6], [0.0, 0.0, 0.0, 1.0]);
    }
}
