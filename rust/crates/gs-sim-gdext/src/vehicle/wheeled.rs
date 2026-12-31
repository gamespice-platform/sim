//! Direct drive and grip changes for wheeled vehicles. Delivery trucks
//! supply the gearbox force, the same wheel and brake model takes it.
use super::*;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::classes::Engine;
use gs_sim_vehicle::fleet::sanitise;
type Obj = Gd<Object>;
thread_local! {static NAMES:Names=Names::default();}

static CHASSIS: Stock = Stock::new("gs_vehicle_chassis.gd", &["drive", "_advance_steering"]);
static WHEELS: Stock = Stock::new(
    "gs_vehicle_wheeled.gd",
    &[
        "_drive",
        "engine_force_for",
        "_set_rear_grip",
        "_apply_wheel_tunables",
        "_push_rig",
        "_make_rig",
        "step_seconds",
        "_add_inputs",
    ],
);
static TRUCK: Stock = Stock::new("dd_drivetrain.gd", &["_drive", "engine_force_for"]);
static VEHICLE: Stock = Stock::new(
    "gs_vehicle_instance.gd",
    &["is_alive", "forward_speed", "velocity"],
);
static SETTINGS: Stock = Stock::new(
    "gs_vehicle_tunables.gd",
    &[
        "steering_limit_at",
        "steering_limit",
        "steering_rate",
        "steering_return",
    ],
);
static INPUT: Stock = Stock::new("gs_vehicle_command.gd", &["sanitise"]);

const AXES: [&str; 8] = [
    "throttle",
    "steer",
    "brake",
    "aim_yaw",
    "aim_pitch",
    "pitch",
    "roll",
    "yaw",
];

fn command(mut cmd: Option<Obj>) -> Command {
    let Some(cmd) = cmd.as_mut() else {
        return Command {
            throttle: 0.,
            steer: 0.,
            brake: 0.,
            handbrake: false,
        };
    };
    if INPUT.extends(cmd) && INPUT.own(cmd) == 0 {
        let raw = AXES.map(|key| num(cmd, key));
        let clean = sanitise(raw);
        for (i, key) in AXES.iter().enumerate() {
            if clean[i].to_bits() != raw[i].to_bits() {
                cmd.set(*key, &clean[i].to_variant());
            }
        }
    } else {
        cmd.call("sanitise", &[]);
    }
    Command {
        throttle: num(cmd, "throttle"),
        steer: num(cmd, "steer"),
        brake: num(cmd, "brake"),
        handbrake: cmd.get("handbrake").booleanize(),
    }
}

pub(crate) fn rear(chassis: &mut Obj, tunables: &Obj, hand: bool) {
    if chassis.get("_rear_grip_held").booleanize() == hand {
        return;
    }
    if !WHEELS.extends(chassis) || WHEELS.own(chassis) & 4 != 0 {
        chassis.call("_set_rear_grip", vslice![hand]);
        return;
    }
    chassis.set("_rear_grip_held", &hand.to_variant());
    let slip = num(tunables, "friction_slip") * num(tunables, "rear_grip_fraction");
    let slip = if hand {
        slip * num(tunables, "handbrake_grip_fraction")
    } else {
        slip
    };
    let grip = chassis.get("_wheel_grip").to::<VarDictionary>();
    for mut wheel in chassis
        .get("_handbrake_wheels")
        .to::<Array<Gd<VehicleWheel3D>>>()
        .iter_shared()
    {
        let factor = grip.get(&wheel).map_or(1., |v| float(&v));
        wheel.set("wheel_friction_slip", &(slip * factor).to_variant());
    }
}

pub(crate) fn apply(chassis: &mut Obj) {
    if !WHEELS.extends(chassis) || WHEELS.own(chassis) & 8 != 0 {
        chassis.call("_apply_wheel_tunables", &[]);
        return;
    }
    let Some(tunables) = obj(chassis, "tunables") else {
        return;
    };
    let rear = chassis
        .get("_handbrake_wheels")
        .to::<Array<Gd<VehicleWheel3D>>>();
    let grip = chassis.get("_wheel_grip").to::<VarDictionary>();
    let slip = num(&tunables, "friction_slip");
    let rear_slip = slip * num(&tunables, "rear_grip_fraction");
    for mut wheel in chassis
        .get("_wheels")
        .to::<Array<Gd<VehicleWheel3D>>>()
        .iter_shared()
    {
        for field in [
            "suspension_travel",
            "suspension_stiffness",
            "damping_compression",
            "damping_relaxation",
        ] {
            wheel.set(field, &tunables.get(field));
        }
        let factor = grip.get(&wheel).map_or(1., |v| float(&v));
        let base = if rear.contains(&wheel) {
            rear_slip
        } else {
            slip
        };
        wheel.set("wheel_friction_slip", &(base * factor).to_variant());
    }
    chassis.set("_rear_grip_held", &false.to_variant());
}

fn stock(chassis: &Obj, vehicle: &Obj, tunables: &Obj) -> bool {
    if !WHEELS.extends(chassis)
        || !CHASSIS.extends(chassis)
        || CHASSIS.own(chassis) != 0
        || !VEHICLE.extends(vehicle)
        || VEHICLE.own(vehicle) != 0
        || !SETTINGS.extends(tunables)
        || SETTINGS.own(tunables) != 0
    {
        return false;
    }
    if TRUCK.extends(chassis) {
        TRUCK.own(chassis) == 0 && WHEELS.own(chassis) & 0xf0 == 0
    } else {
        WHEELS.own(chassis) & 0xf3 == 0
    }
}

pub(crate) fn drive(chassis: &mut Obj, command_value: Variant, delta: f64) {
    let (Some(vehicle), Some(tunables)) = (obj(chassis, "vehicle"), obj(chassis, "tunables"))
    else {
        return;
    };
    if !stock(chassis, &vehicle, &tunables) {
        chassis.call("drive", vslice![command_value, delta]);
        return;
    }
    if !vehicle.get("alive").booleanize() {
        return;
    }
    let Some(body) = obj(&vehicle, "node").and_then(|node| node.try_cast::<VehicleBody3D>().ok())
    else {
        return;
    };
    let cmd = command(command_value.try_to().ok());
    let speed = motion(&body.clone().upcast()).forward_speed();
    let handling = NAMES.with(|names| names.handling(&tunables));
    let steering = handling.steer(num(chassis, "steering"), cmd.steer, speed, delta);
    chassis.set("steering", &steering.to_variant());
    let force = if TRUCK.extends(chassis) {
        let Ok(mut line) = chassis
            .get("line")
            .try_to::<Gd<crate::delivery::drive::GSSimDeliveryDrive>>()
        else {
            return;
        };
        line.bind_mut()
            .step(body.clone().upcast(), speed, cmd.throttle, delta)
    } else {
        handling.engine(cmd.throttle, speed)
    };
    let wheels = chassis.get("_wheels").to::<Array<Gd<VehicleWheel3D>>>();
    let hand = chassis
        .get("_handbrake_wheels")
        .to::<Array<Gd<VehicleWheel3D>>>();
    let driven = chassis.get("_driven_wheels").to::<AnyArray>().len();
    let mut wheeled = Wheeled {
        held: hand.len(),
        wheels: wheels
            .iter_shared()
            .map(|wheel| {
                let held = hand.contains(&wheel);
                (wheel, held)
            })
            .collect(),
        driven,
        body,
    };
    let measured = if wheeled.body.is_inside_tree() {
        wheeled.body.get_physics_process_delta_time()
    } else {
        0.
    };
    let step = if measured > 0. {
        measured
    } else {
        1.0 / Engine::singleton().get_physics_ticks_per_second().max(1) as f64
    };
    wheeled.push(&handling, &cmd, steering, force, step);
    rear(
        chassis,
        &tunables,
        cmd.handbrake && num(&tunables, "handbrake_grip_fraction") < 1.,
    );
}

#[godot_api]
impl GSSimVehicleRig {
    #[func]
    fn rear_grip(mut chassis: Obj, hand: bool) {
        if let Some(tunables) = obj(&chassis, "tunables") {
            rear(&mut chassis, &tunables, hand);
        }
    }
    #[func]
    fn apply_wheels(mut chassis: Obj) {
        apply(&mut chassis);
    }
}
