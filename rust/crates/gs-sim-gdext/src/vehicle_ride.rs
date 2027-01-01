//! Seat admission, exit clearance and the driver's command.
mod handover;
mod lifecycle;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use crate::vehicle_people::{body, lives, speed};
use godot::builtin::AnyArray;
use godot::classes::{CapsuleShape3D, CollisionObject3D, PhysicsShapeQueryParameters3D};
use godot::prelude::*;
use handover::{Refused, eject, read, stow};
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
        return vehicle.clone().call("seat_of", vslice![*rider]).to();
    }
    seat_held(vehicle, rider)
}
/// The seat a rider is in, or empty.
pub(crate) fn seat_held(vehicle: &Obj, rider: &StringName) -> StringName {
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
    at_the_wheel(vehicle)
}
/// Who is in the first driving seat anybody is in, or empty.
pub(crate) fn at_the_wheel(vehicle: &Obj) -> StringName {
    let Some(mut def) = obj(vehicle, "def") else {
        return StringName::default();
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
        return def.call("get_seat", vslice![*id]).try_to().ok();
    }
    if id.is_empty() && VEHICLE.own(vehicle) & 4 != 0 {
        return vehicle.clone().call("first_free_seat", &[]).try_to().ok();
    }
    if id.is_empty() {
        return free_seat(vehicle);
    }
    let id = id.to_variant();
    seats(&def).find(|s| s.get("id") == id)
}
fn seats(def: &Obj) -> impl Iterator<Item = Obj> {
    let seats = def.get("seats").to::<AnyArray>();
    (0..seats.len()).filter_map(move |i| seats.get(i)?.try_to::<Obj>().ok())
}
/// The first seat nobody is in: definition order, so the driver's comes first.
pub(crate) fn free_seat(vehicle: &Obj) -> Option<Obj> {
    let occupants = vehicle.get("occupants").to::<VarDictionary>();
    seats(&obj(vehicle, "def")?).find(|s| !occupants.contains_key(&s.get("id")))
}
/// Counts a refusal and says why.
fn turn_away(ride: &mut Obj, rider: &StringName, vehicle: &Variant, reason: &GString) -> Refused {
    let refusal_count = (whole(ride, "refusal_count") + 1).to_variant();
    ride.set(
        "refusal_count",
        &refusal_count,
    );
    ride.emit_signal("refused", vslice![*rider, *vehicle, *reason]);
    Refused::new("forbidden", &reason.to_string(), String::new())
}
/// `_refuse`, the game's own when it has one. No vehicle is an empty id.
fn refusal(ride: &mut Obj, rider: &StringName, vehicle: Option<&Obj>, reason: &GString) -> Refused {
    let id = vehicle
        .and_then(|v| obj(v, "def"))
        .map_or_else(|| StringName::default().to_variant(), |def| def.get("id"));
    if RIDE.own(ride) & 4 != 0 {
        let told = ride.call("_refuse", vslice![*rider, id, *reason]);
        let mut why = Refused::told(told.try_to::<Obj>().ok());
        why.message = reason.clone();
        return why;
    }
    turn_away(ride, rider, &id, reason)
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
        ride.emit_signal(signal, vslice![*vehicle, *rider, *seat, at]);
    } else {
        ride.emit_signal(signal, vslice![*vehicle, *rider, *seat]);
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
            .call("enter", vslice![*vehicle, *rider, Variant::nil(), *id])
            .try_to::<Obj>()
            .ok()?;
        return flag(&result, "ok").then(|| seat_name(vehicle, rider));
    }
    let seat = seated(ride, Some(vehicle), rider, None, id).ok()?;
    Some(seat.get("id").to())
}
/// Puts a rider in a seat, their node with them when the ride carries nodes. An empty id takes any seat.
fn seated(
    ride: &mut Obj,
    vehicle: Option<&Obj>,
    rider: &StringName,
    node: Option<Gd<Node3D>>,
    id: &StringName,
) -> Result<Obj, Refused> {
    let Some(vehicle) = vehicle.filter(|v| lives(v)) else {
        let gone = "That vehicle is not there any more.".into();
        return Err(refusal(ride, rider, None, &gone));
    };
    let mut occupied = ride.get("_rider_vehicle").to::<VarDictionary>();
    let error = if rider.is_empty() {
        "A rider needs an id."
    } else if occupied.contains_key(rider) {
        "You are already in a vehicle."
    } else {
        ""
    };
    if !error.is_empty() {
        return Err(refusal(ride, rider, Some(vehicle), &error.into()));
    }
    let check = ride.get("entry_check").to::<Callable>();
    if check.is_valid() {
        let why = check.call(vslice![*rider, *vehicle]).stringify();
        if !why.is_empty() {
            return Err(refusal(ride, rider, Some(vehicle), &why));
        }
    }
    let Some(seat) = seat(vehicle, id) else {
        let reason = if id.is_empty() {
            "That vehicle is full."
        } else {
            "No such seat."
        };
        return Err(refusal(ride, rider, Some(vehicle), &reason.into()));
    };
    let name = seat.get("id").to::<StringName>();
    let mut riders = vehicle.get("occupants").to::<VarDictionary>();
    let taken = if VEHICLE.own(vehicle) & 8 != 0 {
        vehicle
            .clone()
            .call("is_seat_taken", vslice![name])
            .booleanize()
    } else {
        riders.contains_key(&name)
    };
    if taken {
        let reason = "That seat is taken.".into();
        return Err(refusal(ride, rider, Some(vehicle), &reason));
    }
    riders.set(&name, rider);
    occupied.set(rider, &vehicle.get("instance_id"));
    if let Some(node) = node.filter(|_| flag(ride, "carry_rider_nodes")) {
        stow(ride, rider, node, vehicle, &seat);
    }
    let enter_count = (whole(ride, "enter_count") + 1).to_variant();
    ride.set(
        "enter_count",
        &enter_count,
    );
    note(ride, "on_seated", "entered", vehicle, rider, &seat, None);
    Ok(seat)
}
/// The bodies the exit sweep ignores: the vehicle's and those of everybody in it.
fn aboard(ride: &Obj, vehicle: &Obj) -> Array<Rid> {
    let mut excluded = Array::<Rid>::new();
    if let Some(body) = body(vehicle) {
        excluded.push(body.get_rid());
    }
    let stowed = ride.get("_stowed").to::<VarDictionary>();
    for (_, id) in vehicle.get("occupants").to::<VarDictionary>().iter_shared() {
        if let Some(node) = stowed
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok()?.get("node"))
            .and_then(|n| n.try_to::<Gd<CollisionObject3D>>().ok())
        {
            excluded.push(node.get_rid());
        }
    }
    excluded
}
fn clearance(
    ride: &mut Obj,
    vehicle: &Obj,
    seat: &Obj,
    node: &Gd<Node3D>,
) -> Result<Vector3, Refused> {
    if RIDE.own(ride) & 32 != 0 {
        let told = ride.call("find_exit_position", vslice![*vehicle, *seat]);
        return read(&told).map(|at| at.to());
    }
    place(ride, vehicle, seat, node)
}
/// The first of a seat's exits with room to stand. A hull on its side or its tail keeps only its heading, or the offsets
/// would point into the ground or the sky.
fn place(
    ride: &mut Obj,
    vehicle: &Obj,
    seat: &Obj,
    node: &Gd<Node3D>,
) -> Result<Vector3, Refused> {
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
    let excluded = if RIDE.own(ride) & 64 != 0 {
        ride.call("_exclusions", vslice![*vehicle]).to::<Array<Rid>>()
    } else {
        aboard(ride, vehicle)
    };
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
    Err(Refused::new(
        "state",
        "There is no room to get out here.",
        format!("{} places tried", exits.len()),
    ))
}
fn tuning(vehicle: &Obj) -> Option<Obj> {
    let mut def = obj(vehicle, "def")?;
    if DEF.own(&def) & 4 != 0 {
        def.call("tuning", &[]).try_to().ok()
    } else {
        obj(&def, "tunables")
    }
}
/// `may_exit`, the game's own when it has one.
fn can_leave(ride: &mut Obj, vehicle: &Obj) -> Result<(), Refused> {
    let tuning = tuning(vehicle);
    if RIDE.own(ride) & 16 != 0 {
        let tuning = tuning.map_or_else(Variant::nil, |t| t.to_variant());
        let told = ride.call("may_exit", vslice![*vehicle, tuning]);
        return read(&told).map(|_| ());
    }
    may_leave(vehicle, tuning.as_ref())
}
/// Whether anybody may get out right now. An overturned vehicle comes first: nobody can drive out of one, so its riders
/// may always leave it.
fn may_leave(vehicle: &Obj, tuning: Option<&Obj>) -> Result<(), Refused> {
    let inverted = if VEHICLE.own(vehicle) & 16 != 0 {
        vehicle.clone().call("is_inverted", &[]).booleanize()
    } else {
        lives(vehicle)
            && obj(vehicle, "node")
                .and_then(|n| n.try_cast::<Node3D>().ok())
                .is_some_and(|n| n.get_global_basis().col_b().y < 0.)
    };
    if inverted && tuning.is_none_or(|t| flag(t, "allow_exit_when_inverted")) {
        return Ok(());
    }
    let limit = tuning.map_or(4., |t| num(t, "max_exit_speed"));
    let fast = speed(vehicle);
    if limit > 0. && fast > limit {
        return Err(Refused::new(
            "state",
            "You are going too fast to get out.",
            format!("{fast:.1} m/s of {limit:.1} m/s"),
        ));
    }
    Ok(())
}
pub(crate) fn exit(ride: &mut Obj, vehicle: &mut Obj, rider: &StringName, force: bool) -> bool {
    leave(ride, vehicle, rider, force).is_ok()
}
/// `exit`, the game's own when it has one.
fn leave(
    ride: &mut Obj,
    vehicle: &Obj,
    rider: &StringName,
    force: bool,
) -> Result<Variant, Refused> {
    if !RIDE.extends(ride) || RIDE.own(ride) & 2 != 0 {
        let told = ride.call("exit", vslice![*vehicle, *rider, force]);
        return read(&told);
    }
    unseated(ride, Some(vehicle), rider, force).map(|at| at.to_variant())
}
/// Takes a rider out of a vehicle, if there is room to stand. A forced exit with no room leaves them where the vehicle
/// is. A vehicle that is gone only has its bookkeeping undone.
fn unseated(
    ride: &mut Obj,
    vehicle: Option<&Obj>,
    rider: &StringName,
    force: bool,
) -> Result<Vector3, Refused> {
    let living = vehicle.filter(|v| lives(v)).and_then(|v| {
        let node = obj(v, "node")?.try_cast::<Node3D>().ok()?;
        Some((v, node))
    });
    let Some((vehicle, node)) = living else {
        return eject(ride, rider, Vector3::ZERO);
    };
    let id = seat_name(vehicle, rider);
    let Some(seat) = (!id.is_empty()).then(|| seat(vehicle, &id)).flatten() else {
        let reason = "You are not in that vehicle.".into();
        return Err(refusal(ride, rider, Some(vehicle), &reason));
    };
    if !force && let Err(why) = can_leave(ride, vehicle) {
        return Err(refusal(ride, rider, Some(vehicle), &why.message));
    }
    let at = match clearance(ride, vehicle, &seat, &node) {
        Ok(at) => at,
        Err(why) if !force => {
            return Err(refusal(ride, rider, Some(vehicle), &why.message));
        }
        Err(_) if VEHICLE.own(vehicle) & 32 != 0 => vehicle.clone().call("position", &[]).to(),
        Err(_) => node.get_global_position(),
    };
    vehicle.get("occupants").to::<VarDictionary>().remove(&id);
    let out = eject(ride, rider, at);
    let exit_count = (whole(ride, "exit_count") + 1).to_variant();
    ride.set("exit_count", &exit_count);
    note(
        ride,
        "on_unseated",
        "exited",
        vehicle,
        rider,
        &seat,
        Some(at),
    );
    out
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
        spawner.call("set_command", vslice![instance, *rider, *command]);
        return;
    }
    let _ = ordered(spawner, instance, rider, command);
}
/// Hands a vehicle its driver's command: only the driver's is taken. An exit asked for between ticks waits for the next
/// one, as its sweep may only run in the physics step.
fn ordered(
    spawner: &mut Obj,
    instance: i64,
    rider: &StringName,
    command: &Variant,
) -> Result<Variant, Refused> {
    let Some(mut vehicle) = vehicle(spawner, instance).filter(lives) else {
        return Err(Refused::new(
            "state",
            "That vehicle is not there.",
            String::new(),
        ));
    };
    if driver(&vehicle) != *rider {
        return Err(Refused::new(
            "forbidden",
            "You are not driving that vehicle.",
            String::new(),
        ));
    }
    vehicle.set("command", command);
    let Ok(mut command) = command.try_to::<Obj>() else {
        return Ok(Variant::nil());
    };
    if !flag(&command, "exit_requested") {
        return Ok(Variant::nil());
    }
    command.set("exit_requested", &false.to_variant());
    if !flag(spawner, "_stepping") {
        let mut deferred = spawner.get("_deferred").to::<Array<VarDictionary>>();
        deferred.push(&vdict! {"kind":&StringName::from("exit"),"id":instance,"rider":rider});
        return Ok(Variant::nil());
    }
    match obj(spawner, "ride") {
        Some(mut ride) => leave(&mut ride, &vehicle, rider, false),
        None => Ok(Variant::nil()),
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
