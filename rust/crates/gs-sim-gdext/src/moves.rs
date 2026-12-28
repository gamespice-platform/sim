//! A figure's dash, launch and wall jump pose ([`gs_sim_figure::moves`]), in one call per figure per
//! step while it plays one, and one more to give back what it wrote.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::moves::{Bones, Move, apply, carrier};
use gs_sim_figure::traverse::Limb;
use gs_sim_math::{quat_mul, rotation_quaternion};

use crate::figure::{Skel, parents_of, xf};

#[derive(Default)]
struct Rig {
    seen: (i64, i32),
    parents: Vec<i32>,
    bones: Option<Bones>,
    /// The bones a pose may write.
    written: Vec<i32>,
}

impl Rig {
    fn of(skeleton: &Gd<Skeleton3D>, seen: (i64, i32)) -> Self {
        let mut missing = false;
        let mut find = |name: &str| {
            let bone = skeleton.find_bone(name);
            missing |= bone < 0;
            bone
        };
        let limb = |find: &mut dyn FnMut(&str) -> i32, names: [&str; 3], side: &str| Limb {
            upper: find(&format!("{}{side}", names[0])),
            lower: find(&format!("{}{side}", names[1])),
            end: find(&format!("{}{side}", names[2])),
            ..Limb::default()
        };
        let arms = [".L", ".R"].map(|s| limb(&mut find, ["UpperArm", "LowerArm", "Middle1"], s));
        let mut legs = [".L", ".R"].map(|s| limb(&mut find, ["UpperLeg", "LowerLeg", "Foot"], s));
        let [hips, torso, neck] = ["Hips", "Torso", "Neck"].map(&mut find);
        if missing {
            return Self {
                seen,
                ..Self::default()
            };
        }
        let rest = |b: i32| xf(&skeleton.get_bone_global_rest(b));
        let ankle = [0, 1].map(|i| rest(legs[i].end).origin);
        for leg in &mut legs {
            leg.end_local = rest(leg.lower).affine_inverse().xform(rest(leg.end).origin);
            leg.end_rest = rotation_quaternion(&rest(leg.end).rows);
            leg.end_turn = quat_mul(
                gs_sim_figure::quat_inverse(rotation_quaternion(&rest(leg.lower).rows)),
                leg.end_rest,
            );
        }
        let parents = parents_of(skeleton);
        let parent = |b: i32| parents.get(b as usize).copied().unwrap_or(-1);
        let body = carrier(parent, hips, [legs[0].upper, legs[1].upper]);
        let mut written = vec![hips, torso, neck];
        if body != hips {
            written.push(body);
        }
        for l in arms.iter().chain(&legs) {
            written.extend([l.upper, l.lower, l.end]);
        }
        // The gun hand's wrist, where a rig has one between the forearm and the end.
        let wrist = parent(arms[1].end);
        if wrist != arms[1].lower {
            written.push(wrist);
        }
        Self {
            seen,
            parents,
            written,
            bones: Some(Bones {
                body,
                hips,
                torso,
                neck,
                arms,
                legs,
                ankle,
            }),
        }
    }
}

/// One bone's local rotation and position before and after the pose.
struct Kept {
    bone: i32,
    was: (Quaternion, Vector3),
    made: (Quaternion, Vector3),
}

fn local(skeleton: &Gd<Skeleton3D>, bone: i32) -> (Quaternion, Vector3) {
    (
        skeleton.get_bone_pose_rotation(bone),
        skeleton.get_bone_pose_position(bone),
    )
}

/// A pose laid over the clip: the rig found by bone names, and what was written, to give back.
#[derive(Default)]
pub(crate) struct Laid {
    rig: Rig,
    poses: Vec<Option<gs_sim_math::Xform>>,
    rots: Vec<Option<gs_sim_math::Quat>>,
    kept: Vec<Kept>,
}

impl Laid {
    /// Gives back what the last [`Laid::lay`] wrote, where nothing has written over it since.
    pub(crate) fn give_back(&mut self, skeleton: &mut Gd<Skeleton3D>) {
        let seen = (skeleton.instance_id().to_i64(), skeleton.get_bone_count());
        if self.rig.seen != seen {
            self.rig = Rig::of(skeleton, seen);
            self.kept.clear();
        }
        for k in self.kept.drain(..) {
            let now = local(skeleton, k.bone);
            if now.0 == k.made.0 {
                skeleton.set_bone_pose_rotation(k.bone, k.was.0);
            }
            if now.1 == k.made.1 {
                skeleton.set_bone_pose_position(k.bone, k.was.1);
            }
        }
    }

    /// The right hand's end, which a gun hangs from, as it stands (skeleton space); none on a rig not
    /// looked up yet, or without one.
    pub(crate) fn gun_hand(&self, skeleton: &Gd<Skeleton3D>) -> Option<gs_sim_math::Xform> {
        let seen = (skeleton.instance_id().to_i64(), skeleton.get_bone_count());
        let bones = self.rig.bones.as_ref().filter(|_| self.rig.seen == seen)?;
        Some(xf(&skeleton.get_bone_global_pose(bones.arms[1].end)))
    }

    /// Writes `pose` over the bones; nothing on a skeleton without them.
    pub(crate) fn lay(
        &mut self,
        skeleton: &mut Gd<Skeleton3D>,
        pose: impl FnOnce(&mut Skel, &Bones),
    ) {
        let Some(bones) = &self.rig.bones else {
            return;
        };
        self.kept.extend(self.rig.written.iter().map(|&bone| Kept {
            bone,
            was: local(skeleton, bone),
            made: Default::default(),
        }));
        let mut skel = Skel::new(skeleton, &self.rig.parents, &mut self.poses, &mut self.rots);
        pose(&mut skel, bones);
        for k in &mut self.kept {
            k.made = local(skeleton, k.bone);
        }
    }
}

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimMove {
    laid: Laid,
}

#[godot_api]
impl GSSimMove {
    /// Gives back what the last call wrote (where nothing has written over it since), then poses
    /// `skeleton` in move `kind` (0 dash, 1 launch, 2 wall jump) at `weight`. A weight of 0 only
    /// gives back.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_figure: Transform3D,
        kind: i64,
        time: f64,
        weight: f64,
        direction: Vector3,
        strength: f64,
        free_right: bool,
        free_left: bool,
    ) {
        crate::calls::hit("GSSimMove.apply");
        let Some(mut skeleton) = skeleton else {
            return;
        };
        self.laid.give_back(&mut skeleton);
        if weight <= 0.0 || strength <= 0.0 {
            return;
        }
        let m = Move {
            kind: kind as i32,
            time,
            weight,
            direction: gs_sim_math::Vec3::new(direction.x, direction.y, direction.z),
            strength,
            free_right,
            free_left,
        };
        self.laid.lay(&mut skeleton, |pose, bones| {
            apply(pose, bones, &xf(&to_figure), &m);
        });
    }
}
