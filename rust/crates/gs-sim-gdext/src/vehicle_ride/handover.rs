//! `GSSimVehicleRide`: the hooks of `gs_vehicle_ride.gd`, one call each, and the rider's node on the way in and out.
use super::*;
use crate::gs_net::moderation::{fail, success};
use godot::classes::Script;
use godot::tools::try_load;

/// Why a handover did not happen. `made` is the result an overridden hook answered with.
pub(super) struct Refused {
    pub(super) code: &'static str,
    pub(super) message: GString,
    pub(super) detail: String,
    pub(super) made: Option<Obj>,
}

impl Refused {
    pub(super) fn new(code: &'static str, message: &str, detail: String) -> Self {
        Self {
            code,
            message: message.into(),
            detail,
            made: None,
        }
    }

    /// A hook's failed `GSResult`.
    pub(super) fn told(result: Option<Obj>) -> Self {
        let message = result
            .as_ref()
            .and_then(|r| obj(r, "error"))
            .map_or_else(GString::new, |e| e.get("message").stringify());
        Self {
            code: "state",
            message,
            detail: String::new(),
            made: result,
        }
    }
}

/// The `GSResult` a script hook returns.
pub(super) fn result(from: Result<Variant, Refused>) -> Variant {
    let made = match from {
        Ok(value) => success(value),
        Err(why) => why
            .made
            .or_else(|| fail(why.code, &why.message.to_string(), &why.detail)),
    };
    made.map_or_else(Variant::nil, |r| r.to_variant())
}

/// What a script hook's `GSResult` said.
pub(super) fn read(result: &Variant) -> Result<Variant, Refused> {
    match result.try_to::<Obj>() {
        Ok(r) if flag(&r, "ok") => Ok(r.get("_value")),
        Ok(r) => Err(Refused::told(Some(r))),
        Err(_) => Err(Refused::told(None)),
    }
}

/// An object of a stowed rider's record, unless it is gone.
fn kept<T: GodotClass + Inherits<Object>>(record: &VarDictionary, key: &str) -> Option<Gd<T>> {
    record
        .get(key)?
        .try_to::<Gd<T>>()
        .ok()
        .filter(|n| n.is_instance_valid())
}

fn warn(message: &str, fields: VarDictionary) {
    if let Ok(mut log) = try_load::<Script>("res://addons/gs_core/core/gs_log.gd") {
        log.call("warn", vslice!["vehicle.ride", message, fields]);
    }
}

/// Parks the rider's node in the seat and remembers where it was. Its collision goes: a rider still colliding inside the
/// vehicle shoves it at every step.
pub(super) fn stow(
    ride: &Obj,
    rider: &StringName,
    mut node: Gd<Node3D>,
    vehicle: &Obj,
    seat: &Obj,
) {
    let Some(root) = obj(vehicle, "node").and_then(|n| n.try_cast::<Node>().ok()) else {
        return;
    };
    let mut attach = root.clone();
    let path = seat.get("attach_path").to::<NodePath>();
    if !path.is_empty() {
        if let Some(found) = root.get_node_or_null(&path) {
            attach = found;
        } else {
            let of = obj(vehicle, "def").map_or_else(Variant::nil, |def| def.get("id"));
            let mut fields = VarDictionary::new();
            fields.set("vehicle", &of.stringify());
            fields.set("seat", &seat.get("id").stringify());
            fields.set("path", &path.to_variant().stringify());
            warn("a seat names a node its vehicle does not have", fields);
        }
    }
    let parent = node.get_parent();
    let mut record = VarDictionary::new();
    record.set("node", &node.to_variant());
    record.set(
        "parent",
        &parent
            .as_ref()
            .map_or_else(Variant::nil, |p| p.to_variant()),
    );
    record.set("transform", node.get_global_transform());
    let (mut layer, mut mask, mut solid) = (0i64, 0i64, false);
    if let Ok(mut collider) = node.clone().try_cast::<CollisionObject3D>() {
        layer = i64::from(collider.get_collision_layer());
        mask = i64::from(collider.get_collision_mask());
        solid = true;
        collider.set_collision_layer(0);
        collider.set_collision_mask(0);
    }
    record.set("layer", layer);
    record.set("mask", mask);
    record.set("had_collision", solid);
    ride.get("_stowed")
        .to::<VarDictionary>()
        .set(rider, &record.to_variant());
    if let Some(mut parent) = parent {
        parent.remove_child(&node);
    }
    attach.add_child(&node);
    node.set_position(seat.get("seat_offset").to::<Vector3>());
    node.set_rotation(Vector3::ZERO);
}

/// Undoes the stow: the node back where it came from, standing at `at`.
fn put_back(ride: &Obj, rider: &StringName, at: Vector3) -> Result<Vector3, Refused> {
    ride.get("_rider_vehicle")
        .to::<VarDictionary>()
        .remove(rider);
    let mut stowed = ride.get("_stowed").to::<VarDictionary>();
    let Some(record) = stowed
        .get(rider)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return Ok(at);
    };
    stowed.remove(rider);
    let Some(mut node) = kept::<Node3D>(&record, "node") else {
        return Ok(at);
    };
    if let Some(mut parent) = node.get_parent() {
        parent.remove_child(&node);
    }
    let Some(mut parent) = kept::<Node>(&record, "parent") else {
        return Err(Refused::new(
            "state",
            "The rider's world went away while they were riding.",
            rider.to_string(),
        ));
    };
    parent.add_child(&node);
    node.set_global_transform(Transform3D::new(Basis::IDENTITY, at));
    if flag_of(&record, "had_collision")
        && let Ok(mut collider) = node.try_cast::<CollisionObject3D>()
    {
        collider.set_collision_layer(number_of(&record, "layer"));
        collider.set_collision_mask(number_of(&record, "mask"));
    }
    Ok(at)
}

fn flag_of(record: &VarDictionary, key: &str) -> bool {
    record.get(key).is_some_and(|v| v.booleanize())
}

fn number_of(record: &VarDictionary, key: &str) -> u32 {
    record
        .get(key)
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(1) as u32
}

/// `_eject`, the game's own when it has one.
pub(super) fn eject(ride: &mut Obj, rider: &StringName, at: Vector3) -> Result<Vector3, Refused> {
    if RIDE.own(ride) & 8 != 0 {
        let told = ride.call("_eject", vslice![*rider, at]);
        return read(&told).map(|v| v.try_to().unwrap_or(at));
    }
    put_back(ride, rider, at)
}

/// The stock bodies of `gs_vehicle_ride.gd`'s hooks and of the spawner's `set_command`. Each runs the rule itself and
/// asks the script only for the other hooks a game overrides, so a game's hook may call its `super`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleRide {}

#[godot_api]
impl GSSimVehicleRide {
    #[func]
    fn enter(
        mut ride: Obj,
        vehicle: Option<Obj>,
        rider: StringName,
        node: Option<Gd<Node3D>>,
        seat: StringName,
    ) -> Variant {
        crate::calls::hit("GSSimVehicleRide.enter");
        result(seated(&mut ride, vehicle.as_ref(), &rider, node, &seat).map(|s| s.to_variant()))
    }

    #[func]
    fn exit(mut ride: Obj, vehicle: Option<Obj>, rider: StringName, force: bool) -> Variant {
        crate::calls::hit("GSSimVehicleRide.exit");
        result(unseated(&mut ride, vehicle.as_ref(), &rider, force).map(|at| at.to_variant()))
    }

    #[func]
    fn may_exit(vehicle: Obj, tunables: Option<Obj>) -> Variant {
        crate::calls::hit("GSSimVehicleRide.may_exit");
        let tunables = tunables.or_else(|| tuning(&vehicle));
        result(may_leave(&vehicle, tunables.as_ref()).map(|()| Variant::nil()))
    }

    #[func]
    fn find_exit_position(mut ride: Obj, vehicle: Option<Obj>, seat: Option<Obj>) -> Variant {
        crate::calls::hit("GSSimVehicleRide.find_exit_position");
        let found = vehicle.filter(lives).zip(seat).and_then(|(vehicle, seat)| {
            let node = obj(&vehicle, "node")?.try_cast::<Node3D>().ok()?;
            Some(place(&mut ride, &vehicle, &seat, &node))
        });
        let found = found.unwrap_or_else(|| {
            Err(Refused::new(
                "invalid",
                "Nothing to get out of.",
                String::new(),
            ))
        });
        result(found.map(|at| at.to_variant()))
    }

    #[func]
    fn exclusions(ride: Obj, vehicle: Obj) -> Array<Rid> {
        crate::calls::hit("GSSimVehicleRide.exclusions");
        aboard(&ride, &vehicle)
    }

    #[func]
    fn eject(ride: Obj, rider: StringName, at: Vector3) -> Variant {
        crate::calls::hit("GSSimVehicleRide.eject");
        result(put_back(&ride, &rider, at).map(|at| at.to_variant()))
    }

    #[func]
    fn refuse(mut ride: Obj, rider: StringName, vehicle: StringName, reason: GString) -> Variant {
        crate::calls::hit("GSSimVehicleRide.refuse");
        result(Err(turn_away(
            &mut ride,
            &rider,
            &vehicle.to_variant(),
            &reason,
        )))
    }

    /// `GSVehicleSpawner.set_command`.
    #[func]
    fn order(mut spawner: Obj, instance: i64, rider: StringName, command: Variant) -> Variant {
        crate::calls::hit("GSSimVehicleRide.order");
        result(ordered(&mut spawner, instance, &rider, &command))
    }
}
