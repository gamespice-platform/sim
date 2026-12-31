//! Fatal Contact's dynamic vehicle properties live in the behaviour's values dictionary.
//! The snapshot reader, writer and interpolator address that table directly.

use crate::game_frame::obj;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static VEHICLE: Stock = Stock::new(
    "fc_vehicle_net.gd",
    &[
        "_get",
        "_set",
        "_net_simulate",
        "pull",
        "_net_state_applied",
        "_net_interpolated",
    ],
);
const READ: u32 = 1;
const WRITE: u32 = 2;
const SIMULATE: u32 = 4;
const PULL: u32 = 8;
const APPLIED: u32 = 16;
const INTERPOLATED: u32 = 32;

fn stock(net: &Obj, hook: u32) -> bool {
    VEHICLE.extends(net) && VEHICLE.own(net) & hook == 0
}

pub(crate) fn read(net: &Obj) -> Option<VarDictionary> {
    if !stock(net, READ) {
        return None;
    }
    net.get("values").try_to().ok()
}

pub(crate) fn write(net: &mut Obj, name: &StringName, value: &Variant) -> bool {
    if !stock(net, WRITE) {
        return false;
    }
    let Ok(mut values) = net.get("values").try_to::<VarDictionary>() else {
        return false;
    };
    if !values.contains_key(name) {
        return false;
    }
    values.set(name, value);
    true
}

pub(crate) fn handles(net: &Obj) -> bool {
    VEHICLE.extends(net)
}

pub(crate) fn simulate(net: &Obj) -> bool {
    if !stock(net, SIMULATE) {
        return false;
    }
    if obj(net, "identity").is_some_and(|identity| identity.get("is_authoritative").booleanize()) {
        if stock(net, PULL) {
            crate::vehicle_game::GSSimVehicleWire::pull_pad(net.clone());
        } else {
            net.clone().call("pull", &[]);
        }
    }
    true
}

pub(crate) fn draw(net: &Obj, interpolating: bool) -> bool {
    if !stock(net, if interpolating { INTERPOLATED } else { APPLIED }) {
        return false;
    }
    let Ok(drawn) = net.get("drawn").try_to::<Callable>() else {
        return true;
    };
    if drawn.is_valid() {
        static MIRROR: crate::stock::Stock =
            crate::stock::Stock::new("fc_net_vehicles.gd", &["_draw"]);
        if let Some(owner) = drawn.object()
            && drawn.method_name().is_some_and(|m| m == "_draw")
            && MIRROR.extends(&owner)
            && MIRROR.own(&owner) == 0
        {
            crate::vehicle_game::GSSimVehicleWire::mirror(net.clone(), owner);
        } else {
            drawn.call(&[net.to_variant()]);
        }
    }
    true
}
