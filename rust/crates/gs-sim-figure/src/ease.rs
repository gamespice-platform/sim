//! The finger and gun-arm ease of gs-player-char's `GSHumanoidCarryPose` (`ease_fingers`,
//! `ease_fingers_undrawn`): the pose drawn last frame is kept, and after the clip, the weapon class
//! or the carry itself changed the bones slerp from it to the new pose over [`FINGER_EASE`] seconds.
//! Order and precision are the script's: the clock and the weight in `f64`, rotations in `f32`.

use gs_sim_math::{Quat, Vec3, quat_slerp};

use crate::{Pose, global_pose};

/// `GSHumanoidCarryPose.FINGER_EASE`, seconds.
pub const FINGER_EASE: f64 = 0.15;

/// GDScript's `smoothstep(0.0, 1.0, s)`.
fn smooth(s: f64) -> f64 {
    let s = s.clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// One carry's ease: the bones it eases, their rotations as last drawn, and the time left.
#[derive(Default, Debug)]
pub struct FingerEase {
    hand: i32,
    fingers: Vec<i32>,
    arm: Vec<i32>,
    last: Vec<Quat>,
    left: f64,
    drawn: bool,
    animation: i64,
}

impl FingerEase {
    /// The gun hand and the finger bones (roots, then segments) of a skeleton just measured. The
    /// last pose is kept, as the script keeps it.
    pub fn measured(&mut self, hand: i32, fingers: &[i32]) {
        self.hand = hand;
        self.fingers.clear();
        self.fingers.extend_from_slice(fingers);
    }

    /// The spine and gun-arm bones eased after the fingers.
    pub fn set_arm(&mut self, arm: Vec<i32>) {
        self.arm = arm;
    }

    /// Another weapon class: eased like a new clip.
    pub fn restyled(&mut self) {
        if !self.last.is_empty() {
            self.left = FINGER_EASE;
        }
    }

    /// Nothing left to ease, nothing to ease from.
    pub fn reset(&mut self) {
        self.left = 0.0;
        self.last.clear();
    }

    /// `delta` seconds on; `out` when the carry has eased out, which forgets the last pose.
    pub fn step(&mut self, delta: f64, out: bool) {
        self.left = (self.left - delta).max(0.0);
        if out {
            self.last.clear();
        }
    }

    /// Eases the pose of a frame that drew the arm (`Some(animation)`, the clip's id) or did not
    /// (`None`), then keeps it. Returns the support grip, moved with the gun hand, and whether the
    /// spine and gun arm were turned.
    pub fn ease<P: Pose>(
        &mut self,
        p: &mut P,
        bones: i32,
        animation: Option<i64>,
        grip: Vec3,
    ) -> (Vec3, bool) {
        let count = self.fingers.len() + self.arm.len();
        if let Some(animation) = animation {
            if animation != self.animation || !self.drawn {
                self.left = if self.last.is_empty() {
                    0.0
                } else {
                    FINGER_EASE
                };
                self.animation = animation;
            }
            self.drawn = true;
        } else {
            if self.last.is_empty() || self.last.len() != count {
                self.drawn = false;
                return (grip, false);
            }
            if self.drawn {
                self.drawn = false;
                self.left = FINGER_EASE;
            }
        }
        let out = self.turn(p, bones, grip);
        self.last.clear();
        self.last
            .extend(self.fingers.iter().chain(&self.arm).map(|&b| p.rot(b)));
        out
    }

    fn turn<P: Pose>(&self, p: &mut P, bones: i32, grip: Vec3) -> (Vec3, bool) {
        if self.left <= 0.0 || self.last.len() != self.fingers.len() + self.arm.len() {
            return (grip, false);
        }
        let t = smooth(1.0 - self.left / FINGER_EASE) as f32;
        let finite = grip.x.is_finite() && grip.y.is_finite() && grip.z.is_finite();
        let ride = self.hand >= 0 && self.hand < bones && finite;
        let from = ride.then(|| global_pose(p, self.hand));
        for (&bone, &last) in self.fingers.iter().chain(&self.arm).zip(&self.last) {
            let q = quat_slerp(last, p.rot(bone), t);
            p.set_rot(bone, q);
        }
        let grip = from.map_or(grip, |from| {
            global_pose(p, self.hand).xform(from.affine_inverse().xform(grip))
        });
        (grip, !self.arm.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gs_sim_math::Xform;

    /// Bone 0 is the arm, 1 the hand, 2 a finger; only rotations change.
    struct Bones(Vec<Quat>);

    impl Pose for Bones {
        fn parent(&self, bone: i32) -> i32 {
            bone - 1
        }
        fn pose(&self, _bone: i32) -> Xform {
            Xform::IDENTITY
        }
        fn rot(&self, bone: i32) -> Quat {
            self.0[bone as usize]
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.0[bone as usize] = q;
        }
        fn set_pos(&mut self, _bone: i32, _v: Vec3) {}
    }

    const A: Quat = [0.0, 0.0, 0.0, 1.0];
    const B: Quat = [0.0, 1.0, 0.0, 0.0];
    const GRIP: Vec3 = Vec3::new(1.0, 2.0, 3.0);

    fn eased() -> FingerEase {
        let mut e = FingerEase::default();
        e.measured(1, &[2]);
        e.set_arm(vec![0]);
        e
    }

    #[test]
    fn first_frame_is_the_clips() {
        let mut e = eased();
        let mut p = Bones(vec![A; 3]);
        assert_eq!(e.ease(&mut p, 3, Some(7), GRIP), (GRIP, false));
        assert_eq!(p.0, vec![A; 3]);
    }

    #[test]
    fn a_new_clip_starts_at_the_last_pose_and_lands() {
        let mut e = eased();
        e.ease(&mut Bones(vec![A; 3]), 3, Some(7), GRIP);
        let mut p = Bones(vec![B; 3]);
        assert!(e.ease(&mut p, 3, Some(8), GRIP).1);
        assert_eq!(p.0, vec![A, B, A], "the hand is not eased by itself");
        e.step(FINGER_EASE / 2.0, false);
        let mut p = Bones(vec![B; 3]);
        assert!(e.ease(&mut p, 3, Some(8), GRIP).1);
        assert!(p.0[2] != A && p.0[2] != B);
        e.step(FINGER_EASE, false);
        let mut p = Bones(vec![B; 3]);
        assert!(!e.ease(&mut p, 3, Some(8), GRIP).1);
        assert_eq!(p.0, vec![B; 3]);
    }

    #[test]
    fn an_undrawn_arm_eases_out_once_and_costs_nothing_after() {
        let mut e = eased();
        assert!(!e.ease(&mut Bones(vec![A; 3]), 3, None, GRIP).1);
        e.ease(&mut Bones(vec![A; 3]), 3, Some(7), GRIP);
        let mut p = Bones(vec![B; 3]);
        assert!(e.ease(&mut p, 3, None, GRIP).1);
        assert_eq!(p.0[2], A);
        e.step(0.01, true);
        let mut p = Bones(vec![B; 3]);
        assert!(!e.ease(&mut p, 3, None, GRIP).1);
        assert_eq!(p.0, vec![B; 3]);
    }

    #[test]
    fn a_restyle_eases_only_from_a_drawn_pose() {
        let mut e = eased();
        e.restyled();
        assert_eq!(e.left, 0.0);
        e.ease(&mut Bones(vec![A; 3]), 3, Some(7), GRIP);
        e.restyled();
        assert_eq!(e.left, FINGER_EASE);
        e.reset();
        assert!(e.last.is_empty() && e.left == 0.0);
    }
}
