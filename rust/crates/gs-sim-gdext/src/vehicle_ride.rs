//! Seat admission, exit clearance and the driver's command.
mod lifecycle;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use crate::vehicle_people::{body, lives, speed};
use godot::builtin::AnyArray;
use godot::classes::{CapsuleShape3D, CollisionObject3D, PhysicsShapeQueryParameters3D};
use godot::prelude::*;
pub(crate) use lifecycle::damage;
type Obj = Gd<Object>;
static RIDE: Stock = Stock::new(
    "gs_vehicle_ride.gd",
    &[
        "enter",
        "exit",
        "_refuse",
        "_eject",
        "may_exit",
        "find_exit_position",
        "_exclusions",
    ],
);
static VEHICLE: Stock = Stock::new(
    "gs_vehicle_instance.gd",
    &[
        "driver",
        "seat_of",
        "first_free_seat",
        "is_seat_taken",
        "is_inverted",
        "position",
    ],
);
static SPAWNER: Stock = Stock::new(
    "gs_vehicle_spawner.gd",
    &["set_command", "get_vehicle", "_run_deferred"],
);
static DEF: Stock = Stock::new("gs_vehicle_def.gd", &["driver_seats", "get_seat", "tuning"]);
pub(crate) fn seat_name(vehicle: &Obj, rider: &StringName) -> StringName {
    if VEHICLE.own(vehicle) & 2 != 0 {
        return vehicle.clone().call("seat_of", vslice![rider]).to();
    }
    vehicle
        .get("occupants")
        .to::<VarDictionary>()
        .iter_shared()
        .find_map(|(key, value)| (value.to::<StringName>() == *rider).then(|| key.to()))
        .unwrap_or_default()
}
pub(crate) fn driver(vehicle: &Obj) -> StringName {
    if VEHICLE.own(vehicle) & 1 != 0 {
        return vehicle.clone().call("driver", &[]).to();
    }
    let Some(mut def) = obj(vehicle, "def") else {
        return StringName::new();
    };
    let occupants = vehicle.get("occupants").to::<VarDictionary>();
    let custom = DEF.own(&def) & 1 != 0;
    let seats = if custom {
        def.call("driver_seats", &[])
    } else {
        def.get("seats")
    };
    seats
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|s| s.try_to::<Obj>().ok())
        .filter(|s| custom || flag(s, "drives"))
        .find_map(|s| occupants.get(&s.get("id")).map(|v| v.to()))
        .unwrap_or_default()
}
fn seat(vehicle: &Obj, id: &StringName) -> Option<Obj> {
    let mut def = obj(vehicle, "def")?;
    if !id.is_empty() && DEF.own(&def) & 2 != 0 {
        return def.call("get_seat", vslice![id]).try_to().ok();
    }
    if id.is_empty() && VEHICLE.own(vehicle) & 4 != 0 {
        return vehicle.clone().call("first_free_seat", &[]).try_to().ok();
    }
    let occupants = vehicle.get("occupants").to::<VarDictionary>();
    def.get("seats")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|s| {
            let name = s.get("id");
            if id.is_empty() {
                !occupants.contains_key(&name)
            } else {
                name == id.to_variant()
            }
        })
}
fn refusal(ride: &mut Obj, rider: &StringName, vehicle: &Obj, reason: &GString) -> bool {
    let id =
        obj(vehicle, "def").map_or_else(|| StringName::new().to_variant(), |def| def.get("id"));
    if RIDE.own(ride) & 4 != 0 {
        ride.call("_refuse", vslice![rider, id, reason]);
    } else {
        ride.set(
            "refusal_count",
            &(whole(ride, "refusal_count") + 1).to_variant(),
        );
        ride.emit_signal("refused", vslice![rider, id, reason]);
    }
    false
}
fn note(
    ride: &mut Obj,
    hook: &str,
    signal: &str,
    vehicle: &Obj,
    rider: &StringName,
    seat: &Obj,
    at: Option<Vector3>,
) {
    let mut args = varray![rider, vehicle, seat];
    if let Some(at) = at {
        args.push(&at.to_variant());
    }
    let call = ride.get(hook).to::<Callable>();
    if call.is_valid() {
        call.call(&args.iter_shared().collect::<Vec<_>>());
    }
    if let Some(at) = at {
        ride.emit_signal(signal, vslice![vehicle, rider, seat, at]);
    } else {
        ride.emit_signal(signal, vslice![vehicle, rider, seat]);
    }
}
pub(crate) fn enter(
    ride: &mut Obj,
    vehicle: &mut Obj,
    rider: &StringName,
    id: &StringName,
) -> Option<StringName> {
    if !RIDE.extends(ride) || RIDE.own(ride) & 1 != 0 {
        let result = ride
            .call("enter", vslice![vehicle, rider, Variant::nil(), id])
            .try_to::<Obj>()
            .ok()?;
        return flag(&result, "ok").then(|| seat_name(vehicle, rider));
    }
    let mut occupied = ride.get("_rider_vehicle").to::<VarDictionary>();
    let error = if !lives(vehicle) {
        "That vehicle is not there any more."
    } else if rider.is_empty() {
        "A rider needs an id."
    } else if occupied.contains_key(rider) {
        "You are already in a vehicle."
    } else {
        ""
    };
    if !error.is_empty() {
        refusal(ride, rider, vehicle, &error.into());
        return None;
    }
    let check = ride.get("entry_check").to::<Callable>();
    if check.is_valid() {
        let why = check.call(vslice![rider, vehicle]).stringify();
        if !why.is_empty() {
            refusal(ride, rider, vehicle, &why);
            return None;
        }
    }
    let Some(seat) = seat(vehicle, id) else {
        let reason = if id.is_empty() {
            "That vehicle is full."
        } else {
            "No such seat."
        };
        refusal(ride, rider, vehicle, &reason.into());
        return None;
    };
    let name = seat.get("id").to::<StringName>();
    let mut riders = vehicle.get("occupants").to::<VarDictionary>();
    if riders.contains_key(&name) {
        refusal(ride, rider, vehicle, &"That seat is taken.".into());
        return None;
    }
    riders.set(&name, rider);
    occupied.set(rider, vehicle.get("instance_id"));
    ride.set(
        "enter_count",
        &(whole(ride, "enter_count") + 1).to_variant(),
    );
    note(ride, "on_seated", "entered", vehicle, rider, &seat, None);
    Some(name)
}
fn clearance(
    ride: &mut Obj,
    vehicle: &Obj,
    seat: &Obj,
    node: &Gd<Node3D>,
) -> Result<Vector3, GString> {
    if RIDE.own(ride) & 32 != 0 {
        let result = ride
            .call("find_exit_position", vslice![vehicle, seat])
            .to::<Obj>();
        if flag(&result, "ok") {
            return Ok(result.get("_value").to());
        }
        return Err(obj(&result, "error").map_or_else(GString::new, |e| e.get("message").to()));
    }
    let mut frame = node.get_global_transform();
    let mut right = frame.basis.col_a();
    right.y = 0.;
    if frame.basis.col_b().y <= 0.85 && right.length() >= 0.1 {
        right = right.normalized_or_zero();
        frame.basis = Basis::from_cols(right, Vector3::UP, right.cross(Vector3::UP));
    }
    let exits = seat.get("exit_offsets").to::<Array<Vector3>>();
    let Some(mut space) = node.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
        return Ok(frame * exits.at(0));
    };
    let mut capsule = CapsuleShape3D::new_gd();
    let height = num(seat, "exit_height") as f32;
    capsule.set_radius(num(seat, "exit_clearance") as f32);
    capsule.set_height(height);
    let mut query = PhysicsShapeQueryParameters3D::new_gd();
    query.set_shape(&capsule);
    query.set_collision_mask(whole(ride, "exit_mask") as u32);
    let mut excluded = Array::<Rid>::new();
    if RIDE.own(ride) & 64 != 0 {
        excluded = ride.call("_exclusions", vslice![vehicle]).to();
    } else {
        if let Some(body) = body(vehicle) {
            excluded.push(body.get_rid());
        }
        let stowed = ride.get("_stowed").to::<VarDictionary>();
        for (_, id) in vehicle.get("occupants").to::<VarDictionary>().iter_shared() {
            if let Some(node) = stowed
                .get(&id)
                .and_then(|v| v.to::<VarDictionary>().get("node"))
                .and_then(|n| n.try_to::<Gd<CollisionObject3D>>().ok())
            {
                excluded.push(node.get_rid());
            }
        }
    }
    query.set_exclude(&excluded);
    for offset in exits.iter_shared() {
        for lift in [0., 0.2, 0.4] {
            let candidate = frame * offset + Vector3::UP * lift;
            query.set_transform(Transform3D::new(
                Basis::IDENTITY,
                candidate + Vector3::UP * height * 0.5,
            ));
            if space
                .intersect_shape_ex(&query)
                .max_results(1)
                .done()
                .is_empty()
            {
                return Ok(candidate);
            }
        }
    }
    Err("There is no room to get out here.".into())
}
fn can_leave(ride: &mut Obj, vehicle: &Obj, node: &Gd<Node3D>) -> Option<GString> {
    let mut def = obj(vehicle, "def")?;
    let tuning = if DEF.own(&def) & 4 != 0 {
        def.call("tuning", &[]).try_to().ok()
    } else {
        obj(&def, "tunables")
    };
    if RIDE.own(ride) & 16 != 0 {
        let result = ride.call("may_exit", vslice![vehicle, tuning]).to::<Obj>();
        return obj(&result, "error").map(|e| e.get("message").to());
    }
    let inverted = if VEHICLE.own(vehicle) & 16 != 0 {
        vehicle.clone().call("is_inverted", &[]).booleanize()
    } else {
        node.get_global_basis().col_b().y < 0.
    };
    if inverted
        && tuning
            .as_ref()
            .is_none_or(|t| flag(t, "allow_exit_when_inverted"))
    {
        return None;
    }
    let limit = tuning.as_ref().map_or(4., |t| num(t, "max_exit_speed"));
    (limit > 0. && speed(vehicle) > limit).then(|| "You are going too fast to get out.".into())
}
pub(crate) fn exit(ride: &mut Obj, vehicle: &mut Obj, rider: &StringName, force: bool) -> bool {
    let stowed = ride.get("_stowed").to::<VarDictionary>();
    if !RIDE.extends(ride) || RIDE.own(ride) & 2 != 0 || stowed.contains_key(rider) {
        return ride
            .call("exit", vslice![vehicle, rider, force])
            .try_to::<Obj>()
            .is_ok_and(|r| flag(&r, "ok"));
    }
    let mut riders = ride.get("_rider_vehicle").to::<VarDictionary>();
    let Some(node) = obj(vehicle, "node")
        .and_then(|n| n.try_cast::<Node3D>().ok())
        .filter(|_| lives(vehicle))
    else {
        riders.remove(rider);
        return true;
    };
    let id = seat_name(vehicle, rider);
    let Some(seat) = seat(vehicle, &id).filter(|_| !id.is_empty()) else {
        return refusal(ride, rider, vehicle, &"You are not in that vehicle.".into());
    };
    if !force && let Some(reason) = can_leave(ride, vehicle, &node) {
        return refusal(ride, rider, vehicle, &reason);
    }
    let at = match clearance(ride, vehicle, &seat, &node) {
        Ok(at) => at,
        Err(reason) if !force => return refusal(ride, rider, vehicle, &reason),
        Err(_) => node.get_global_position(),
    };
    vehicle.get("occupants").to::<VarDictionary>().remove(&id);
    if RIDE.own(ride) & 8 != 0 {
        ride.call("_eject", vslice![rider, at]);
    } else {
        riders.remove(rider);
    }
    ride.set("exit_count", &(whole(ride, "exit_count") + 1).to_variant());
    note(
        ride,
        "on_unseated",
        "exited",
        vehicle,
        rider,
        &seat,
        Some(at),
    );
    true
}
fn vehicle(spawner: &mut Obj, instance: i64) -> Option<Obj> {
    if SPAWNER.own(spawner) & 2 != 0 {
        return spawner.call("get_vehicle", vslice![instance]).try_to().ok();
    }
    spawner
        .get("_vehicles")
        .to::<godot::builtin::AnyDictionary>()
        .get(instance)?
        .try_to()
        .ok()
}
pub(crate) fn command(spawner: &mut Obj, instance: i64, rider: &StringName, command: &Variant) {
    if !SPAWNER.extends(spawner) || SPAWNER.own(spawner) & 1 != 0 {
        spawner.call("set_command", vslice![instance, rider, command]);
        return;
    }
    let Some(mut vehicle) = vehicle(spawner, instance).filter(lives) else {
        return;
    };
    if driver(&vehicle) != *rider {
        return;
    }
    vehicle.set("command", command);
    let Ok(mut command) = command.try_to::<Obj>() else {
        return;
    };
    if !flag(&command, "exit_requested") {
        return;
    }
    command.set("exit_requested", &false.to_variant());
    if !flag(spawner, "_stepping") {
        let mut deferred = spawner.get("_deferred").to::<Array<VarDictionary>>();
        deferred.push(&vdict! {"kind":StringName::from("exit"),"id":instance,"rider":rider});
    } else if let Some(mut ride) = obj(spawner, "ride") {
        exit(&mut ride, &mut vehicle, rider, false);
    }
}
pub(crate) fn deferred(spawner: &mut Obj) {
    if SPAWNER.own(spawner) & 4 != 0 {
        spawner.call("_run_deferred", &[]);
        return;
    }
    let work = spawner.get("_deferred").to::<Array<VarDictionary>>();
    spawner.set("_deferred", &Array::<VarDictionary>::new().to_variant());
    for entry in work.iter_shared() {
        let id = entry.at("id").to::<i64>();
        let Some(mut vehicle) = vehicle(spawner, id).filter(lives) else {
            continue;
        };
        match entry.at("kind").stringify().to_string().as_str() {
            "exit" => {
                if let Some(mut ride) = obj(spawner, "ride") {
                    exit(&mut ride, &mut vehicle, &entry.at("rider").to(), false);
                }
            }
            "destroy" => {
                lifecycle::destroy_now(spawner, &mut vehicle, id, &entry.at("by").to());
            }
            "remove" => {
                lifecycle::remove_now(spawner, &mut vehicle, id, &entry.at("reason").to());
            }
            _ => {}
        }
    }
}
