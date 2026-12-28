//! `ZzHeadScale`: shrinks the head bone (and the hair skinned to it) after the clip has posed it.

use godot::classes::{ISkeletonModifier3D, SkeletonModifier3D};
use godot::prelude::*;

const HEAD_BONE: &str = "Head";
/// Below this a head is already hidden (your own body in first person): left alone.
const HIDDEN_BELOW: f32 = 0.5;

/// A modifier, because the clip keys the bone every frame.
#[derive(GodotClass)]
#[class(base = SkeletonModifier3D, init)]
pub struct GSSimZzHeadScale {
    #[var]
    #[init(val = 0.82)]
    factor: f64,
    _base: Base<SkeletonModifier3D>,
}

#[godot_api]
impl ISkeletonModifier3D for GSSimZzHeadScale {
    fn process_modification(&mut self) {
        let Some(mut skeleton) = self.base().get_skeleton() else {
            return;
        };
        let bone = skeleton.find_bone(HEAD_BONE);
        if bone < 0 {
            return;
        }
        let current = skeleton.get_bone_pose_scale(bone);
        if current.x < HIDDEN_BELOW {
            return;
        }
        skeleton.set_bone_pose_scale(bone, current * self.factor as f32);
    }
}
