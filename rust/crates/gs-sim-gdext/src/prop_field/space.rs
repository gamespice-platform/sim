//! What stands between a prop and a blast or the wind.

use godot::classes::{PhysicsRayQueryParameters3D, RigidBody3D};
use godot::prelude::*;

/// Loose bodies one look goes through before it counts as blocked.
const THROUGH: usize = 8;
/// How far upwind a wall shelters a prop, in metres.
const SHELTER: f32 = 12.0;

#[derive(Default)]
pub(super) struct Look {
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
}

impl Look {
    /// Whether nothing solid is between; loose bodies do not count, for they fly too.
    pub fn sees(&mut self, body: &Gd<RigidBody3D>, from: Vector3, to: Vector3, walls: u32) -> bool {
        let space = body.get_world_3d().and_then(|w| w.get_direct_space_state());
        let Some(mut space) = space else {
            return true;
        };
        let ray = self
            .ray
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        ray.set_from(from);
        ray.set_to(to);
        ray.set_collision_mask(walls);
        let mut skip: Array<Rid> = Array::new();
        skip.push(body.get_rid());
        for _ in 0..THROUGH {
            ray.set_exclude(&skip);
            let hit = space.intersect_ray(&*ray);
            let Some(collider) = hit.get("collider") else {
                return true;
            };
            match collider.try_to::<Gd<RigidBody3D>>() {
                Ok(loose) if !loose.is_freeze_enabled() || loose.has_meta("phys_prop") => {
                    skip.push(loose.get_rid());
                }
                _ => return false,
            }
        }
        false
    }

    /// Whether the wind reaches it: nothing upwind of it and above.
    pub fn open(&mut self, body: &Gd<RigidBody3D>, at: Vector3, wind: Vector3, walls: u32) -> bool {
        if !body.is_instance_valid() {
            return false;
        }
        let up = (Vector3::UP * 0.6 - wind.normalized_or_zero()).normalized_or_zero();
        self.sees(body, at, at + up * SHELTER, walls)
    }
}
