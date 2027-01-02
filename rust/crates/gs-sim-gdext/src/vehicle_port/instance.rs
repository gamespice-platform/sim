//! `GSSimVehicleView`: what a game asks of one vehicle, a driver's command or the list of vehicles, one call each.
//! Every function is the stock body of the script hook it is named after, so a game's override may call its `super`.
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{CpuParticles3D, cpu_particles_3d::Parameter};
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::vehicle::wheeled::{AXES, clean};
use crate::vehicle_people::{body, hull, lives};

type Obj = Gd<Object>;

/// Speed below which a tyre throws no water, m/s.
const SPRAY_FROM: f64 = 4.0;

fn place(vehicle: &Obj) -> Option<Transform3D> {
    if !lives(vehicle) {
        return None;
    }
    let node = obj(vehicle, "node")?.try_cast::<Node3D>().ok()?;
    Some(node.get_global_transform())
}

fn full(vehicle: &Obj) -> bool {
    obj(vehicle, "def").is_some_and(|def| {
        let seats = def.get("seats").to::<AnyArray>().len();
        vehicle.get("occupants").to::<VarDictionary>().len() >= seats
    })
}

fn cost(vehicle: &Obj) -> i64 {
    obj(vehicle, "def").map_or(0, |def| whole(&def, "cost"))
}

fn all(vehicles: &AnyDictionary) -> impl Iterator<Item = Obj> {
    vehicles
        .iter_shared()
        .filter_map(|(_, v)| v.try_to::<Obj>().ok())
}

/// The vehicles an owner's list of instance ids names; anything but a list is nobody's.
fn owned(vehicles: &AnyDictionary, ids: &Variant) -> Vec<Obj> {
    let Ok(ids) = ids.try_to::<AnyArray>() else {
        return Vec::new();
    };
    ids.iter_shared()
        .filter_map(|id| vehicles.get(id.try_to::<i64>().ok()?)?.try_to().ok())
        .collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleView {}

#[godot_api]
impl GSSimVehicleView {
    #[func]
    fn hull_centre(vehicle: Obj) -> Vector3 {
        crate::calls::hit("GSSimVehicleView.hull_centre");
        place(&vehicle).map_or(Vector3::ZERO, |at| at * hull(&vehicle).center())
    }

    /// Metres from `point` to the nearest side of the hull, 0 inside it.
    #[func]
    fn distance_to(vehicle: Obj, point: Vector3) -> f64 {
        crate::calls::hit("GSSimVehicleView.distance_to");
        let Some(at) = place(&vehicle) else {
            return f64::INFINITY;
        };
        let size = hull(&vehicle);
        let point = at.affine_inverse() * point;
        let near = point.coord_max(size.position).coord_min(size.end());
        f64::from(point.distance_to(near))
    }

    /// Metres a second along the nose.
    #[func]
    fn forward_speed(vehicle: Obj) -> f64 {
        crate::calls::hit("GSSimVehicleView.forward_speed");
        let Some(at) = place(&vehicle) else {
            return 0.0;
        };
        body(&vehicle).map_or(0.0, |b| {
            f64::from(b.get_linear_velocity().dot(-at.basis.col_c()))
        })
    }

    #[func]
    fn is_inverted(vehicle: Obj) -> bool {
        crate::calls::hit("GSSimVehicleView.is_inverted");
        place(&vehicle).is_some_and(|at| at.basis.col_b().y < 0.0)
    }

    #[func]
    fn seat_of(vehicle: Obj, rider: StringName) -> StringName {
        crate::calls::hit("GSSimVehicleView.seat_of");
        crate::vehicle_ride::seat_held(&vehicle, &rider)
    }

    #[func]
    fn driver(vehicle: Obj) -> StringName {
        crate::calls::hit("GSSimVehicleView.driver");
        crate::vehicle_ride::at_the_wheel(&vehicle)
    }

    #[func]
    fn first_free_seat(vehicle: Obj) -> Variant {
        crate::calls::hit("GSSimVehicleView.first_free_seat");
        crate::vehicle_ride::free_seat(&vehicle).map_or_else(Variant::nil, |s| s.to_variant())
    }

    /// The live ones of a spawner's vehicles.
    #[func]
    fn all_vehicles(vehicles: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimVehicleView.all_vehicles");
        all(&vehicles)
            .filter(lives)
            .map(|v| v.to_variant())
            .collect()
    }

    #[func]
    fn vehicles_of(vehicles: AnyDictionary, ids: Variant) -> VarArray {
        crate::calls::hit("GSSimVehicleView.vehicles_of");
        owned(&vehicles, &ids)
            .iter()
            .map(|v| v.to_variant())
            .collect()
    }

    /// The vehicle `node` is part of: a query hits a collider that may be a child of the vehicle's root.
    #[func]
    fn vehicle_for_node(vehicles: AnyDictionary, node: Option<Gd<Node>>) -> Variant {
        crate::calls::hit("GSSimVehicleView.vehicle_for_node");
        let mut walk = node;
        while let Some(node) = walk {
            if let Some(found) = vehicles
                .get(node.instance_id().to_i64())
                .filter(|v| v.try_to::<Obj>().is_ok())
            {
                return found;
            }
            walk = node.get_parent();
        }
        Variant::nil()
    }

    /// The nearest live vehicle with a free seat within `radius`.
    #[func]
    fn nearest_free(vehicles: AnyDictionary, point: Vector3, radius: f64) -> Variant {
        crate::calls::hit("GSSimVehicleView.nearest_free");
        let mut best = Variant::nil();
        let mut reach = radius * radius;
        for vehicle in all(&vehicles) {
            let Some(at) = place(&vehicle) else {
                continue;
            };
            let far = f64::from(at.origin.distance_squared_to(point));
            if far <= reach && !full(&vehicle) {
                reach = far;
                best = vehicle.to_variant();
            }
        }
        best
    }

    #[func]
    fn world_cost(vehicles: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimVehicleView.world_cost");
        all(&vehicles).map(|v| cost(&v)).sum()
    }

    #[func]
    fn owner_cost(vehicles: AnyDictionary, ids: Variant) -> i64 {
        crate::calls::hit("GSSimVehicleView.owner_cost");
        owned(&vehicles, &ids).iter().map(cost).sum()
    }

    /// Clamps a command into range and turns anything not finite into 0.
    #[func]
    fn sanitise(mut command: Obj) {
        crate::calls::hit("GSSimVehicleView.sanitise");
        clean(&mut command);
    }

    /// A command for the wire: the axes in `AXES` order, then the flags.
    #[func]
    fn pack(command: Obj) -> PackedFloat32Array {
        crate::calls::hit("GSSimVehicleView.pack");
        let mut flags = 0u8;
        for (bit, name) in FLAGS.iter().enumerate() {
            flags |= u8::from(flag(&command, name)) << bit;
        }
        let axes = AXES.iter().map(|name| num(&command, name) as f32);
        axes.chain([f32::from(flags)]).collect()
    }

    /// Fills a new command from `pack`'s array, sanitised; one of the wrong size leaves it idle.
    #[func]
    fn unpack(mut command: Obj, data: PackedFloat32Array) -> Obj {
        crate::calls::hit("GSSimVehicleView.unpack");
        let data = data.as_slice();
        if data.len() != AXES.len() + 1 {
            return command;
        }
        for (name, value) in AXES.iter().zip(data) {
            command.set(*name, &f64::from(*value).to_variant());
        }
        // A cast of anything not finite is not a flag anybody set.
        let sent = data[AXES.len()];
        let flags = if sent.is_finite() { sent as i64 } else { 0 };
        for (bit, name) in FLAGS.iter().enumerate() {
            command.set(*name, &(flags >> bit & 1 != 0).to_variant());
        }
        clean(&mut command);
        command
    }

    /// The water behind a tyre on a wet road, once a frame.
    #[func]
    fn spray(mut plume: Gd<CpuParticles3D>, wet: bool, speed: f64) {
        crate::calls::hit("GSSimVehicleView.spray");
        let fast = speed.abs();
        let on = wet && fast > SPRAY_FROM;
        plume.set_emitting(on);
        if on {
            plume.set_param_max(
                Parameter::INITIAL_LINEAR_VELOCITY,
                (3.5 + fast * 0.1) as f32,
            );
        }
    }
}

/// The wire's flag bits, lowest first.
const FLAGS: [&str; 4] = ["handbrake", "boost", "stunt", "exit_requested"];
