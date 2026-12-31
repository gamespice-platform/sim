//! `GSVehicleChassis.drive` for any chassis: the command, the steering, then the kind's own `_drive`.
//!
//! What a wheeled body is written with, and why `Wheeled::push` flips two signs. Measured on Godot 4.7.2 and confirmed
//! against its source (`scene/3d/physics/vehicle_body_3d.cpp`):
//!
//! - `rollingFriction = -m_engineForce * step`, along `m_forwardWS = surfaceNormal.cross(axle)`: a POSITIVE
//!   `engine_force` drives the body along +Z, the opposite of `Node3D`'s forward.
//! - `Basis(up, m_steering)` turns about +Y: a POSITIVE `steering` turns LEFT.
//!
//! `GSVehicleCommand` says forward is -Z and +1 steers right, so the translation is here, once. The engine force is
//! divided across the driven wheels, because Godot writes the same figure onto each of them.
//!
//! The brakes are forces and Godot takes an impulse: a wheel's `brake` is Bullet's `maxImpulse`, applied once a physics
//! step, so `brake_force` times the step is newtons again and the stopping distance does not change with the tick rate.
//! The foot brake is divided across every wheel; the handbrake is ADDED on its own. A wheel with any engine force on it
//! ignores its brake, so throttle and brake together is throttle.
use super::wheeled::{CHASSIS, NAMES, SETTINGS, VEHICLE, WHEELS, command, rear, step_seconds};
use super::*;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use crate::vehicle_people::lives;

type Obj = Gd<Object>;

static HOVER: Stock = Stock::new("gs_vehicle_hover.gd", &["_drive", "engine_force_for"]);

const DRIVE: u32 = 1;
const ADVANCE: u32 = 2;

/// `GSVehicleInstance.forward_speed`, or the game's own.
pub(super) fn forward(vehicle: &Obj) -> f64 {
    if VEHICLE.own(vehicle) & 2 != 0 {
        return float(&vehicle.clone().call("forward_speed", &[]));
    }
    if !lives(vehicle) {
        return 0.0;
    }
    obj(vehicle, "node")
        .and_then(|node| node.try_cast::<RigidBody3D>().ok())
        .map_or(0.0, |body| motion(&body).forward_speed())
}

pub(super) fn handling(tunables: &Obj) -> Handling {
    NAMES.with(|names| names.handling(tunables))
}

/// Moves the steering toward `wanted` at the tunables' rate, shared by every chassis: the falloff with speed is a
/// property of driving, not of a wheel. Back to centre is its own, usually faster rate.
pub(super) fn steer(chassis: &mut Obj, wanted: f64, delta: f64) {
    let (Some(vehicle), Some(mut tunables)) = (obj(chassis, "vehicle"), obj(chassis, "tunables"))
    else {
        return;
    };
    let was = num(chassis, "steering");
    let speed = forward(&vehicle);
    let now = if SETTINGS.own(&tunables) == 0 {
        handling(&tunables).steer(was, wanted, speed, delta)
    } else {
        let toward = |to: f64, by: f64| {
            if (to - was).abs() <= by {
                to
            } else {
                was + (to - was).signum() * by
            }
        };
        let limit = float(&tunables.call("steering_limit_at", vslice![speed]));
        if wanted.abs() < 0.01 {
            toward(0.0, float(&tunables.call("steering_return", &[])) * delta)
        } else {
            // Held inside the limit after the move too: the limit shrinks as the vehicle speeds up.
            let rate = float(&tunables.call("steering_rate", &[])) * delta;
            toward(wanted * limit, rate).max(-limit).min(limit)
        }
    };
    chassis.set("steering", &now.to_variant());
}

/// `GSVehicleChassis.engine_force_for`: nothing above the top speed along the vehicle's own forward, so it coasts, and a
/// slide sideways still accelerates.
fn engine(chassis: &Obj, throttle: f64) -> f64 {
    let (Some(vehicle), Some(tunables)) = (obj(chassis, "vehicle"), obj(chassis, "tunables"))
    else {
        return 0.0;
    };
    handling(&tunables).engine(throttle, forward(&vehicle))
}

/// A command object for a script hook, when nobody gave one.
pub(super) fn object(chassis: &mut Obj, given: &Variant) -> Variant {
    if given.try_to::<Obj>().is_err() {
        chassis.call("_blank_command", &[])
    } else {
        given.clone()
    }
}

/// One tick as the spawner asks for it: a chassis that overrides `drive` itself is called.
pub(crate) fn ask(chassis: &mut Obj, given: &Variant, delta: f64) {
    if !CHASSIS.extends(chassis) || CHASSIS.own(chassis) & DRIVE != 0 {
        chassis.call("drive", vslice![*given, delta]);
    } else {
        drive(chassis, given, delta);
    }
}

/// The stock `drive`: Rust except for the hooks a game overrides.
fn drive(chassis: &mut Obj, given: &Variant, delta: f64) {
    if craft_drive::is_craft(chassis) {
        craft_drive::drive(chassis, given, delta);
        return;
    }
    if !obj(chassis, "vehicle").is_some_and(|vehicle| lives(&vehicle))
        || obj(chassis, "tunables").is_none()
    {
        return;
    }
    let wheels = WHEELS.extends(chassis) && WHEELS.own(chassis) & 1 == 0;
    let stock = wheels || (HOVER.extends(chassis) && HOVER.own(chassis) & 1 == 0);
    // A script's `_drive` reads the command object, so it always gets one.
    let given = if stock {
        given.clone()
    } else {
        object(chassis, given)
    };
    let cmd = command(given.try_to().ok());
    if CHASSIS.own(chassis) & ADVANCE != 0 {
        chassis.call("_advance_steering", vslice![cmd.steer, delta]);
    } else {
        steer(chassis, cmd.steer, delta);
    }
    if stock {
        push(chassis, &cmd, delta);
    } else {
        chassis.call("_drive", vslice![given, delta]);
    }
}

/// `_drive` of the wheeled and hover chassis. Nothing under a hovercraft means no thrust, and its turn is scaled by
/// speed, so it cannot spin on the spot as a turret.
fn push(chassis: &mut Obj, cmd: &Command, delta: f64) {
    let (Some(vehicle), Some(tunables)) = (obj(chassis, "vehicle"), obj(chassis, "tunables"))
    else {
        return;
    };
    let Some(node) = obj(&vehicle, "node").and_then(|node| node.try_cast::<Node>().ok()) else {
        return;
    };
    let wheeled = WHEELS.extends(chassis);
    let own = if wheeled {
        WHEELS.own(chassis)
    } else {
        HOVER.own(chassis)
    };
    let force = if own & 2 != 0 {
        float(&chassis.call("engine_force_for", vslice![cmd.throttle]))
    } else {
        engine(chassis, cmd.throttle)
    };
    let step = if !wheeled {
        0.0
    } else if own & 0x20 != 0 {
        float(&chassis.call("step_seconds", &[]))
    } else {
        step_seconds(&node)
    };
    let hovering = |key: &str| if wheeled { 0.0 } else { num(chassis, key) };
    let row = PackedFloat64Array::from([
        cmd.throttle,
        cmd.steer,
        cmd.brake,
        if cmd.handbrake { 1.0 } else { 0.0 },
        num(chassis, "steering"),
        hovering("ride_height"),
        hovering("lateral_damping"),
        hovering("ground_mask"),
    ]);
    let rig = chassis
        .get("_push")
        .try_to::<Gd<GSSimVehiclePush>>()
        .ok()
        .and_then(|mut keeper| {
            keeper
                .bind_mut()
                .rig(chassis.clone(), Some(tunables.clone()), Some(node.upcast()))
        })
        .and_then(|rig| rig.try_cast::<GSSimVehicleRig>().ok());
    if let Some(mut rig) = rig {
        rig.bind_mut()
            .push(row, force, forward(&vehicle), step, delta);
    }
    // The slide. The brake alone never breaks a rear wheel loose (Godot's vehicle does not lock one), so a handbrake
    // turn is the rear tyres' grip let go while it is held.
    if wheeled {
        let slides = cmd.handbrake && num(&tunables, "handbrake_grip_fraction") < 1.0;
        rear(chassis, &tunables, slides);
    }
}

/// What the script's own hooks answer when a game's override calls `super`.
#[godot_api(secondary)]
impl GSSimVehiclePush {
    /// `GSVehicleChassis.drive`.
    #[func]
    fn drive(mut chassis: Obj, command: Variant, delta: f64) {
        crate::calls::hit("GSSimVehiclePush.drive");
        drive(&mut chassis, &command, delta);
    }

    /// `GSVehicleChassis._advance_steering`.
    #[func]
    fn steer(mut chassis: Obj, wanted: f64, delta: f64) {
        crate::calls::hit("GSSimVehiclePush.steer");
        steer(&mut chassis, wanted, delta);
    }

    /// `GSVehicleChassis.engine_force_for`.
    #[func]
    fn engine(chassis: Obj, throttle: f64) -> f64 {
        crate::calls::hit("GSSimVehiclePush.engine");
        engine(&chassis, throttle)
    }

    /// `_drive` of `GSVehicleWheeled` and `GSVehicleHover`.
    #[func]
    fn push(mut chassis: Obj, given: Variant, delta: f64) {
        crate::calls::hit("GSSimVehiclePush.push");
        let cmd = command(given.try_to().ok());
        push(&mut chassis, &cmd, delta);
    }

    /// `GSVehicleWheeled.step_seconds`.
    #[func]
    fn step_seconds(body: Option<Gd<Node>>) -> f64 {
        crate::calls::hit("GSSimVehiclePush.step_seconds");
        body.map_or(0.0, |body| step_seconds(&body))
    }
}
