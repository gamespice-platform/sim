//! `GSSimPosedBox`: the world box round a posed skeleton's bones, for a wall probe or a cull that must not
//! use a skinned mesh's bind-pose box. Presentation only: it never feeds the simulation.

use crate::world_hold::{gv, v3, xf};
use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_arms::posed_box;

/// Holds nothing: one instance serves every skeleton.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPosedBox;

#[godot_api]
impl GSSimPosedBox {
    /// The box round every bone of `skeleton` as posed now, in world space, grown by `pad` metres. An empty box for no bones.
    #[func]
    fn world_box(&self, skeleton: Gd<Skeleton3D>, pad: f64) -> Aabb {
        crate::calls::hit("GSSimPosedBox.world_box");
        let world = xf(skeleton.get_global_transform());
        let bones =
            (0..skeleton.get_bone_count()).map(|i| v3(skeleton.get_bone_global_pose(i).origin));
        let b = posed_box(&world, bones, pad as f32);
        Aabb::new(gv(b.position), gv(b.size))
    }
}
