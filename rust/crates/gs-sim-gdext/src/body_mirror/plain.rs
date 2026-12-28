//! Bodies held in `body`: a rigid one, a truck with its steering and speed, somebody on foot.

use godot::classes::VehicleBody3D;
use godot::prelude::*;

use super::draw::turned;
use super::{Keys, Shape, number};
use crate::names::{held, read, write};

/// The steering angle that fills the signed byte, radians.
const FULL_LOCK: f64 = 0.6;
const STEERING_STEPS: f64 = 127.0;
/// km/h, signed by direction.
const SPEED_MOST: i64 = 511;

#[allow(clippy::cast_possible_truncation)]
pub(super) fn pull(k: &Keys, shape: Shape, net: &mut Gd<Object>) {
    let Some(body) = held::<Node3D>(net, &k.body).filter(|b| b.is_inside_tree()) else {
        return;
    };
    let at = body.get_global_transform();
    write(net, &k.net_position, at.origin);
    if shape == Shape::Walker {
        write(
            net,
            &k.net_yaw,
            f64::from(body.get_rotation().y).to_degrees(),
        );
        return;
    }
    write(
        net,
        &k.net_rotation,
        at.basis.orthonormalized().get_quaternion(),
    );
    if shape == Shape::Truck
        && let Ok(truck) = body.try_cast::<VehicleBody3D>()
    {
        let steering = f64::from(truck.get_steering()) / FULL_LOCK * STEERING_STEPS;
        write(
            net,
            &k.net_steering,
            (steering.round() as i64).clamp(-127, 127),
        );
        let forward = -f64::from(at.basis.col_c().dot(truck.get_linear_velocity()));
        write(
            net,
            &k.net_speed,
            ((forward * 3.6).round() as i64).clamp(-SPEED_MOST, SPEED_MOST),
        );
    }
}

/// The caller has checked that this machine is not the one that owns the state.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn draw(k: &Keys, shape: Shape, body: &mut Gd<Node3D>, net: &Gd<Object>) {
    let at = read::<Vector3>(net, &k.net_position);
    if shape == Shape::Walker {
        body.set_global_position(at);
        let yaw = number(net, &k.net_yaw).to_radians() as f32;
        body.set_rotation(Vector3::new(0.0, yaw, 0.0));
        return;
    }
    let rotation = read::<Quaternion>(net, &k.net_rotation);
    body.set_global_transform(Transform3D::new(turned(rotation), at));
    if shape == Shape::Truck
        && let Ok(mut truck) = body.clone().try_cast::<VehicleBody3D>()
    {
        truck.set_steering((number(net, &k.net_steering) / STEERING_STEPS * FULL_LOCK) as f32);
    }
}
