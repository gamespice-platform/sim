//! Attach the same behaviour before the identity on both ends of a delivery.
use super::{
    GSSimDeliveryTick, Obj, Stock, broadcast, dict, drivers, float, num, obj, peer_of, send_trip,
};
use godot::classes::{
    MeshInstance3D, Node, Node3D, RigidBody3D, SphereMesh, StandardMaterial3D, Time,
};
use godot::prelude::*;
static WIRE: Stock = Stock::new(
    "dd_net_bridge.gd",
    &[
        "_replicate",
        "_forget",
        "_mirror_truck",
        "_mirror_trailer",
        "_make_mirror_trailer",
        "_mirror_walker",
        "_drop_mirror_walker",
        "_drop_mirror_truck",
        "_on_truck_gone",
        "_on_truck_made",
        "_on_boulder_made",
        "_on_boulder_gone",
        "_apply_body",
        "_apply_body_gone",
        "_replicate_walker",
    ],
);
pub(super) fn factory(bridge: &Obj, field: &str) -> Option<Obj> {
    let mut script = obj(bridge, field)?;
    script.call("new", &[]).try_to().ok()
}
fn node(object: &Obj) -> Gd<Node> {
    object.clone().cast::<Node>()
}
fn spawn(bridge: &mut Obj, parent: &Obj, script: &str, peer: i64, net_id: i64) -> i64 {
    let Some(mut behaviour) = factory(bridge, script) else {
        return 0;
    };
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("body", &parent.to_variant());
    replicate(bridge, behaviour, parent, peer, net_id)
}
fn replicate(bridge: &mut Obj, mut behaviour: Obj, body: &Obj, peer: i64, net_id: i64) -> i64 {
    if WIRE.own(bridge) & 1 != 0 {
        return bridge
            .call("_replicate", vslice![behaviour, *body, peer, net_id])
            .to();
    }
    let Some(net) = obj(bridge, "net") else {
        return 0;
    };
    let Some(mut registry) = obj(&net, "registry") else {
        return 0;
    };
    let Some(mut identity) = factory(bridge, "_identity_script") else {
        return 0;
    };
    let mut parent = node(body);
    parent.add_child(&node(&behaviour));
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &peer.to_variant());
    identity.set("authority", &0_i64.to_variant());
    identity.set("always_relevant", &true.to_variant());
    parent.add_child(&node(&identity));
    let tick = obj(&net, "clock").map_or(0, |c| c.get("tick").to::<i64>());
    let result = crate::gs_net::registry::register(
        &mut registry,
        Some(identity.clone()),
        net_id,
        tick,
        &net.get("config"),
    );
    if !result
        .try_to::<Obj>()
        .is_ok_and(|r| r.get("ok").booleanize())
    {
        return 0;
    }
    let id = identity.get("net_id").to::<i64>();
    bridge.get("_entities").call("set", vslice![id, behaviour]);
    bridge.get("_net_of").call("set", vslice![*body, id]);
    if !crate::body_mirror::pull_one(&mut behaviour) && behaviour.has_method("pull") {
        behaviour.call("pull", &[]);
    }
    id
}
pub(super) fn unregister(bridge: &Obj, id: i64) {
    let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) else {
        return;
    };
    if !dict(&registry, "_by_id").contains_key(id) {
        return;
    }
    static REGISTRY: Stock = Stock::new("gs_net_registry.gd", &["unregister"]);
    if REGISTRY.own(&registry) != 0 {
        registry.call("unregister", vslice![id]);
    } else {
        crate::gs_net::registry::unregister(&mut registry, id);
    }
}
pub(super) fn forget(bridge: &mut Obj, body: &Obj) {
    if WIRE.own(bridge) & 2 != 0 {
        bridge.call("_forget", vslice![*body]);
        return;
    }
    let id = drivers::net_id(bridge, body);
    bridge.get("_net_of").call("erase", vslice![*body]);
    bridge.get("_entities").call("erase", vslice![id]);
    if id != 0 {
        unregister(bridge, id);
    }
}
fn walker(bridge: &mut Obj, driver: &Obj) {
    if WIRE.own(bridge) & 16384 != 0 {
        bridge.call("_replicate_walker", vslice![*driver]);
        return;
    }
    let Some(walker) = obj(driver, "walker") else {
        return;
    };
    if dict(bridge, "_net_of").contains_key(&walker) {
        return;
    }
    let key = driver.get("key").to::<StringName>();
    let peer = peer_of(bridge, &key);
    spawn(bridge, &walker, "DdWalkerNet", peer, 0);
    bridge
        .get("_walker_of_key")
        .call("set", vslice![key, walker]);
}
pub(super) fn mirror_walker(bridge: &mut Obj, driver: &mut Obj, id: i64) {
    if WIRE.own(bridge) & 32 != 0 {
        bridge.call("_mirror_walker", vslice![*driver, id]);
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let mut walker = Node3D::new_alloc();
    let name = GString::from(&format!("Walker_{}", driver.get("key").stringify()));
    walker.set_name(
        &name
            .to_variant()
            .call("validate_node_name", &[])
            .stringify()
            .to_string(),
    );
    node(&game).add_child(&walker);
    let walker = walker.upcast::<Object>();
    driver.set("walker", &walker.to_variant());
    spawn(bridge, &walker, "DdWalkerNet", 0, id);
}
pub(super) fn drop_body(bridge: &mut Obj, driver: &mut Obj, field: &str) {
    let key = driver.get("key");
    if field == "walker" && WIRE.own(bridge) & 64 != 0 {
        bridge.call("_drop_mirror_walker", vslice![key]);
        return;
    }
    if field == "truck" && WIRE.own(bridge) & 128 != 0 {
        bridge.call("_drop_mirror_truck", vslice![key]);
        return;
    }
    let Some(body) = obj(driver, field) else {
        return;
    };
    driver.set(field, &Variant::nil());
    forget(bridge, &body);
    if body.is_instance_valid() {
        node(&body).queue_free();
    }
}
fn connect(_bridge: &Obj, game: &mut Obj, body: &mut Obj, key: &StringName, trailer: bool) {
    let Some(mut breakage) = obj(body, "breakage") else {
        return;
    };
    breakage.set("simulate", &false.to_variant());
    breakage.set("debris", &game.call("debris", &[]));
    scraping(&mut breakage, game, key);
    let Some(native) = obj(game, "_native_tick") else {
        return;
    };
    let damaged =
        Callable::from_object_method(&native, "mirror_damage").bind(vslice![*key, trailer, *game]);
    body.connect("damaged", &damaged);
}

/// Least time between two sparks of one truck or trailer: a dragging hub reports every physics step.
const SPARK_EVERY_MS: u64 = 90;

/// Tells the world a hub drags, a few times a second per body. The closure holds no borrow of the native
/// tick, so it may run inside a step.
fn scraping(breakage: &mut Obj, game: &Obj, key: &StringName) {
    let (world, key) = (game.instance_id(), key.clone());
    let mut last: Option<u64> = None;
    let told = Callable::from_fn("delivery_scraping", move |args: &[&Variant]| {
        let now = Time::singleton().get_ticks_msec();
        if last.is_some_and(|last| now - last < SPARK_EVERY_MS) || args.len() < 3 {
            return;
        }
        let Ok(mut game) = Gd::<Object>::try_from_instance_id(world) else {
            return;
        };
        last = Some(now);
        game.emit_signal(
            "truck_scraping",
            &[key.to_variant(), args[1].clone(), args[2].clone()],
        );
    });
    breakage.connect("scraping", &told);
}
fn mirror_trailer(
    bridge: &mut Obj,
    driver: &mut Obj,
    truck: &mut Obj,
    id: i64,
    data: &VarDictionary,
) {
    if id == 0 {
        return;
    }
    let definition = data.get("def").unwrap_or_default();
    let load = data.get("trailer_load").unwrap_or_default();
    if WIRE.own(bridge) & 8 != 0 {
        bridge.call("_mirror_trailer", vslice![*driver, id, definition, load]);
        return;
    }
    if WIRE.own(bridge) & 16 != 0 {
        if let Ok(body) = bridge
            .call("_make_mirror_trailer", vslice![*driver, definition, load])
            .try_to::<Obj>()
        {
            spawn(bridge, &body, "DdBodyNet", 0, id);
        }
        return;
    }
    let Some(mut spec) = definition
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|d| d.get("trailer"))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .map(|d| d.duplicate_shallow())
    else {
        return;
    };
    spec.set("load", &load.try_to::<VarDictionary>().unwrap_or_default());
    let (Some(mut game), Some(mut trailer)) = (obj(bridge, "game"), factory(bridge, "DdTrailer"))
    else {
        return;
    };
    let axle = truck.call("rear_axle_z", &[]);
    trailer.call(
        "configure",
        vslice![
            spec,
            num(truck, "half_length"),
            2.5,
            game.get("draws"),
            axle
        ],
    );
    trailer.set("freeze", &true.to_variant());
    let key = driver.get("key").to::<StringName>();
    trailer.set("name", &format!("Trailer_{key}").to_variant());
    node(&game).add_child(&node(&trailer));
    driver.set("trailer", &trailer.to_variant());
    connect(bridge, &mut game, &mut trailer, &key, true);
    spawn(bridge, &trailer, "DdBodyNet", 0, id);
}
pub(super) fn mirror_truck(
    bridge: &mut Obj,
    driver: &mut Obj,
    id: i64,
    trailer_id: i64,
    data: &VarDictionary,
) {
    let truck_id = StringName::from(&data.get("truck_id").unwrap_or_default().stringify());
    let definition = data.get("def").unwrap_or_default();
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    if WIRE.own(bridge) & 4 != 0 {
        bridge.call("_mirror_truck", vslice![*driver, id, truck_id, definition]);
    } else {
        let (Some(mut trucks), Some(mut truck)) =
            (obj(&game, "trucks"), factory(bridge, "DdTruck"))
        else {
            return;
        };
        let key = driver.get("key").to::<StringName>();
        truck.set("owner_key", &key.to_variant());
        let def = definition
            .try_to::<VarDictionary>()
            .unwrap_or_else(|_| trucks.call("get_truck", vslice![truck_id]).to());
        let tunables = trucks.call("tunables_for", vslice![truck_id]);
        let made = truck.call(
            "configure",
            vslice![truck_id, def, tunables, game.get("draws")],
        );
        if !made.try_to::<Obj>().is_ok_and(|r| r.get("ok").booleanize()) {
            node(&truck).free();
            return;
        }
        truck.set("freeze", &true.to_variant());
        node(&game).add_child(&node(&truck));
        driver.set("truck", &truck.to_variant());
        connect(bridge, &mut game, &mut truck, &key, false);
        spawn(bridge, &truck, "DdTruckNet", 0, id);
    }
    if let Some(mut truck) = obj(driver, "truck") {
        mirror_trailer(bridge, driver, &mut truck, trailer_id, data);
    }
}
fn driver(bridge: &Obj, key: &StringName) -> Option<Obj> {
    super::super::game::driver(&obj(bridge, "game")?, &key.to_variant())
}
pub(super) fn remove(bridge: &mut Obj, key: &StringName, announce: bool) {
    if WIRE.own(bridge) & 256 != 0 {
        bridge.call("_on_truck_gone", vslice![*key, announce]);
        return;
    }
    let driver = driver(bridge, key);
    let keep = |body: &Obj| {
        driver.as_ref().is_some_and(|d| {
            ["truck", "trailer"]
                .iter()
                .any(|field| obj(d, field).as_ref() == Some(body))
        })
    };
    static TRUCK: Stock = Stock::new("dd_truck.gd", &[]);
    static TRAILER: Stock = Stock::new("dd_trailer.gd", &[]);
    for item in dict(bridge, "_net_of").keys_array().iter_shared() {
        let Ok(body) = item.try_to::<Obj>() else {
            bridge.get("_net_of").call("erase", vslice![item]);
            continue;
        };
        if !body.is_instance_valid() {
            bridge.get("_net_of").call("erase", vslice![item]);
            continue;
        }
        if keep(&body) && !body.is_queued_for_deletion() {
            continue;
        }
        if (TRUCK.extends(&body)
            && body
                .get("owner_key")
                .try_to_relaxed::<StringName>()
                .ok()
                .as_ref()
                == Some(key))
            || (TRAILER.extends(&body)
                && body.get("name").stringify() == GString::from(&format!("Trailer_{key}")))
        {
            forget(bridge, &body);
        }
    }
    if announce && driver.is_some() {
        drivers::publish(bridge, key);
        send_trip(bridge, &key.to_variant());
    }
}
pub(super) fn made(bridge: &mut Obj, key: &StringName) {
    if WIRE.own(bridge) & 512 != 0 {
        bridge.call("_on_truck_made", vslice![*key]);
        return;
    }
    let Some(driver) = driver(bridge, key) else {
        return;
    };
    let Some(truck) = obj(&driver, "truck") else {
        return;
    };
    remove(bridge, key, false);
    let peer = peer_of(bridge, key);
    spawn(bridge, &truck, "DdTruckNet", peer, 0);
    if let Some(trailer) = obj(&driver, "trailer") {
        spawn(bridge, &trailer, "DdBodyNet", 0, 0);
    }
    drivers::publish(bridge, key);
}
pub(super) fn boulder(bridge: &mut Obj, body: &Obj, added: bool) {
    if WIRE.own(bridge) & if added { 1024 } else { 2048 } != 0 {
        bridge.call(
            if added {
                "_on_boulder_made"
            } else {
                "_on_boulder_gone"
            },
            vslice![*body],
        );
        return;
    }
    if added {
        let id = spawn(bridge, body, "DdBodyNet", 0, 0);
        let Some(config) = obj(bridge, "game").and_then(|g| obj(&g, "config")) else {
            return;
        };
        if id != 0 {
            broadcast(
                bridge,
                7,
                &vdict! {"net_id"=>id,"kind"=>"boulder","radius"=>&config.get("boulder_radius")},
            );
        }
    } else {
        let id = drivers::net_id(bridge, body);
        if id != 0 {
            forget(bridge, body);
            broadcast(bridge, 8, &vdict! {"net_id"=>id});
        }
    }
}
pub(super) fn apply(bridge: &mut Obj, kind: i64, data: &VarDictionary) {
    let added = kind == 7;
    if WIRE.own(bridge) & if added { 4096 } else { 8192 } != 0 {
        bridge.call(
            if added {
                "_apply_body"
            } else {
                "_apply_body_gone"
            },
            vslice![*data],
        );
        return;
    }
    let id = data.get("net_id").map_or(0, |v| float(&v) as i64);
    if !added {
        let behaviour = dict(bridge, "_entities")
            .get(id)
            .and_then(|v| v.try_to::<Obj>().ok());
        bridge.get("_entities").call("erase", vslice![id]);
        unregister(bridge, id);
        if let Some(body) = behaviour
            .and_then(|b| obj(&b, "body"))
            .filter(Gd::is_instance_valid)
        {
            bridge.get("_net_of").call("erase", vslice![body]);
            node(&body).queue_free();
        }
        return;
    }
    if id == 0 || dict(bridge, "_entities").contains_key(id) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let mut body = RigidBody3D::new_alloc();
    body.set_name("Boulder");
    body.set("freeze", &true.to_variant());
    if game.get("draws").booleanize() {
        let radius = data.get("radius").map_or(1.4, |v| float(&v) as f32);
        let mut mesh = MeshInstance3D::new_alloc();
        let mut sphere = SphereMesh::new_gd();
        sphere.set_radius(radius);
        sphere.set_height(radius * 2.);
        mesh.set_mesh(&sphere);
        let mut material = StandardMaterial3D::new_gd();
        material.set_albedo(Color::from_rgb(0.45, 0.4, 0.36));
        mesh.set_material_override(&material);
        body.add_child(&mesh);
    }
    node(&game).add_child(&body);
    spawn(bridge, &body.upcast(), "DdBodyNet", 0, id);
}
#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn mirror_damage(
        &self,
        mut event: VarDictionary,
        key: StringName,
        trailer: bool,
        mut game: Obj,
    ) {
        if trailer {
            event = event.duplicate_shallow();
            event.set("body", "trailer");
        }
        game.emit_signal("truck_damaged", vslice![key, event]);
    }
    /// Wires one body's `scraping` to the world's `truck_scraping`.
    #[func]
    fn wire_scraping(mut breakage: Obj, game: Obj, key: StringName) {
        scraping(&mut breakage, &game, &key);
    }
    #[func]
    fn replicate(mut bridge: Obj, behaviour: Obj, body: Obj, peer: i64, id: i64) -> i64 {
        let _entered = crate::stock::entered(&bridge, "_replicate");
        replicate(&mut bridge, behaviour, &body, peer, id)
    }
    #[func]
    fn replicate_walker(mut bridge: Obj, driver: Obj) {
        let _entered = crate::stock::entered(&bridge, "_replicate_walker");
        walker(&mut bridge, &driver);
    }
    #[func]
    fn drop_mirror(mut bridge: Obj, key: StringName, walker: bool) {
        let hook = if walker {
            "_drop_mirror_walker"
        } else {
            "_drop_mirror_truck"
        };
        let _entered = crate::stock::entered(&bridge, hook);
        if let Some(mut driver) = driver(&bridge, &key) {
            if walker {
                drop_body(&mut bridge, &mut driver, "walker");
            } else {
                drop_body(&mut bridge, &mut driver, "trailer");
                drop_body(&mut bridge, &mut driver, "truck");
            }
        }
    }
    #[func]
    fn forget(mut bridge: Obj, body: Obj) {
        let _entered = crate::stock::entered(&bridge, "_forget");
        forget(&mut bridge, &body);
    }
    #[func]
    fn truck_gone(mut bridge: Obj, key: StringName, announce: bool) {
        remove(&mut bridge, &key, announce);
    }
    #[func]
    fn truck_made(mut bridge: Obj, key: StringName) {
        made(&mut bridge, &key);
    }
    #[func]
    fn boulder(mut bridge: Obj, body: Obj, added: bool) {
        boulder(&mut bridge, &body, added);
    }
    #[func]
    fn body_event(mut bridge: Obj, kind: i64, data: VarDictionary) {
        apply(&mut bridge, kind, &data);
    }
}
