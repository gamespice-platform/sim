//! A vehicle game's per-tick and per-frame bridge: a rider's command, shots at hulls, who is on foot, and the
//! replication pull and draw. The game's scripts are the spec and remain the fallback.

use godot::builtin::{AnyArray, AnyDictionary, EulerOrder};
use godot::classes::{Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_vehicle::ride;

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// A GDScript number: `try_to::<f64>` alone refuses an int.
fn num(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|i| i as f64))
}

fn float(of: &Gd<Object>, name: &str) -> f64 {
    num(&of.get(name)).unwrap_or(0.0)
}

fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Option<Gd<Object>>>().ok().flatten()
}

fn wrap(value: f64, low: f64, high: f64) -> f64 {
    let range = high - low;
    value - range * ((value - low) / range).floor()
}

/// `FcVehicleInput.ride`'s command: the look in the hull's frame and the keys written onto a reused command.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleRider {}

#[godot_api]
impl GSSimVehicleRider {
    /// Yaw (positive left) and pitch (positive up) of a world look in degrees as the hull at `basis` sees it.
    #[func]
    fn hull_aim(basis: Basis, yaw_deg: f64, pitch_deg: f64) -> Vector2 {
        crate::calls::hit("GSSimVehicleRider.hull_aim");
        aim(basis, yaw_deg, pitch_deg)
    }

    /// Writes one tick's keys onto `command` and answers the hull aim of the look in degrees. `keys` is (handbrake, crouch, sprint) as bits 1, 2 and 4.
    #[func]
    fn drive(
        mut command: Gd<Object>,
        basis: Basis,
        yaw_deg: f64,
        pitch_deg: f64,
        stick: Vector2,
        keys: i64,
    ) -> Vector2 {
        crate::calls::hit("GSSimVehicleRider.drive");
        let at = aim(basis, yaw_deg, pitch_deg);
        let handbrake = keys & 1 != 0;
        command.set(
            "throttle",
            &f64::from(stick.y).clamp(-1.0, 1.0).to_variant(),
        );
        command.set("steer", &f64::from(stick.x).clamp(-1.0, 1.0).to_variant());
        command.set("handbrake", &handbrake.to_variant());
        command.set("brake", &f64::from(u8::from(handbrake)).to_variant());
        command.set("stunt", &(keys & 2 != 0).to_variant());
        command.set("boost", &(keys & 4 != 0).to_variant());
        command.set("exit_requested", &false.to_variant());
        command.set("aim_yaw", &f64::from(at.x).to_variant());
        command.set("aim_pitch", &f64::from(at.y).to_variant());
        for axis in ["yaw", "roll", "pitch"] {
            command.set(axis, &0.0f64.to_variant());
        }
        at
    }

    /// The flying seat's keys after [method drive]: the rudder is the steer, the mouse rolls and pitches. `held`'s
    /// `yaw`, `pitch`, `roll` and `stick` are read and written; `gain`, `hold` and `jump`
    /// (degrees) are the script's constants.
    #[func]
    fn jet(
        mut command: Gd<Object>,
        mut held: VarDictionary,
        yaw_deg: f64,
        pitch_deg: f64,
        gain: f64,
        hold: f64,
        jump: f64,
    ) {
        crate::calls::hit("GSSimVehicleRider.jet");
        let number =
            |held: &VarDictionary, key: &str| held.get(key).and_then(|v| num(&v)).unwrap_or(0.0);
        let yawed = wrap(yaw_deg - number(&held, "yaw"), -180.0, 180.0);
        let pitched = pitch_deg - number(&held, "pitch");
        let (roll, pitch) = ride::jet_stick(
            (number(&held, "roll"), number(&held, "stick")),
            yawed,
            pitched,
            gain,
            hold,
            jump,
        );
        held.set("yaw", yaw_deg);
        held.set("pitch", pitch_deg);
        held.set("roll", roll);
        held.set("stick", pitch);
        let rudder = command.get("steer");
        command.set("yaw", &rudder);
        command.set("steer", &0.0f64.to_variant());
        command.set("roll", &roll.to_variant());
        command.set("pitch", &pitch.to_variant());
    }
}

fn aim(basis: Basis, yaw_deg: f64, pitch_deg: f64) -> Vector2 {
    let angles = Vector3::new(
        pitch_deg.to_radians() as real,
        yaw_deg.to_radians() as real,
        0.0,
    );
    let world = Basis::from_euler(EulerOrder::YXZ, angles) * Vector3::FORWARD;
    let local = basis.orthonormalized().inverse() * world;
    Vector2::new(
        f64::from(-local.x).atan2(f64::from(-local.z)) as real,
        f64::from(local.y).clamp(-1.0, 1.0).asin() as real,
    )
}

/// `FcVehicles._shoot_vehicles`' casts: only the pellets that pass near a vehicle are cast.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleShots {
    at: PackedVector3Array,
    reach: PackedFloat64Array,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimVehicleShots {
    /// This tick's vehicles: where each node is and how far from it its hull may be struck.
    #[func]
    fn hulls(&mut self, at: PackedVector3Array, reach: PackedFloat64Array) {
        crate::calls::hit("GSSimVehicleShots.hulls");
        self.at = at;
        self.reach = reach;
    }

    /// Walls the next casts pass through (an aircraft's sky box); an invalid RID for none.
    #[func]
    fn through(&mut self, walls: Rid) {
        crate::calls::hit("GSSimVehicleShots.through");
        let mut exclude: Array<Rid> = Array::new();
        if walls.is_valid() {
            exclude.push(walls);
        }
        self.query
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
            .set_exclude(&exclude);
    }

    /// The first pellet at or after `start` whose ray strikes something near a vehicle, as `[index, collider]`;
    /// empty when none does.
    #[func]
    fn next(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        origin: Vector3,
        directions: AnyArray,
        length: f64,
        start: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimVehicleShots.next");
        let mut out = VarArray::new();
        for i in start.max(0) as usize..directions.len() {
            let Some(direction) = directions.get(i).and_then(|v| v.try_to::<Vector3>().ok()) else {
                continue;
            };
            let unit = v3(direction.normalized());
            let span = length * f64::from(direction.length());
            let near = self
                .at
                .as_slice()
                .iter()
                .zip(self.reach.as_slice())
                .any(|(&at, &r)| ride::segment_near(v3(origin), unit, span, v3(at), r));
            if !near {
                continue;
            }
            let query = self
                .query
                .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
            query.set_from(origin);
            query.set_to(origin + direction * length as real);
            let hit = space.intersect_ray(&*query);
            if let Some(collider) = hit.get("collider") {
                out.push(&(i as i64).to_variant());
                out.push(&collider);
                return out;
            }
        }
        out
    }
}

/// The scans over the players a vehicle game makes each tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleCrowd {}

#[godot_api]
impl GSSimVehicleCrowd {
    /// `[ids, feet]` of the players alive and in no seat of `seated`, in order.
    #[func]
    fn on_foot(players: AnyArray, seated: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimVehicleCrowd.on_foot");
        let mut ids = PackedInt64Array::new();
        let mut feet = PackedVector3Array::new();
        for player in players.iter_shared() {
            let Ok(mut player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            if !player.call("is_alive", &[]).booleanize() {
                continue;
            }
            let id = player.get("player_id");
            if seated.contains_key(&id) {
                continue;
            }
            ids.push(id.try_to::<i64>().unwrap_or(0));
            feet.push(
                player
                    .get("position")
                    .try_to::<Vector3>()
                    .unwrap_or_default(),
            );
        }
        let mut out = VarArray::new();
        out.push(&ids.to_variant());
        out.push(&feet.to_variant());
        out
    }

    /// The living player nearest `from` who is not `me` and, when `me` has a team above 0, not on it, else null.
    /// `team_of(player_id)` is only asked about a player nearer than the best so far.
    #[func]
    fn nearest_enemy(
        players: AnyArray,
        me: Gd<Object>,
        from: Vector3,
        team_of: Callable,
    ) -> Variant {
        crate::calls::hit("GSSimVehicleCrowd.nearest_enemy");
        let team = |player: &Gd<Object>| {
            team_of
                .call(&[player.get("player_id")])
                .try_to::<i64>()
                .unwrap_or(0)
        };
        let mine = team(&me);
        let mut best = Variant::nil();
        let mut range = f64::INFINITY;
        for entry in players.iter_shared() {
            let Ok(mut player) = entry.try_to::<Gd<Object>>() else {
                continue;
            };
            if player == me || !player.call("is_alive", &[]).booleanize() {
                continue;
            }
            let at = player
                .get("position")
                .try_to::<Vector3>()
                .unwrap_or_default();
            let away = f64::from(from.distance_squared_to(at));
            if away >= range || (mine > 0 && team(&player) == mine) {
                continue;
            }
            range = away;
            best = entry;
        }
        best
    }
}

/// The replication pull and draw of a vehicle whose behaviour keeps its wire in a `values` dictionary.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleWire {}

#[godot_api]
impl GSSimVehicleWire {
    /// `GSVehicleNetSync.pull` plus the riders (`riders[i]` names seat `i`) and the horn, for a living vehicle.
    #[func]
    fn pull(mut vehicle: Gd<Object>, mut values: VarDictionary, riders: AnyArray) {
        crate::calls::hit("GSSimVehicleWire.pull");
        let (Some(node), Some(def)) = (object(&vehicle, "node"), object(&vehicle, "def")) else {
            return;
        };
        let Ok(node) = node.try_cast::<Node3D>() else {
            return;
        };
        let speed = vehicle.call("speed", &[]).try_to::<f64>().unwrap_or(0.0);
        let put = |values: &mut VarDictionary, key: &str, value: Variant| {
            values.set(&StringName::from(key), &value);
        };
        let at = node.get_global_transform();
        put(&mut values, "net_position", at.origin.to_variant());
        put(
            &mut values,
            "net_orientation",
            at.basis.get_quaternion().to_variant(),
        );
        put(
            &mut values,
            "net_speed",
            ((speed * 3.6).round() as i64).clamp(0, 4095).to_variant(),
        );
        let health = float(&vehicle, "health");
        let max = float(&def, "max_health");
        let destructible = vehicle.call("is_destructible", &[]).booleanize();
        let quantised = if !destructible {
            100
        } else if health <= 0.0 {
            0
        } else {
            ((health / max * 100.0).ceil() as i64).clamp(1, 100)
        };
        put(&mut values, "net_health", quantised.to_variant());
        let steering = object(&vehicle, "chassis").map_or(0.0, |c| float(&c, "steering"));
        put(
            &mut values,
            "net_steering",
            ((steering.to_degrees() / 90.0 * 127.0).round() as i64)
                .clamp(-127, 127)
                .to_variant(),
        );
        let Ok(seats) = def.get("seats").try_to::<AnyArray>() else {
            return;
        };
        let occupants = vehicle.get("occupants").try_to::<AnyDictionary>().ok();
        let mut mask = 0i64;
        for (i, seat) in seats.iter_shared().enumerate() {
            let rider = seat
                .try_to::<Gd<Object>>()
                .ok()
                .zip(occupants.as_ref())
                .and_then(|(seat, taken)| taken.get(&seat.get("id")));
            if rider.is_some() && i < 16 {
                mask |= 1 << i;
            }
            if let Some(name) = riders.get(i) {
                let id = rider.map_or(0, |r| r.stringify().to_int());
                values.set(&name, &id.to_variant());
            }
        }
        put(&mut values, "net_occupancy", mask.to_variant());
        let horn = vehicle
            .get("meta")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|m| m.get("horn"))
            .unwrap_or_else(|| 0.to_variant());
        put(&mut values, "net_horn", horn);
    }

    /// The mirror written from the wire: shown or hidden, and when present placed, with health, speed and horn.
    #[func]
    fn draw(mut vehicle: Gd<Object>, values: AnyDictionary) -> bool {
        crate::calls::hit("GSSimVehicleWire.draw");
        let Some(Ok(mut node)) = object(&vehicle, "node").map(|n| n.try_cast::<Node3D>()) else {
            return false;
        };
        let read = |key: &str| values.get(&StringName::from(key));
        let present = read("net_present").is_some_and(|v| v.booleanize());
        node.set_visible(present);
        vehicle.set("alive", &present.to_variant());
        if !present {
            return false;
        }
        let number = |key: &str| read(key).and_then(|v| num(&v)).unwrap_or(0.0);
        let mut turn = read("net_orientation")
            .and_then(|v| v.try_to::<Quaternion>().ok())
            .unwrap_or(Quaternion::default());
        turn = if turn.length_squared() < 0.000001 {
            Quaternion::default()
        } else {
            turn.normalized()
        };
        let origin = read("net_position")
            .and_then(|v| v.try_to::<Vector3>().ok())
            .unwrap_or_default();
        node.set_global_transform(Transform3D::new(Basis::from_quaternion(turn), origin));
        if let Some(def) = object(&vehicle, "def") {
            let health = number("net_health") / 100.0 * float(&def, "max_health");
            vehicle.set("health", &health.to_variant());
        }
        if let Ok(meta) = vehicle.get("meta").try_to::<VarDictionary>() {
            let mut meta = meta.clone();
            meta.set("speed", number("net_speed") / 3.6);
            meta.set("horn", &read("net_horn").unwrap_or_else(|| 0.to_variant()));
        }
        true
    }

    /// Whether the seats of `vehicle_id` must be filled again: a rider changed from `seen`, or `seated` no longer
    /// holds a rider in their seat.
    #[func]
    fn stale(
        vehicle_id: i64,
        seats: AnyArray,
        riders: AnyArray,
        seen: PackedInt64Array,
        values: AnyDictionary,
        seated: AnyDictionary,
        present: bool,
    ) -> bool {
        crate::calls::hit("GSSimVehicleWire.stale");
        riders.iter_shared().enumerate().any(|(i, name)| {
            let rider = if present {
                values
                    .get(&name)
                    .and_then(|v| v.try_to::<i64>().ok())
                    .unwrap_or(0)
            } else {
                0
            };
            if rider != seen.get(i).unwrap_or(0) {
                return true;
            }
            if rider == 0 {
                return false;
            }
            let Some(held) = seated
                .get(rider)
                .and_then(|h| h.try_to::<AnyDictionary>().ok())
            else {
                return true;
            };
            let seat = seats
                .get(i)
                .and_then(|s| s.try_to::<Gd<Object>>().ok())
                .map(|s| s.get("id"));
            held.get("vehicle").and_then(|v| v.try_to::<i64>().ok()) != Some(vehicle_id)
                || held.get("seat").map(|s| s.stringify()) != seat.map(|s| s.stringify())
        })
    }
}
