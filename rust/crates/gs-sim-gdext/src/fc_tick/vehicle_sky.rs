//! What the flown aircraft's readout asks the sky each frame: the air under its hull, and whether it is far enough out
//! to be told to turn back. `game/fc_air_space.gd` builds the copy of the world that has no sky walls.

use godot::classes::{CollisionObject3D, Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use super::object;

/// `FcAirSpace.LAYER`, `WARN_SIDES` and `WARN_ABOVE`.
const LAYER: u32 = 1 << 22;
const WARN_SIDES: f32 = 250.0;
const WARN_ABOVE: f32 = 500.0;
/// How far down the ground is looked for, metres.
const DEEP: f32 = 4000.0;
/// The chassis scripts that fly. The def names one, a client's mirror has no chassis.
const FLYERS: [&str; 2] = ["gs_vehicle_jet.gd", "gs_vehicle_heli.gd"];

fn node_of(vehicle: &Gd<Object>) -> Option<Gd<Node3D>> {
    object(vehicle, "node")?.try_cast::<Node3D>().ok()
}

/// The world body a ray leaves out so that it meets the copy without the sky, once there is a copy.
fn world_under_sky(vehicles: &Gd<Object>) -> Option<Rid> {
    let air = object(vehicles, "_air")?;
    object(&air, "_copy")?;
    let world = object(&air, "_world")?
        .try_cast::<CollisionObject3D>()
        .ok()?;
    Some(world.get_rid())
}

/// Metres of air under the hull: to the ground or a roof, never the sky box. The world height where nothing is below.
pub(super) fn height_above(vehicles: &Gd<Object>, vehicle: &Gd<Object>) -> f64 {
    let Some(node) = node_of(vehicle) else {
        return 0.0;
    };
    let at = node.get_global_position();
    ground_below(vehicles, vehicle, &node, at).map_or(f64::from(at.y), |ground| {
        let hull = vehicle.clone().call("hull", &[]).try_to::<Aabb>();
        let under = hull.map_or(0.0, |hull| hull.position.y);
        f64::from((at.y - ground + under).max(0.0))
    })
}

fn ground_below(
    vehicles: &Gd<Object>,
    vehicle: &Gd<Object>,
    node: &Gd<Node3D>,
    at: Vector3,
) -> Option<f32> {
    let mut without: Array<Rid> = Array::new();
    let body = vehicle.clone().call("body", &[]);
    if let Ok(Some(body)) = body.try_to::<Option<Gd<CollisionObject3D>>>() {
        without.push(body.get_rid());
    }
    let mut mask = 1;
    if let Some(world) = world_under_sky(vehicles) {
        // Over the box, the world's ceiling is under the craft: its copy without the sky is not.
        without.push(world);
        mask |= LAYER;
    }
    let mut query = PhysicsRayQueryParameters3D::create(at, at + Vector3::DOWN * DEEP)?;
    query.set_collision_mask(mask);
    query.set_exclude(&without);
    let mut space = node.get_world_3d()?.get_direct_space_state()?;
    let hit = space.intersect_ray(&query).get("position")?;
    hit.try_to::<Vector3>().ok().map(|hit| hit.y)
}

/// Whether the vehicle is flying far enough out to be told to turn back. A client learns the box here.
pub(super) fn leaving(game: &Gd<Object>, vehicles: &mut Gd<Object>, vehicle: &Gd<Object>) -> bool {
    let Some(at) = node_of(vehicle).map(|node| node.get_global_position()) else {
        return false;
    };
    let flies = object(vehicle, "def").is_some_and(|def| {
        let script = def.get("chassis_script_path").to_string();
        FLYERS.iter().any(|end| script.ends_with(end))
    });
    let root = object(game, "map").and_then(|map| object(&map, "collision_root"));
    let world = root.and_then(|root| root.try_cast::<CollisionObject3D>().ok());
    let Some(world) = world.filter(|_| flies) else {
        return false;
    };
    if object(vehicles, "_air").is_none() {
        vehicles.call("_air_space", &[]);
    }
    let Some(mut air) = object(vehicles, "_air") else {
        return false;
    };
    if object(&air, "_world").is_none_or(|had| had.instance_id() != world.instance_id()) {
        air.call("prepare", &[world.to_variant()]);
    }
    if object(&air, "_copy").is_none() {
        return false;
    }
    let sky = air.get("_sky").try_to::<Aabb>().unwrap_or_default();
    let (low, high) = (sky.position, sky.position + sky.size);
    at.y > high.y + WARN_ABOVE
        || at.x < low.x - WARN_SIDES
        || at.x > high.x + WARN_SIDES
        || at.z < low.z - WARN_SIDES
        || at.z > high.z + WARN_SIDES
}
