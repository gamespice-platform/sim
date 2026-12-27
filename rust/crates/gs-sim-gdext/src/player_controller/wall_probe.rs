//! `GSSimFpsWallProbe`: the wall beside a player whose run is known and whose wall normal is not.

use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

/// Steeper than this off vertical, a surface is a floor or ramp and no wall.
const WALL_UP_MOST: f32 = 0.5;

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFpsWallProbe {}

/// The nearest near-vertical wall's normal within `reach` either side of `velocity`, or ZERO.
pub(crate) fn find(
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    position: Vector3,
    velocity: Vector3,
    mask: u32,
    reach: f32,
    chest: f32,
) -> Vector3 {
    let flat = Vector3::new(velocity.x, 0.0, velocity.z);
    let Some(mut space) = space else {
        return Vector3::ZERO;
    };
    if flat.length_squared() < 0.01 {
        return Vector3::ZERO;
    }
    let side = flat.normalized().cross(Vector3::UP);
    let origin = position + Vector3::UP * chest;
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_from(origin);
    ray.set_collision_mask(mask);
    let mut best = Vector3::ZERO;
    let mut nearest = f32::INFINITY;
    for toward in [side, -side] {
        ray.set_to(origin + toward * reach);
        let hit = space.intersect_ray(&*ray);
        let (Some(normal), Some(at)) = (hit.get("normal"), hit.get("position")) else {
            continue;
        };
        let (Ok(normal), Ok(at)) = (normal.try_to::<Vector3>(), at.try_to::<Vector3>()) else {
            continue;
        };
        let far = origin.distance_to(at);
        if normal.y.abs() <= WALL_UP_MOST && far < nearest {
            nearest = far;
            best = normal;
        }
    }
    best
}

#[godot_api]
impl GSSimFpsWallProbe {
    /// The nearest near-vertical wall's normal beside [param position] (the feet), or ZERO.
    #[func]
    fn find(
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        position: Vector3,
        velocity: Vector3,
        mask: u32,
        reach: f32,
        chest: f32,
    ) -> Vector3 {
        crate::calls::hit("GSSimFpsWallProbe.find");
        find(space, position, velocity, mask, reach, chest)
    }
}
