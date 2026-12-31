//! `GSSimFingerEase`: one gun carry's finger and gun-arm ease after its clip, class or draw state
//! changed.
//!
//! The twin of gs-player-char's `GSHumanoidCarryPose.ease_fingers` and `ease_fingers_undrawn`; the
//! kernel is `gs_sim_figure::ease`. This side owns the last drawn rotations, the time left and the
//! loop over the bones; the script tells it when the skeleton is measured, the style changes and
//! time passes. Drawing only.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::ease::FingerEase;
use gs_sim_math::{Quat, Vec3, Xform};

use crate::figure::{Skel, parents_of};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFingerEase {
    ease: FingerEase,
    names: Vec<GString>,
    /// Which of `names` also brings its parent bone (the shoulder).
    upper: i64,
    armed: i64,
    parents: Vec<i32>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
}

#[godot_api]
impl GSSimFingerEase {
    #[constant]
    const API: i64 = 1;

    /// The spine and gun-arm bones eased after the fingers, by name in order; the bone at
    /// [param upper] also brings its parent, if the list does not have it yet.
    #[func]
    fn set_names(&mut self, names: PackedStringArray, upper: i64) {
        crate::calls::hit("GSSimFingerEase.set_names");
        self.names = names.as_slice().to_vec();
        self.upper = upper;
        self.armed = 0;
    }

    /// A skeleton was measured: its gun hand, the finger roots and the finger segments.
    #[func]
    fn measured(&mut self, hand: i32, fingers: PackedInt32Array, segments: PackedInt32Array) {
        crate::calls::hit("GSSimFingerEase.measured");
        let all = [fingers.as_slice(), segments.as_slice()].concat();
        self.ease.measured(hand, &all);
    }

    /// The gun is of another class: eased like a new clip.
    #[func]
    pub(crate) fn restyled(&mut self) {
        crate::calls::hit("GSSimFingerEase.restyled");
        self.ease.restyled();
    }

    /// Forgets the last pose and the time left (a figure drawn again after a gap).
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimFingerEase.reset");
        self.ease.reset();
    }

    /// [param delta] seconds on; [param out] when the carry has eased out.
    #[func]
    pub(crate) fn step(&mut self, delta: f64, out: bool) {
        crate::calls::hit("GSSimFingerEase.step");
        self.ease.step(delta, out);
    }

    /// Eases this frame's pose and keeps it. [param drawn] says whether the carry drew the arm, for
    /// the clip with instance id [param animation]. Returns the support grip moved with the gun hand
    /// ([param grip] as it was if the hand did not turn), and in `w` 1.0 if the gun arm was turned.
    #[func]
    pub(crate) fn ease(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        drawn: bool,
        animation: i64,
        grip: Vector3,
    ) -> Vector4 {
        crate::calls::hit("GSSimFingerEase.ease");
        let Some(mut skeleton) = skeleton else {
            return Vector4::new(grip.x, grip.y, grip.z, 0.0);
        };
        let id = skeleton.instance_id().to_i64();
        let bones = skeleton.get_bone_count();
        if id != self.armed || self.parents.len() != bones as usize {
            self.armed = id;
            self.parents = parents_of(&skeleton);
            self.ease.set_arm(self.arm_of(&skeleton));
        }
        let mut pose = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        let (out, turned) = self.ease.ease(
            &mut pose,
            bones,
            drawn.then_some(animation),
            Vec3::new(grip.x, grip.y, grip.z),
        );
        Vector4::new(out.x, out.y, out.z, f32::from(u8::from(turned)))
    }

    fn arm_of(&self, skeleton: &Gd<Skeleton3D>) -> Vec<i32> {
        let mut arm = Vec::new();
        for (i, name) in self.names.iter().enumerate() {
            let bone = skeleton.find_bone(name);
            if bone < 0 {
                continue;
            }
            arm.push(bone);
            if i as i64 == self.upper {
                let parent = skeleton.get_bone_parent(bone);
                if parent >= 0 && !arm.contains(&parent) {
                    arm.push(parent);
                }
            }
        }
        arm
    }
}
