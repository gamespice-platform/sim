//! `GSSimViewHand`: the first-person hand's finger joints, eased to a grip and posed
//! (gs-player-char `GSViewHand.pose`), as the script does them. Presentation only.

pub(crate) mod build;
use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_arms::{Fingers, PoseXform, Vec3 as V3};

/// One per hand node. It owns the eased curls and spread; the script reads them back when asked.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewHand {
    bones: Vec<i32>,
    fingers: Fingers,
}

#[godot_api]
impl GSSimViewHand {
    /// Takes `skeleton`'s 15 finger joints (thumb first, knuckle to tip) and their rests, all curls at 0.
    #[func]
    fn bind(&mut self, skeleton: Gd<Skeleton3D>, joints: PackedInt32Array) -> bool {
        crate::calls::hit("GSSimViewHand.bind");
        self.bones.clear();
        self.fingers = Fingers::default();
        if joints.len() != 15 {
            godot_error!("GSSimViewHand.bind: 15 joints, got {}", joints.len());
            return false;
        }
        for (i, &bone) in joints.as_slice().iter().enumerate() {
            let rows = skeleton.get_bone_rest(bone).basis.rows;
            self.fingers.rests[i] = PoseXform {
                rows: rows.map(|r| V3::new(r.x, r.y, r.z)),
                origin: V3::default(),
            };
            self.bones.push(bone);
        }
        true
    }

    /// Eases to these curls (degrees per joint) and `spread` by `rate`, and poses the joints when
    /// anything moved. Returns whether it did.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn pose(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        thumb: Vector3,
        index: Vector3,
        middle: Vector3,
        ring: Vector3,
        pinky: Vector3,
        spread: f64,
        rate: f64,
        right: bool,
    ) -> bool {
        crate::calls::hit("GSSimViewHand.pose");
        let want = [thumb, index, middle, ring, pinky].map(|v| V3::new(v.x, v.y, v.z));
        if self.bones.is_empty() || !self.fingers.ease(&want, spread, rate) {
            return false;
        }
        for (&bone, q) in self.bones.iter().zip(self.fingers.rotations(right)) {
            skeleton.set_bone_pose_rotation(bone, Quaternion::new(q[0], q[1], q[2], q[3]));
        }
        true
    }

    /// The curls eased to, a finger each.
    #[func]
    fn curls(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimViewHand.curls");
        self.fingers
            .curls
            .iter()
            .map(|v| Vector3::new(v.x, v.y, v.z))
            .collect()
    }

    /// The spread eased to, degrees.
    #[func]
    fn spread(&self) -> f64 {
        crate::calls::hit("GSSimViewHand.spread");
        self.fingers.spread
    }

    /// The spread and each finger's curls by name, as `GSViewHand.curls` reports them.
    #[func]
    fn curl_map(&self) -> VarDictionary {
        crate::calls::hit("GSSimViewHand.curl_map");
        let at = self.curls();
        let mut out = VarDictionary::new();
        out.set(&StringName::from("spread"), self.fingers.spread);
        for (finger, name) in ["thumb", "index", "middle", "ring", "pinky"]
            .into_iter()
            .enumerate()
        {
            out.set(&StringName::from(name), at[finger]);
        }
        out
    }
}
