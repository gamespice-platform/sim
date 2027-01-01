//! The riders' two halves of game-playlot's tick: each driver's movement keys become their vehicle's command before the
//! chassis tick, and each rider's movement state is put on their seat after it.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;

use super::tick::GSSimPlaylotTick;
use super::{child, flag, number, object, rows, vector};
use crate::stock::Stock;

/// `GSFpsCommand.BUTTON_JUMP` and `BUTTON_CROUCH`.
const JUMP: i64 = 1;
const CROUCH: i64 = 1 << 1;
/// `GSVehicleCommand.STOPPED_BELOW`, m/s: under it the brake pedal reverses.
const STOPPED_BELOW: f64 = 0.8;

static SPAWNER: Stock = Stock::new("gs_vehicle_spawner.gd", &["set_command"]);
static PLAYER: Stock = Stock::new("playlot_player.gd", &["pending_command", "adopt_ride"]);
const PENDING: u32 = 1;
const ADOPT: u32 = 2;

/// One rider: the player's id and node, and the vehicle's.
struct Rider {
    id: Variant,
    player: Gd<Object>,
    vehicle_id: Variant,
    vehicle: Gd<Object>,
}

/// Everybody riding a vehicle that is there.
fn riders(vehicles: &Gd<Object>, players: &AnyDictionary) -> Vec<Rider> {
    let table = |of: &Gd<Object>, name: &str| of.get(name).try_to::<AnyDictionary>().ok();
    let Some(seated) = child(vehicles, "ride").and_then(|ride| table(&ride, "_rider_vehicle"))
    else {
        return Vec::new();
    };
    if seated.is_empty() {
        return Vec::new();
    }
    let Some(all) = table(vehicles, "_vehicles") else {
        return Vec::new();
    };
    rows(players)
        .into_iter()
        .filter_map(|(id, player)| {
            let player = object(&player)?;
            if !flag(&player, "riding") {
                return None;
            }
            let vehicle_id = seated.get(&id)?;
            let vehicle = object(&all.get(&vehicle_id)?)?;
            Some(Rider {
                id,
                player,
                vehicle_id,
                vehicle,
            })
        })
        .collect()
}

/// `GSVehicleInstance.is_alive`: its node, while it lives.
fn body(vehicle: &Gd<Object>) -> Option<Gd<Node3D>> {
    child(vehicle, "node")?.try_cast().ok()
}

/// `GSVehicleInstance.velocity`.
fn velocity(vehicle: &Gd<Object>) -> Vector3 {
    body(vehicle)
        .and_then(|node| node.try_cast::<RigidBody3D>().ok())
        .map_or(Vector3::ZERO, |rigid| rigid.get_linear_velocity())
}

/// `GSVehicleInstance.driver`: whoever is in the first taken seat that drives.
fn driver(vehicle: &Gd<Object>) -> Option<Variant> {
    let seats = child(vehicle, "def")?
        .get("seats")
        .try_to::<AnyArray>()
        .ok()?;
    let occupants = vehicle.get("occupants").try_to::<AnyDictionary>().ok()?;
    seats.iter_shared().find_map(|seat| {
        let seat = object(&seat)?;
        if !flag(&seat, "drives") {
            return None;
        }
        occupants.get(&seat.get("id"))
    })
}

/// A number a clamp cannot be trusted with: NaN survives one, and one NaN in a physics body is there for the round.
fn finite(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

/// Writes `asked` (a `GSFpsCommand`) into `drive` (a new `GSVehicleCommand`) for a vehicle rolling at `forward`. W and S are
/// the throttle, A and D the wheel, crouch the brake and jump the handbrake; S brakes while the car still rolls forward.
fn drive_with(drive: &mut Gd<Object>, asked: &Gd<Object>, forward: f64) {
    let moved = asked
        .get("move")
        .try_to::<Vector2>()
        .unwrap_or(Vector2::ZERO);
    let buttons = asked.get("buttons").try_to_relaxed::<i64>().unwrap_or(0);
    let mut throttle = finite(f64::from(moved.y)).clamp(-1.0, 1.0);
    let mut brake = if buttons & CROUCH == 0 { 0.0 } else { 1.0 };
    if throttle < 0.0 && forward > STOPPED_BELOW {
        brake = f64::max(brake, -throttle);
        throttle = 0.0;
    } else if throttle > 0.0 && forward < -STOPPED_BELOW {
        brake = f64::max(brake, throttle);
        throttle = 0.0;
    }
    let angle = |name: &str| finite(number(&asked.get(name)).unwrap_or(0.0).to_radians());
    drive.set("throttle", &throttle.to_variant());
    drive.set(
        "steer",
        &finite(f64::from(moved.x)).clamp(-1.0, 1.0).to_variant(),
    );
    drive.set("brake", &brake.to_variant());
    drive.set("handbrake", &(buttons & JUMP != 0).to_variant());
    drive.set("aim_yaw", &angle("yaw").to_variant());
    drive.set("aim_pitch", &angle("pitch").to_variant());
}

#[godot_api(secondary)]
impl GSSimPlaylotTick {
    /// Turns each driver's movement keys into what their vehicle is asked for; a passenger's do nothing. `command` is
    /// `GSVehicleCommand`'s script. A spawner whose class has its own `set_command` is asked.
    #[func]
    pub(crate) fn drive_vehicles(
        &self,
        vehicles: Option<Gd<Object>>,
        players: AnyDictionary,
        mut command: Gd<Object>,
    ) {
        crate::calls::hit("GSSimPlaylotTick.drive_vehicles");
        let Some(mut vehicles) = vehicles else {
            return;
        };
        for rider in riders(&vehicles, &players) {
            let Rider {
                id,
                mut player,
                vehicle_id,
                mut vehicle,
            } = rider;
            let Some(node) = body(&vehicle) else {
                continue;
            };
            if driver(&vehicle).is_none_or(|at| at.stringify() != id.stringify()) {
                continue;
            }
            let asked = if PLAYER.own(&player) & PENDING == 0 {
                child(&player, "controller").and_then(|c| child(&c, "current_command"))
            } else {
                object(&player.call("pending_command", &[]))
            };
            let Some(mut drive) = object(&command.call("new", &[])) else {
                return;
            };
            if let Some(asked) = asked {
                let ahead = -node.get_global_transform().basis.col_c();
                drive_with(&mut drive, &asked, f64::from(velocity(&vehicle).dot(ahead)));
            }
            if SPAWNER.own(&vehicles) == 0 {
                vehicle.set("command", &drive.to_variant());
            } else {
                vehicles.call("set_command", &[vehicle_id, id, drive.to_variant()]);
            }
        }
    }

    /// Keeps each rider's movement state on the seat their node is carried in, at the vehicle's velocity: the timer, the
    /// NPCs' list, the HUD and the net sync read the state. After the vehicles tick and before a timer is fed.
    #[func]
    pub(crate) fn carry_riders(&self, vehicles: Option<Gd<Object>>, players: AnyDictionary) {
        crate::calls::hit("GSSimPlaylotTick.carry_riders");
        let Some(vehicles) = vehicles else {
            return;
        };
        for Rider {
            mut player,
            vehicle,
            ..
        } in riders(&vehicles, &players)
        {
            let at = vector(&player, "global_position").to_variant();
            let moving = velocity(&vehicle).to_variant();
            if PLAYER.own(&player) & ADOPT != 0 {
                player.call("adopt_ride", &[at, moving]);
            } else if let Some(mut state) = super::state_of(&player) {
                state.set("position", &at);
                state.set("velocity", &moving);
            }
        }
    }
}
