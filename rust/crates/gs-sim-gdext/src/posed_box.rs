//! `GSSimPosedBox`: the world box round a posed skeleton's bones, for a wall probe or a cull that must not
//! use a skinned mesh's bind-pose box. Presentation only: it never feeds the simulation.

use crate::world_hold::{gv, v3, xf};
use godot::classes::{MeshInstance3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_arms::{Aabb as Box3, merge, posed_box, xform_box};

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
        let b = bones_box(&skeleton, pad);
        Aabb::new(gv(b.position), gv(b.size))
    }

    /// One world box round every mesh of `meshes` that has a mesh and is visible in the tree: a skinned one round its
    /// posed bones grown by `pad` metres, any other by its own box. A size of -1 on every axis when none is drawn.
    #[func]
    fn drawn_box(&self, meshes: Array<Gd<MeshInstance3D>>, pad: f64) -> Aabb {
        crate::calls::hit("GSSimPosedBox.drawn_box");
        let mut whole: Option<Box3> = None;
        for mesh in meshes.iter_shared() {
            if mesh.get_mesh().is_none() || !mesh.is_visible_in_tree() {
                continue;
            }
            let skeleton = mesh
                .get_skin()
                .and_then(|_| mesh.try_get_node_as::<Skeleton3D>(&mesh.get_skeleton_path()))
                .filter(|s| s.get_bone_count() > 0);
            let one = match skeleton {
                Some(skeleton) => bones_box(&skeleton, pad),
                None => {
                    let own = mesh.get_aabb();
                    let own = Box3 {
                        position: v3(own.position),
                        size: v3(own.size),
                    };
                    xform_box(&xf(mesh.get_global_transform()), &own)
                }
            };
            whole = Some(whole.map_or(one, |w| merge(&w, &one)));
        }
        match whole {
            Some(b) => Aabb::new(gv(b.position), gv(b.size)),
            None => Aabb::new(Vector3::ZERO, -Vector3::ONE),
        }
    }
}

fn bones_box(skeleton: &Gd<Skeleton3D>, pad: f64) -> Box3 {
    let world = xf(skeleton.get_global_transform());
    let bones = (0..skeleton.get_bone_count()).map(|i| v3(skeleton.get_bone_global_pose(i).origin));
    posed_box(&world, bones, pad as f32)
}
