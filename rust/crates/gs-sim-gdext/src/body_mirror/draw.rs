//! The client half: a behaviour's replicated fields onto the body it stands for.

use std::f64::consts::TAU;

use godot::builtin::AnyArray;
use godot::classes::{RigidBody3D, VehicleWheel3D};
use godot::prelude::*;

use super::{Keys, Shape, number};
use crate::names::{held, read, read_array, write};

/// `GSNpcNetSync.YAW_BITS`.
pub(super) const YAW_STEPS: i64 = 1 << 9;

/// Nothing for a body that is gone or out of the tree, nor on the machine that owns the state.
pub(super) fn draw(k: &Keys, shape: Shape, behaviour: &mut Gd<Object>) {
    match shape {
        Shape::Toy => return super::toy::draw(behaviour),
        Shape::Platform => return super::platform::draw(behaviour),
        Shape::PlaylotProp | Shape::PlaylotNpc => return super::playlot_prop::draw(behaviour),
        _ => {}
    }
    let on = if matches!(
        shape,
        Shape::Npc | Shape::ZzNpc | Shape::Body | Shape::Truck | Shape::Walker
    ) {
        &k.body
    } else {
        &k.prop
    };
    let Some(mut body) = held::<Node3D>(behaviour, on).filter(|b| b.is_inside_tree()) else {
        return;
    };
    if held::<Object>(behaviour, &k.identity)
        .is_some_and(|i| i.is_instance_valid() && read::<bool>(&i, &k.is_authoritative))
    {
        return;
    }
    match shape {
        Shape::Toy | Shape::Platform | Shape::PlaylotProp | Shape::PlaylotNpc => return,
        Shape::Npc | Shape::ZzNpc => {
            body.set_global_position(position(k, behaviour));
            let mut rotation = body.get_rotation();
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            {
                let yaw = read::<i64>(behaviour, &k.net_yaw);
                rotation.y = (yaw as f64 / YAW_STEPS as f64 * TAU) as f32;
            }
            body.set_rotation(rotation);
            return;
        }
        Shape::Body | Shape::Truck | Shape::Walker => {
            super::plain::draw(k, shape, &mut body, behaviour);
            if shape == Shape::Walker {
                return;
            }
        }
        Shape::Prop => {
            let rotation = read::<Quaternion>(behaviour, &k.net_rotation);
            body.set_global_transform(Transform3D::new(
                turned(rotation),
                read(behaviour, &k.net_position),
            ));
        }
        Shape::Vehicle | Shape::Wheeled | Shape::Bus => {
            place_vehicle(k, &mut body, behaviour);
            // Which way the wheels point follows from nothing else replicated.
            let steering = (number(behaviour, &k.net_steering) / 127.0 * 90.0).to_radians();
            if shape == Shape::Wheeled {
                steer(k, &body, steering);
            } else if shape == Shape::Bus {
                write(&mut body, &k.mirror_steering, steering);
                // `net_speed` is km/h; the body rolls its wheels in m/s.
                write(
                    &mut body,
                    &k.mirror_speed,
                    number(behaviour, &k.net_speed) / 3.6,
                );
                write(&mut body, &k.mirrored, true);
            }
        }
    }
    // An unfrozen body fights every transform written into it.
    if let Ok(mut rigid) = body.try_cast::<RigidBody3D>()
        && !rigid.is_freeze_enabled()
    {
        rigid.set_freeze_enabled(true);
    }
}

fn steer(k: &Keys, body: &Gd<Node3D>, steering: f64) {
    let wheels = read_array(body, &k.wheels);
    for wheel in wheels.iter_shared() {
        let Ok(mut wheel) = wheel.try_to::<Gd<VehicleWheel3D>>() else {
            continue;
        };
        if wheel.is_used_as_steering() {
            #[allow(clippy::cast_possible_truncation)] // the property is an f32
            wheel.set_steering(steering as f32);
        }
    }
}

/// `GSVehicleNetSync.apply`.
pub(crate) fn place_vehicle(k: &Keys, body: &mut Gd<Node3D>, from: &Gd<Object>) {
    let rotation = read::<Quaternion>(from, &k.net_orientation);
    body.set_global_transform(Transform3D::new(turned(rotation), position(k, from)));
}

/// A quantised quaternion is not quite unit, and a basis of one that is not scales the body.
pub(super) fn turned(rotation: Quaternion) -> Basis {
    if rotation.length_squared() < 0.000_001 {
        Basis::IDENTITY
    } else {
        Basis::from_quaternion(rotation.normalized())
    }
}

#[allow(clippy::cast_possible_truncation)] // a Vector3 holds f32
fn position(k: &Keys, from: &Gd<Object>) -> Vector3 {
    Vector3::new(
        number(from, &k.net_x) as f32,
        number(from, &k.net_y) as f32,
        number(from, &k.net_z) as f32,
    )
}
