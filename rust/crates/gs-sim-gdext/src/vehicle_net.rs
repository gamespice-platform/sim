//! `GSSimVehicleNet`: gs-vehicle's replicated state in one call a vehicle, out of the instance and into the mirror.

use godot::builtin::AnyArray;
use godot::classes::RigidBody3D;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::vehicle::number;

/// `GSVehicleNetSync.SPEED_BITS`: km/h.
const SPEED_MAX: i64 = (1 << 12) - 1;
/// `GSVehicleNetSync.OCCUPANCY_BITS`: a bit per seat in definition order.
const SEATS: usize = 16;

names!(Keys {
    alive,
    node,
    def,
    max_health,
    health,
    occupants,
    seats,
    id,
    chassis,
    steering,
    net_x,
    net_y,
    net_z,
    net_orientation,
    net_speed,
    net_steering,
    net_health,
    net_occupancy,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleNet {
    keys: Keys,
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimVehicleNet {
    /// A vehicle's state onto a replicating object; nothing for a dead one.
    #[func]
    fn pull(&self, vehicle: Option<Gd<Object>>, into: Option<Gd<Object>>) {
        crate::calls::hit("GSSimVehicleNet.pull");
        let (Some(vehicle), Some(mut into)) = (vehicle, into) else {
            return;
        };
        let k = &self.keys;
        if !read::<bool>(&vehicle, &k.alive) {
            return;
        }
        let Some(node) = held::<Node3D>(&vehicle, &k.node) else {
            return;
        };
        let at = node.get_global_transform();
        let speed = node
            .clone()
            .try_cast::<RigidBody3D>()
            .map_or(0.0, |b| f64::from(b.get_linear_velocity().length()));
        write(&mut into, &k.net_x, f64::from(at.origin.x));
        write(&mut into, &k.net_y, f64::from(at.origin.y));
        write(&mut into, &k.net_z, f64::from(at.origin.z));
        write(&mut into, &k.net_orientation, at.basis.orthonormalized().get_quaternion());
        write(
            &mut into,
            &k.net_speed,
            ((speed * 3.6).round() as i64).clamp(0, SPEED_MAX),
        );

        let def = held::<Object>(&vehicle, &k.def);
        // An indestructible vehicle reads as full, and a live one never as 0.
        let most = def.as_ref().map_or(0.0, |d| number(d, &k.max_health));
        let health = number(&vehicle, &k.health);
        let shown = if most <= 0.0 {
            100
        } else if health <= 0.0 {
            0
        } else {
            ((health / most * 100.0).ceil() as i64).clamp(1, 100)
        };
        write(&mut into, &k.net_health, shown);

        let mut mask = 0i64;
        if let Some(def) = def {
            let seats: AnyArray = read(&def, &k.seats);
            let occupants: VarDictionary = crate::any_dict::element(&vehicle.get(&k.occupants));
            for (i, seat) in seats.iter_shared().take(SEATS).enumerate() {
                let Ok(seat) = seat.try_to::<Gd<Object>>() else {
                    continue;
                };
                if occupants.contains_key(&seat.get(&k.id)) {
                    mask |= 1 << i;
                }
            }
        }
        write(&mut into, &k.net_occupancy, mask);

        let steering = held::<Object>(&vehicle, &k.chassis).map_or(0.0, |c| number(&c, &k.steering));
        write(&mut into, &k.net_steering, Self::quantise_steering(steering));
    }

    /// Replicated state onto a mirroring node.
    #[func]
    fn apply(&self, node: Option<Gd<Node3D>>, from: Option<Gd<Object>>) {
        crate::calls::hit("GSSimVehicleNet.apply");
        let (Some(mut node), Some(from)) = (node, from) else {
            return;
        };
        let k = &self.keys;
        let mut rotation = from
            .get(&k.net_orientation)
            .try_to::<Quaternion>()
            .unwrap_or_default();
        // A quantised quaternion is not quite unit, and a basis of one that is not scales the whole vehicle.
        if rotation.length_squared() < 0.000001 {
            rotation = Quaternion::default();
        }
        let origin = Vector3::new(
            number(&from, &k.net_x) as f32,
            number(&from, &k.net_y) as f32,
            number(&from, &k.net_z) as f32,
        );
        node.set_global_transform(Transform3D::new(
            Basis::from_quaternion(rotation.normalized()),
            origin,
        ));
    }

    /// The steering angle as a signed byte over -90..90 degrees.
    #[func]
    fn quantise_steering(radians: f64) -> i64 {
        ((radians.to_degrees() / 90.0 * 127.0).round() as i64).clamp(-127, 127)
    }
}
