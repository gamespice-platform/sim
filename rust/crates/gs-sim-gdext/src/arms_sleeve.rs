//! `GSSimViewArms.sleeve_plane`: `GSPlayerViewArms._sleeve_plane`, the plane each first-person
//! sleeve ends on inside its glove. Presentation only.

use godot::classes::{MeshInstance3D, Node3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_arms::sleeve;

use crate::arms::{GSSimViewArms, pxf};

/// One arm's glove: the hand's node, its skeleton, and the bone, bind and rest height of its mouth.
pub(crate) struct Glove {
    hand: Gd<Node3D>,
    skeleton: Gd<Skeleton3D>,
    bone: i32,
    bind: Transform3D,
    low: f32,
}

#[godot_api(secondary)]
impl GSSimViewArms {
    /// Arm `slot`'s (0 right, 1 left) glove, as `GSViewHand.mouth_parts` gives it. False when there
    /// is no such arm.
    #[func]
    fn sleeve_glove(
        &mut self,
        slot: i64,
        hand: Gd<Node3D>,
        skeleton: Gd<Skeleton3D>,
        bone: i32,
        bind: Transform3D,
        low: f64,
    ) -> bool {
        crate::calls::hit("GSSimViewArms.sleeve_glove");
        let Some(arm) = self.sleeves.get_mut(slot as usize) else {
            return false;
        };
        *arm = Some(Glove {
            hand,
            skeleton,
            bone,
            bind,
            low: low as f32,
        });
        true
    }

    /// The plane arm `slot`'s sleeve ends on in the space of `body` (normal, distance): across the
    /// glove's mouth as posed, `lap` inside it. Zero, which cuts nothing, without a glove.
    #[func]
    fn sleeve_plane(&self, slot: i64, body: Gd<MeshInstance3D>, lap: f64) -> Vector4 {
        crate::calls::hit("GSSimViewArms.sleeve_plane");
        let Some(Some(arm)) = self.sleeves.get(slot as usize) else {
            return Vector4::ZERO;
        };
        if !arm.hand.is_instance_valid() || !arm.skeleton.is_instance_valid() {
            return Vector4::ZERO;
        }
        let pose = pxf(&arm.skeleton.get_bone_global_pose(arm.bone)).mul(&pxf(&arm.bind));
        let mouth = pxf(&arm.hand.get_global_transform()).mul(&pose);
        let frame = pxf(&body.get_global_transform());
        let (normal, w) = sleeve::plane(&mouth, arm.low, &frame, lap);
        Vector4::new(normal.x, normal.y, normal.z, w)
    }
}
