//! Driver, damage and place records on the reliable channel.
use super::{GSSimDeliveryTick, Obj, Stock, broadcast, dict, float, obj, peer_of, tell};
use godot::builtin::AnyArray;
use godot::prelude::*;
static WIRE: Stock = Stock::new(
    "dd_net_bridge.gd",
    &[
        "_driver_body",
        "_broadcast_driver",
        "_send_place",
        "_on_truck_damaged",
        "_apply_damage",
        "_apply_place",
        "_apply_bridge",
        "_apply_driver",
        "_apply_gone",
        "_trailer_state",
        "_apply_trailer_state",
    ],
);
fn driver(bridge: &Obj, key: &StringName) -> Option<Obj> {
    super::super::game::driver(&obj(bridge, "game")?, &key.to_variant())
}
pub(super) fn net_id(bridge: &Obj, body: &Obj) -> i64 {
    dict(bridge, "_net_of").get(body).map_or(0, |v| v.to())
}
fn damage(model: &mut Obj) -> VarDictionary {
    #[cfg(feature = "vehicle")]
    return crate::vehicle::damage::to_dict(model);
    #[cfg(not(feature = "vehicle"))]
    return model.call("to_dict", &[]).to();
}
fn trailer(bridge: &mut Obj, driver: &Obj) -> VarDictionary {
    if WIRE.own(bridge) & 512 != 0 {
        return bridge.call("_trailer_state", vslice![*driver]).to();
    }
    let Some(trailer) = obj(driver, "trailer") else {
        return VarDictionary::new();
    };
    let mut out = vdict! {"trailer_load"=>&trailer.get("load_spec")};
    if let Some(mut hurt) = obj(&trailer, "damage") {
        out.set("trailer_damage", &damage(&mut hurt));
        let wrecked =
            obj(&trailer, "wreck").is_some_and(|mut w| w.call("is_wrecked", &[]).booleanize());
        out.set("trailer_wrecked", wrecked);
    }
    out
}
pub(super) fn body(bridge: &mut Obj, key: &StringName) -> VarDictionary {
    if WIRE.own(bridge) & 1 != 0 {
        return bridge.call("_driver_body", vslice![*key]).to();
    }
    let Some(driver) = driver(bridge, key) else {
        return VarDictionary::new();
    };
    let truck = obj(&driver, "truck");
    let mut data = vdict! {"key"=>&GString::from(key),"name"=>&driver.get("name"),"bot"=>&driver.get("is_bot"),"solo"=>&driver.get("solo"),"flashlight"=>&driver.get("flashlight"),
    "net_id"=>truck.as_ref().map_or(0,|truck|net_id(bridge,truck)),"on_foot"=>&driver.get("on_foot"),
    "walker_net_id"=>obj(&driver,"walker").map_or(0,|walker|net_id(bridge,&walker)),"peer"=>peer_of(bridge,key)};
    let look = dict(&driver, "site_look");
    if !look.is_empty() {
        data.set("look", look);
    }
    if let Some(truck) = truck {
        data.set("truck_id", &truck.get("truck_id").stringify());
        data.set("def", &truck.get("def"));
        if let Some(trip) = obj(&driver, "trip") {
            data.set("route", &trip.get("route_id").stringify());
        }
        if let Some(trailer) = obj(&driver, "trailer") {
            data.set("trailer_net_id", net_id(bridge, &trailer));
        }
        if let Some(mut hurt) = obj(&truck, "damage") {
            data.set("damage", &damage(&mut hurt));
        }
        for (k, v) in trailer(bridge, &driver).iter_shared() {
            data.set(&k, &v);
        }
    }
    data
}
pub(super) fn publish(bridge: &mut Obj, key: &StringName) {
    if WIRE.own(bridge) & 2 != 0 {
        bridge.call("_broadcast_driver", vslice![*key]);
        return;
    }
    let data = body(bridge, key);
    if !data.is_empty() {
        broadcast(bridge, 1, &data);
    }
}
pub(super) fn place(bridge: &mut Obj, key: &StringName) {
    if WIRE.own(bridge) & 4 != 0 {
        bridge.call("_send_place", vslice![*key]);
        return;
    }
    let Some(driver) = driver(bridge, key).filter(|d| d.get("on_foot").booleanize()) else {
        return;
    };
    let peer = peer_of(bridge, key);
    if peer <= 0 || !dict(bridge, "_ready_peers").contains_key(peer) {
        return;
    }
    tell(
        bridge,
        peer,
        11,
        &vdict! {"at"=>&point(driver.get("walk_at").to()),"yaw"=>&driver.get("walk_yaw")}
            .to_variant(),
    );
}
pub(super) fn point(at: Vector3) -> VarArray {
    varray![at.x, at.y, at.z]
}
fn vector(data: &VarDictionary, name: &str, fallback: Vector3) -> Vector3 {
    let Some(row) = data
        .get(name)
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .filter(|v| v.len() == 3)
    else {
        return fallback;
    };
    at(&row, 0)
}
fn at(row: &AnyArray, start: usize) -> Vector3 {
    let get = |i: usize| float(&row.at(start + i)) as f32;
    Vector3::new(get(0), get(1), get(2))
}
pub(super) fn damaged(bridge: &mut Obj, key: &StringName, event: &VarDictionary) {
    if WIRE.own(bridge) & 8 != 0 {
        bridge.call("_on_truck_damaged", vslice![*key, *event]);
        return;
    }
    let Some(driver) = driver(bridge, key) else {
        return;
    };
    let Some(truck) = obj(&driver, "truck").filter(|truck| obj(truck, "damage").is_some()) else {
        return;
    };
    let trailer = event
        .get("body")
        .is_some_and(|v| v.stringify() == "trailer");
    let vehicle = if trailer {
        obj(&driver, "trailer").unwrap_or(truck)
    } else {
        truck
    };
    let Some(mut hurt) = obj(&vehicle, "damage") else {
        return;
    };
    let kind = event
        .get("kind")
        .map_or_else(GString::new, |v| v.stringify());
    let mut data =
        vdict! {"key"=>&GString::from(key),"state"=>&damage(&mut hurt),"event"=>&kind.clone()};
    if trailer {
        data.set("body", "trailer");
    }
    if let Some(velocity) = event
        .get("velocity")
        .and_then(|v| v.try_to::<Vector3>().ok())
    {
        let origin = event.get("at").and_then(|v| v.try_to::<Vector3>().ok());
        if kind == "wrecked"
            && let Some(pos) = origin
        {
            data.set("at", &point(pos));
            data.set("velocity", &point(velocity));
        } else {
            let piece = event.get("id").map_or_else(
                || {
                    GString::from(&format!(
                        "wheel{}",
                        event.get("wheel").map_or(-1, |v| v.to::<i64>())
                    ))
                },
                |v| v.stringify(),
            );
            data.set("velocities", &vdict! {&piece.clone()=>&point(velocity)});
            if let Some(pos) = origin
                && piece.to_string().contains("cargo_")
            {
                data.set(
                    "crates",
                    &varray![&varray![
                        pos.x, pos.y, pos.z, velocity.x, velocity.y, velocity.z
                    ]],
                );
            }
        }
    }
    broadcast(bridge, 14, &data);
}
fn apply_state(breakage: &mut Obj, state: VarDictionary, velocities: VarDictionary) {
    #[cfg(feature = "vehicle")]
    if let Ok(node) = breakage
        .clone()
        .try_cast::<crate::vehicle::breakage::GSSimVehicleBreakageNode>()
    {
        static BREAK: Stock = Stock::new("gs_vehicle_breakage.gd", &["apply_state"]);
        if BREAK.own(breakage) == 0 {
            crate::vehicle::breakage::GSSimVehicleBreakageNode::apply_state(
                node,
                state,
                crate::any_dict::Opt(velocities),
            );
            return;
        }
    }
    breakage.call("apply_state", vslice![state, velocities]);
}
fn trailer_state(bridge: &mut Obj, trailer: &Obj, data: &VarDictionary) {
    if WIRE.own(bridge) & 1024 != 0 {
        bridge.call("_apply_trailer_state", vslice![*trailer, *data]);
        return;
    }
    let Some(mut breakage) = obj(trailer, "breakage") else {
        return;
    };
    let Some(state) = data.get("trailer_damage").and_then(|v| v.try_to().ok()) else {
        return;
    };
    apply_state(&mut breakage, state, VarDictionary::new());
    if data.get("trailer_wrecked").is_some_and(|v| v.booleanize()) {
        breakage.emit_signal("broke",vslice![vdict!{"kind"=>"wrecked","at"=>&trailer.get("global_position"),"velocity"=>Vector3::ZERO}]);
    }
}
fn apply_damage(bridge: &mut Obj, data: &VarDictionary) {
    let key = StringName::from(&data.get("key").unwrap_or_default().stringify());
    let Some(driver) = driver(bridge, &key) else {
        return;
    };
    let Some(truck) = obj(&driver, "truck").filter(|truck| obj(truck, "breakage").is_some()) else {
        return;
    };
    let Some(state) = data
        .get("state")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let trailer = data.get("body").is_some_and(|v| v.stringify() == "trailer");
    let Some(mut vehicle) = (if trailer {
        obj(&driver, "trailer")
    } else {
        Some(truck.clone())
    }) else {
        return;
    };
    let Some(mut breakage) = obj(&vehicle, "breakage") else {
        return;
    };
    let lost = state
        .get("lost")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .is_some_and(|a| !a.is_empty());
    let worn = ["wear", "wheels"].iter().any(|name| {
        state
            .get(*name)
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .is_some_and(|a| a.iter_shared().any(|w| float(&w) != 0.))
    });
    if lost || worn {
        let mut velocities = VarDictionary::new();
        if let Some(rows) = data
            .get("velocities")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        {
            for (piece, v) in rows.iter_shared() {
                if let Ok(row) = v.try_to::<AnyArray>()
                    && row.len() == 3
                {
                    velocities.set(&piece, at(&row, 0));
                }
            }
        }
        apply_state(&mut breakage, state, velocities);
    } else if trailer {
        vehicle.call("repair", &[]);
    } else {
        breakage.call("repair", &[]);
    }
    if data
        .get("event")
        .is_some_and(|v| v.stringify() == "wrecked")
    {
        let at = vector(data, "at", vehicle.get("global_position").to());
        let velocity = vector(data, "velocity", Vector3::ZERO);
        breakage.emit_signal(
            "broke",
            vslice![vdict! {"kind"=>"wrecked","at"=>at,"velocity"=>velocity}],
        );
    }
    if let Some(mut game) = obj(bridge, "game")
        && let Some(crates) = data.get("crates").and_then(|v| v.try_to::<AnyArray>().ok())
    {
        for raw in crates.iter_shared() {
            if let Ok(row) = raw.try_to::<AnyArray>()
                && row.len() == 6
            {
                game.call(
                    "drop_crate",
                    vslice![truck, vdict! {"at"=>at(&row,0),"velocity"=>at(&row,3)}],
                );
            }
        }
    }
}
fn apply_place(bridge: &mut Obj, data: &VarDictionary) {
    let Some(row) = data
        .get("at")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .filter(|a| a.len() == 3)
    else {
        return;
    };
    let pos = at(&row, 0);
    let yaw = data.get("yaw").map_or(0., |v| float(&v));
    let where_ = Transform3D::new(Basis::from_axis_angle(Vector3::UP, yaw as f32), pos);
    if let Some(mut me) = driver(bridge, &bridge.get("local_key").to()) {
        me.set("on_foot", &true.to_variant());
        me.set("walk_at", &pos.to_variant());
        me.set("walk_yaw", &yaw.to_variant());
    }
    bridge.emit_signal("placed", vslice![where_]);
}
fn apply_bridge(bridge: &Obj, data: &VarDictionary) {
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let route = StringName::from(&data.get("route").unwrap_or_default().stringify());
    let Some(mut road) = dict(&game, "routes")
        .get(&route)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let Some(decks) = data.get("decks").and_then(|v| v.try_to::<AnyArray>().ok()) else {
        return;
    };
    let Ok(rows) = road.get("bridges").try_to::<AnyArray>() else {
        return;
    };
    static ROAD: Stock = Stock::new("dd_route.gd", &["apply_bridge"]);
    for raw in decks.iter_shared() {
        let Ok(deck) = raw.try_to::<AnyArray>() else {
            continue;
        };
        if deck.len() != 3 {
            continue;
        }
        let index = float(&deck.at(0)) as i64;
        let down = deck.at(1).booleanize();
        let sag = float(&deck.at(2)) as i64;
        if ROAD.own(&road) != 0 {
            road.call("apply_bridge", vslice![index, down, sag]);
            continue;
        }
        if index < 0 || index as usize >= rows.len() {
            continue;
        }
        if let Ok(row) = rows.at(index as usize).try_to::<VarDictionary>()
            && let Some(mut node) = row.get("node").and_then(|v| v.try_to::<Obj>().ok())
        {
            node.call("apply_remote", vslice![down, sag as f64 * 0.05]);
        }
    }
}
fn remove_peer(bridge: &Obj, key: &StringName) {
    let mut peers = bridge.get("_player_of_peer").to::<VarDictionary>();
    let peer = peers.iter_shared().find_map(|(peer, v)| {
        (v.try_to_relaxed::<StringName>().ok().as_ref() == Some(key)).then_some(peer)
    });
    if let Some(peer) = peer {
        peers.remove(&peer);
    }
}
fn apply_driver(bridge: &mut Obj, data: &VarDictionary) {
    let key = StringName::from(&data.get("key").unwrap_or_default().stringify());
    if key.is_empty() {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let Some(mut driver) = driver(bridge, &key).or_else(|| {
        let mut factory = obj(bridge, "_driver_script")?;
        let mut driver = factory.call("new", &[]).try_to::<Obj>().ok()?;
        driver.set("key", &key.to_variant());
        game.get("drivers").call("set", vslice![key, driver]);
        Some(driver)
    }) else {
        return;
    };
    let number = |name: &str| data.get(name).map_or(0, |v| float(&v) as i64);
    let peer = number("peer");
    if peer != 0 {
        remove_peer(bridge, &key);
        bridge
            .get("_player_of_peer")
            .call("set", vslice![peer, key]);
    }
    let name = data
        .get("name")
        .map_or_else(|| GString::from(&key), |v| v.stringify());
    driver.set("name", &name.to_variant());
    for (field, wire) in [
        ("is_bot", "bot"),
        ("solo", "solo"),
        ("flashlight", "flashlight"),
        ("on_foot", "on_foot"),
    ] {
        driver.set(
            field,
            &data.get(wire).is_some_and(|v| v.booleanize()).to_variant(),
        );
    }
    if let Some(look) = data
        .get("look")
        .filter(|v| v.try_to::<VarDictionary>().is_ok())
    {
        driver.set("site_look", &look);
    }
    let walker = number("walker_net_id");
    if walker != 0 && obj(&driver, "walker").is_none_or(|body| net_id(bridge, &body) != walker) {
        super::bodies::drop_body(bridge, &mut driver, "walker");
        super::bodies::mirror_walker(bridge, &mut driver, walker);
    }
    let truck = number("net_id");
    if truck == 0 || obj(&driver, "truck").is_none_or(|body| net_id(bridge, &body) != truck) {
        super::bodies::drop_body(bridge, &mut driver, "trailer");
        super::bodies::drop_body(bridge, &mut driver, "truck");
        if truck != 0 {
            super::bodies::mirror_truck(bridge, &mut driver, truck, number("trailer_net_id"), data);
            if let Some(mut breakage) =
                obj(&driver, "truck").and_then(|body| obj(&body, "breakage"))
                && let Some(state) = data.get("damage").and_then(|v| v.try_to().ok())
            {
                apply_state(&mut breakage, state, VarDictionary::new());
            }
            if let Some(trailer) = obj(&driver, "trailer") {
                trailer_state(bridge, &trailer, data);
            }
        }
    }
    bridge.emit_signal("driver_changed", vslice![key]);
}
fn gone(bridge: &mut Obj, data: &VarDictionary) {
    let key = StringName::from(&data.get("key").unwrap_or_default().stringify());
    if let Some(mut driver) = driver(bridge, &key) {
        for field in ["trailer", "truck", "walker"] {
            super::bodies::drop_body(bridge, &mut driver, field);
        }
    }
    if let Some(game) = obj(bridge, "game") {
        game.get("drivers").call("erase", vslice![key]);
    }
    remove_peer(bridge, &key);
    bridge.emit_signal("driver_changed", vslice![key]);
}
pub(super) fn apply(bridge: &mut Obj, kind: i64, data: &VarDictionary) {
    let (mask, name) = match kind {
        1 => (128, "_apply_driver"),
        2 => (256, "_apply_gone"),
        11 => (32, "_apply_place"),
        14 => (16, "_apply_damage"),
        _ => (64, "_apply_bridge"),
    };
    if WIRE.own(bridge) & mask != 0 {
        bridge.call(name, vslice![*data]);
        return;
    }
    match kind {
        1 => apply_driver(bridge, data),
        2 => gone(bridge, data),
        11 => apply_place(bridge, data),
        14 => apply_damage(bridge, data),
        _ => apply_bridge(bridge, data),
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryTick {
    /// A DRIVER body taken in by the client's [param bridge].
    #[func]
    fn take_driver(mut bridge: Obj, data: VarDictionary) {
        apply_driver(&mut bridge, &data);
    }
    #[func]
    fn driver_body(mut bridge: Obj, key: StringName) -> VarDictionary {
        let _entered = crate::stock::entered(&bridge, "_driver_body");
        body(&mut bridge, &key)
    }
    #[func]
    fn broadcast_driver(mut bridge: Obj, key: StringName) {
        let _entered = crate::stock::entered(&bridge, "_broadcast_driver");
        publish(&mut bridge, &key);
    }
    #[func]
    fn send_place(mut bridge: Obj, key: StringName) {
        let _entered = crate::stock::entered(&bridge, "_send_place");
        place(&mut bridge, &key);
    }
    #[func]
    fn driver_damage(mut bridge: Obj, key: StringName, event: VarDictionary) {
        damaged(&mut bridge, &key, &event);
    }
    #[func]
    fn driver_event(mut bridge: Obj, kind: i64, data: VarDictionary) {
        apply(&mut bridge, kind, &data);
    }
}
