//! `GSSimToyShots`: a tick's shots against a map's loose toys, every pellet's ray in one call. Only the toys that are
//! met come back; gs-props pushes them.

use godot::builtin::AnyArray;
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

/// How many entries of [method GSSimToyShots.met] a toy met has: the collider, the point, the direction, the damage.
const FIELDS: i64 = 4;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToyShots {
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimToyShots {
    #[constant]
    const FIELDS: i64 = FIELDS;

    /// The first thing on [param mask] along every pellet of [param shots] (GameSpice Weapon's `GSShot`s, a shot
    /// without pellets going along its direction), where that is a toy: [constant FIELDS] entries a toy met, in the
    /// shots' order. A pellet reaches the shot's `max_range`, at least a metre, and carries the shot's damage.
    #[func]
    fn met(
        &mut self,
        space: Gd<PhysicsDirectSpaceState3D>,
        shots: AnyArray,
        mask: u32,
    ) -> VarArray {
        crate::calls::hit("GSSimToyShots.met");
        let mut space = space;
        let query = self.query.get_or_insert_with(|| {
            let mut q = PhysicsRayQueryParameters3D::new_gd();
            q.set_collide_with_areas(false);
            q
        });
        query.set_collision_mask(mask);
        let toy = StringName::from("gs_prop_toy");
        let mut met = VarArray::new();
        for shot in shots.iter_shared() {
            let Ok(shot) = shot.try_to::<Gd<Object>>() else {
                continue;
            };
            let Ok(origin) = shot.get("origin").try_to::<Vector3>() else {
                continue;
            };
            let reach = shot
                .get("max_range")
                .try_to::<f64>()
                .unwrap_or(0.0)
                .max(1.0);
            let damage = shot.get("damage");
            query.set_from(origin);
            let mut ray = |direction: Vector3| {
                query.set_to(origin + direction.normalized_or_zero() * reach as f32);
                let hit = space.intersect_ray(&*query);
                let Some(collider) = hit.get("collider") else {
                    return;
                };
                let is_toy = collider
                    .try_to::<Gd<Object>>()
                    .is_ok_and(|c| c.has_meta(&toy));
                if !is_toy {
                    return;
                }
                met.push(&collider);
                met.push(&hit.get("position").unwrap_or_default());
                met.push(&direction.to_variant());
                met.push(&damage);
            };
            let pellets = shot.get("pellets").try_to::<AnyArray>();
            let Some(pellets) = pellets.ok().filter(|p| !p.is_empty()) else {
                if let Ok(direction) = shot.get("direction").try_to::<Vector3>() {
                    ray(direction);
                }
                continue;
            };
            for pellet in pellets.iter_shared() {
                if let Ok(direction) = pellet.try_to::<Vector3>() {
                    ray(direction);
                }
            }
        }
        met
    }
}
