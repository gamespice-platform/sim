//! The server half: a body's state into the behaviour that replicates it.

use std::f64::consts::TAU;

use godot::builtin::AnyArray;
use godot::classes::RigidBody3D;
use godot::prelude::*;

use super::draw::YAW_STEPS;
use super::{Keys, Shape, number};
use crate::names::{held, read, read_array, write};

/// `GSVehicleNetSync.SPEED_BITS`: km/h.
const SPEED_MAX: i64 = (1 << 12) - 1;
/// `GSVehicleNetSync.OCCUPANCY_BITS`: a bit per seat in definition order.
const SEATS: usize = 16;
/// `GSNpcNetSync.State`.
const IDLE: i64 = 0;
const ATTACKING: i64 = 2;

/// Nothing for a body, vehicle or NPC that is gone: the behaviour keeps what it last said.
pub(super) fn pull(k: &Keys, shape: Shape, behaviour: &mut Gd<Object>) {
    match shape {
        Shape::Toy => super::toy::pull(behaviour),
        Shape::Platform => super::platform::pull(behaviour),
        Shape::PlaylotProp => super::playlot_prop::pull(behaviour),
        Shape::PlaylotNpc => {
            super::playlot_prop::pull(behaviour);
            super::playlot_prop::pull_weapon(behaviour);
        }
        Shape::Prop => {
            let Some(prop) = held::<Node3D>(behaviour, &k.prop).filter(|p| p.is_inside_tree())
            else {
                return;
            };
            let at = prop.get_global_transform();
            write(behaviour, &k.net_position, at.origin);
            write(
                behaviour,
                &k.net_rotation,
                at.basis.orthonormalized().get_quaternion(),
            );
        }
        Shape::Vehicle | Shape::Wheeled | Shape::Bus => {
            if let Some(vehicle) = held::<Object>(behaviour, &k.vehicle) {
                vehicle_state(k, &vehicle, behaviour);
            }
        }
        Shape::ZzNpc => super::zz_npc::pull(k, behaviour),
        Shape::Body | Shape::Truck | Shape::Walker => super::plain::pull(k, shape, behaviour),
        Shape::Npc => {
            if let Some(npc) = held::<Object>(behaviour, &k.npc) {
                npc_state(k, &npc, behaviour);
            }
        }
    }
}

/// `GSVehicleNetSync.pull`; nothing for a dead vehicle.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn vehicle_state(k: &Keys, vehicle: &Gd<Object>, into: &mut Gd<Object>) {
    if !read::<bool>(vehicle, &k.alive) {
        return;
    }
    let Some(node) = held::<Node3D>(vehicle, &k.node).filter(|n| n.is_inside_tree()) else {
        return;
    };
    let at = node.get_global_transform();
    let speed = node
        .try_cast::<RigidBody3D>()
        .map_or(0.0, |b| f64::from(b.get_linear_velocity().length()));
    place(k, into, at.origin);
    write(
        into,
        &k.net_orientation,
        at.basis.orthonormalized().get_quaternion(),
    );
    write(
        into,
        &k.net_speed,
        ((speed * 3.6).round() as i64).clamp(0, SPEED_MAX),
    );

    let def = held::<Object>(vehicle, &k.def);
    // An indestructible vehicle reads as full.
    let most = def.as_ref().map_or(0.0, |d| number(d, &k.max_health));
    let shown = if most <= 0.0 {
        100
    } else {
        percent(number(vehicle, &k.health), most)
    };
    write(into, &k.net_health, shown);

    let mut mask = 0i64;
    if let Some(def) = def {
        let seats = read_array(&def, &k.seats);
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
    write(into, &k.net_occupancy, mask);

    let steering = held::<Object>(vehicle, &k.chassis).map_or(0.0, |c| number(&c, &k.steering));
    write(into, &k.net_steering, steering_byte(steering));
}

/// `GSNpcNetSync.pull`, attacking while it has a target; nothing for a dead NPC.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub(super) fn npc_state(k: &Keys, npc: &Gd<Object>, into: &mut Gd<Object>) {
    if !read::<bool>(npc, &k.alive) {
        return;
    }
    let Some(node) = held::<Node3D>(npc, &k.node).filter(|n| n.is_inside_tree()) else {
        return;
    };
    let at = node.get_global_transform();
    place(k, into, at.origin);

    // `facing()` is -Z, and the yaw is taken from its negation: +Z, normalised.
    let back = at.basis.col_c();
    let length = back.length();
    let (x, z) = if length == 0.0 {
        (0.0, 0.0)
    } else {
        (f64::from(back.x / length), f64::from(back.z / length))
    };
    let yaw = x.atan2(z).rem_euclid(TAU);
    write(
        into,
        &k.net_yaw,
        (yaw / TAU * YAW_STEPS as f64) as i64 % YAW_STEPS,
    );

    let most = held::<Object>(npc, &k.def).map_or(0.0, |d| number(&d, &k.max_health));
    let shown = if most <= 0.0 {
        0
    } else {
        percent(number(npc, &k.health), most)
    };
    write(into, &k.net_health, shown);
    let state = if read::<StringName>(npc, &k.target_id).is_empty() {
        IDLE
    } else {
        ATTACKING
    };
    write(into, &k.net_state, state);
}

fn place(k: &Keys, into: &mut Gd<Object>, at: Vector3) {
    write(into, &k.net_x, f64::from(at.x));
    write(into, &k.net_y, f64::from(at.y));
    write(into, &k.net_z, f64::from(at.z));
}

/// Health as 1..100, and 0 only for the dead: a live one never reads as 0.
#[allow(clippy::cast_possible_truncation)]
fn percent(health: f64, most: f64) -> i64 {
    if health <= 0.0 {
        0
    } else {
        ((health / most * 100.0).ceil() as i64).clamp(1, 100)
    }
}

/// The steering angle as a signed byte over -90..90 degrees.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn steering_byte(radians: f64) -> i64 {
    ((radians.to_degrees() / 90.0 * 127.0).round() as i64).clamp(-127, 127)
}
