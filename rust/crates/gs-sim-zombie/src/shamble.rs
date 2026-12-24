//! What a drawn zombie's gait does over the clip, before its feet are planted: the shamble's stoop,
//! sway and dragged leg, a run's lean, arms tucked to the ribs.
//!
//! The twin of `ZzZombieView._pose_shamble`, `_lean_run` and `_tuck_arms`, bone by bone in the
//! script's order. Angles are worked out in `f64` and rounded once where the script hands them to
//! the engine.

use std::f64::consts::TAU;

use gs_sim_figure::{Pose, global_pose, quat_axis_angle};
use gs_sim_math::{Quat, Vec3, Xform, orthonormalized, quat_mul, quat_slerp, rotation_quaternion};

const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const BACK: Vec3 = Vec3::new(0.0, 0.0, 1.0);
const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// `CMP_EPSILON`, what `is_zero_approx` allows.
const EPSILON: f64 = 0.00001;

/// The bones the gait turns, -1 for one the body lacks. Pairs are left then right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bones {
    /// Abdomen, torso and head as `_pitch` finds them.
    pub spine: [i32; 3],
    /// Torso, hips and head of the body's own bones only.
    pub torso: i32,
    pub hips: i32,
    pub head: i32,
    pub upper_leg: [i32; 2],
    pub lower_leg: [i32; 2],
    pub foot: [i32; 2],
    pub upper_arm: [i32; 2],
    pub lower_arm: [i32; 2],
}

/// The rest rotations of the bones pulled back toward them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rests {
    pub upper_leg: [Quat; 2],
    pub lower_leg: [Quat; 2],
    pub hips: Quat,
}

/// The look's `shamble` numbers, and its `tuck`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Numbers {
    pub stoop: f64,
    pub head: f64,
    pub arms: f64,
    pub hang: f64,
    pub trail: f64,
    pub sway: f64,
    pub hip: f64,
    pub lurch: f64,
    pub tuck: f64,
}

/// One frame of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// How much of the shamble is on, 0 to 1.
    pub shamble: f64,
    /// Where in the clip the body is, 0 to 1.
    pub phase: f64,
    /// The share of the clip's leg swing kept.
    pub stride: f64,
    pub variant: i64,
    /// The run's lean, 0 when it does not run.
    pub lean: f64,
    /// A gait whose arms are tucked.
    pub tucked: bool,
}

/// A body's gait as measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gait {
    pub bones: Bones,
    pub rests: Rests,
    pub numbers: Numbers,
}

impl Gait {
    /// The three over the clip's pose, in `_pose`'s order.
    pub fn apply<P: Pose>(&self, p: &mut P, frame: &Frame) {
        if frame.shamble > 0.01 {
            self.shamble(p, frame);
        }
        if frame.lean >= 0.01 {
            for (bone, share) in self.bones.spine.into_iter().zip([0.45, 0.5, -0.75]) {
                pitch(p, bone, share * frame.lean);
            }
        }
        let tuck = self.numbers.tuck;
        if frame.tucked && tuck.abs() >= EPSILON {
            roll(p, self.bones.upper_arm[0], -tuck);
            roll(p, self.bones.upper_arm[1], tuck);
        }
    }

    fn shamble<P: Pose>(&self, p: &mut P, frame: &Frame) {
        let (b, n, k) = (&self.bones, &self.numbers, frame.shamble);
        let turn = frame.phase * TAU;
        let step = turn.sin();
        // The dragged side: the left for a variant with its second bit, else the right.
        let drag = usize::from(frame.variant & 2 == 0);
        let reach = frame.variant & 1 != 0;
        let swing = 1.0 + (frame.stride - 1.0) * k;

        for side in 0..2 {
            damp(p, b.upper_leg[side], self.rests.upper_leg[side], swing);
            damp(p, b.lower_leg[side], self.rests.lower_leg[side], 1.6);
        }

        pitch(p, b.spine[0], 0.8 * n.stoop * k);
        pitch(p, b.spine[1], n.stoop * k);
        pitch(p, b.spine[2], n.head * k);
        roll(p, b.torso, step * n.sway * k);

        if b.hips >= 0 {
            let good = if drag == 1 { 1.0 } else { -1.0 };
            let dip = n.hip * ((turn + n.lurch).sin() * 0.7 + 0.5 * good) * k;
            // The clip does not key the hips: from rest, or the roll piles up.
            p.set_rot(b.hips, self.rests.hips);
            roll(p, b.hips, dip);
        }
        if b.head >= 0 {
            let loll = (0.3 * k) * (turn * 0.5 + frame.variant as f64).sin();
            let turned = quat_mul(quat_axis_angle(FORWARD, loll as f32), p.rot(b.head));
            p.set_rot(b.head, turned);
        }

        let (upper, lower) = if reach { (n.arms, 0.3) } else { (n.hang, 0.1) };
        for side in 0..2 {
            pitch(p, b.upper_arm[side], upper * k);
            pitch(p, b.lower_arm[side], lower * k);
        }

        pitch(p, b.upper_leg[drag], -0.2 * k);
        pitch(p, b.lower_leg[drag], n.trail * k * (0.75 + 0.25 * step));
        pitch(p, b.foot[drag], 0.3 * k);
    }
}

/// `_damp`: the bone's pose pulled back toward its rest, `keep` 1 leaving it alone.
fn damp<P: Pose>(p: &mut P, bone: i32, rest: Quat, keep: f64) {
    if bone >= 0 {
        let kept = quat_slerp(rest, p.rot(bone), keep as f32);
        p.set_rot(bone, kept);
    }
}

/// `_pitch_index`: about the body's own right axis, forward for a positive `angle`.
pub fn pitch<P: Pose>(p: &mut P, bone: i32, angle: f64) {
    turn(p, bone, RIGHT, -angle);
}

/// `_roll_index`: about the body's own back axis.
pub fn roll<P: Pose>(p: &mut P, bone: i32, angle: f64) {
    turn(p, bone, BACK, angle);
}

fn turn<P: Pose>(p: &mut P, bone: i32, axis: Vec3, angle: f64) {
    if bone < 0 {
        return;
    }
    let square = |x: Xform| Xform {
        rows: orthonormalized(&x.rows),
        origin: Vec3::default(),
    };
    let parent = square(global_pose(p, p.parent(bone)));
    let global = square(global_pose(p, bone));
    let local = parent
        .affine_inverse()
        .mul(&Xform::from_axis_angle(axis, angle as f32))
        .mul(&global);
    p.set_rot(bone, rotation_quaternion(&orthonormalized(&local.rows)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gs_sim_math::basis_from_quat;

    const STILL: Quat = [0.0, 0.0, 0.0, 1.0];

    /// Parent and rotation per bone, every bone a unit above its parent.
    struct Rig(Vec<(i32, Quat)>);

    impl Pose for Rig {
        fn parent(&self, bone: i32) -> i32 {
            usize::try_from(bone).map_or(-1, |b| self.0[b].0)
        }
        fn pose(&self, bone: i32) -> Xform {
            Xform {
                rows: basis_from_quat(self.rot(bone)),
                origin: Vec3::new(0.0, 1.0, 0.0),
            }
        }
        fn rot(&self, bone: i32) -> Quat {
            self.0[bone as usize].1
        }
        fn set_rot(&mut self, bone: i32, q: Quat) {
            self.0[bone as usize].1 = q;
        }
        fn set_pos(&mut self, _bone: i32, _v: Vec3) {}
    }

    /// Hips, abdomen, torso, head, then upper leg, lower leg, foot, upper arm, lower arm by side.
    fn rig() -> Rig {
        let parents = [-1, 0, 1, 2, 0, 0, 4, 5, 6, 7, 2, 2, 10, 11];
        Rig(parents.into_iter().map(|b| (b, STILL)).collect())
    }

    fn gait() -> Gait {
        Gait {
            bones: Bones {
                spine: [1, 2, 3],
                torso: 2,
                hips: 0,
                head: 3,
                upper_leg: [4, 5],
                lower_leg: [6, 7],
                foot: [8, 9],
                upper_arm: [10, 11],
                lower_arm: [12, 13],
            },
            rests: Rests {
                upper_leg: [STILL; 2],
                lower_leg: [STILL; 2],
                hips: STILL,
            },
            numbers: Numbers {
                stoop: 0.2,
                head: 0.3,
                arms: -0.4,
                hang: -1.2,
                trail: 0.5,
                sway: 0.14,
                hip: 0.12,
                lurch: 0.3,
                tuck: 0.0,
            },
        }
    }

    /// The turn about x a bone has over its parent.
    fn about_x(rig: &Rig, bone: usize) -> f32 {
        let q = rig.0[bone].1;
        2.0 * q[0].atan2(q[3])
    }

    #[test]
    fn a_pitch_is_about_the_bodys_axis_whatever_the_bones_is() {
        let mut p = rig();
        // The parent turned a quarter about y: the body's right is another axis of the bone's own.
        let quarter = quat_axis_angle(Vec3::new(0.0, 1.0, 0.0), std::f32::consts::FRAC_PI_2);
        p.set_rot(0, quarter);
        pitch(&mut p, 1, 0.3);
        let up = global_pose(&p, 1).basis_xform(Vec3::new(0.0, 1.0, 0.0));
        assert!((up.z + 0.3f32.sin()).abs() < 1e-5, "{up:?}");
        assert!(up.x.abs() < 1e-5, "{up:?}");
    }

    #[test]
    fn a_still_frame_leaves_every_bone_alone() {
        let mut p = rig();
        gait().apply(&mut p, &Frame::default());
        assert!(p.0.iter().all(|&(_, q)| q == STILL));
    }

    #[test]
    fn the_variant_picks_the_dragged_leg_and_the_arms() {
        // Level hips: their roll would tilt the axis the foot is measured about.
        let mut level = gait();
        level.numbers.hip = 0.0;
        for (variant, dragged, free) in [(0, 9, 8), (2, 8, 9)] {
            let mut p = rig();
            let frame = Frame {
                shamble: 1.0,
                stride: 0.4,
                variant,
                ..Frame::default()
            };
            level.apply(&mut p, &frame);
            assert!((about_x(&p, dragged) + 0.3).abs() < 1e-4);
            assert!(about_x(&p, free).abs() < 1e-6);
        }
        let arm = |variant| {
            let mut p = rig();
            let frame = Frame {
                shamble: 1.0,
                stride: 0.4,
                variant,
                ..Frame::default()
            };
            gait().apply(&mut p, &frame);
            about_x(&p, 12)
        };
        assert!((arm(1) + 0.3).abs() < 0.02 && (arm(0) + 0.1).abs() < 0.02);
    }

    #[test]
    fn the_hips_do_not_pile_up_over_frames() {
        let (mut p, gait) = (rig(), gait());
        let frame = Frame {
            shamble: 1.0,
            phase: 0.2,
            stride: 0.4,
            ..Frame::default()
        };
        gait.apply(&mut p, &frame);
        let once = p.0[0].1;
        gait.apply(&mut p, &frame);
        assert_eq!(p.0[0].1, once);
    }

    #[test]
    fn a_run_leans_and_a_tuck_brings_both_arms_in() {
        let mut p = rig();
        let mut gait = gait();
        gait.numbers.tuck = 0.2;
        let frame = Frame {
            lean: 0.4,
            tucked: true,
            ..Frame::default()
        };
        gait.apply(&mut p, &frame);
        assert!((about_x(&p, 1) + 0.18).abs() < 1e-5);
        assert!((about_x(&p, 3) - 0.3).abs() < 1e-5);
        let (left, right) = (p.0[10].1, p.0[11].1);
        assert!((left[2] + right[2]).abs() < 1e-6 && left[2] < 0.0);
    }

    #[test]
    fn a_body_without_the_bones_is_left_alone() {
        let mut p = rig();
        let mut gait = gait();
        gait.bones = Bones {
            spine: [-1; 3],
            torso: -1,
            hips: -1,
            head: -1,
            upper_leg: [-1; 2],
            lower_leg: [-1; 2],
            foot: [-1; 2],
            upper_arm: [-1; 2],
            lower_arm: [-1; 2],
        };
        let frame = Frame {
            shamble: 1.0,
            lean: 1.0,
            ..Frame::default()
        };
        gait.apply(&mut p, &frame);
        assert!(p.0.iter().all(|&(_, q)| q == STILL));
    }
}
