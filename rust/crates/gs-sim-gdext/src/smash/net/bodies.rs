//! Thrown props and choppers: made an entity on the server, mirrored on a client.
use super::outgoing;
use crate::smash::game::{Obj, flag};
use crate::{copter::GSSimCopter, game_frame::obj, net_bits::stream::write_text, stock::Stock};
use godot::classes::{Node, Node3D, PackedScene, RigidBody3D};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

const PROP: i64 = 6;
const PROP_GONE: i64 = 7;

fn log(bridge: &Obj, level: &str, text: &str, data: VarDictionary) {
    if let Some(mut script) = obj(bridge, "_log_script") {
        script.call(level, vslice!["sc.net", text, data]);
    }
}

fn warn(bridge: &Obj, text: &str, data: VarDictionary) {
    log(bridge, "warn", text, data);
}

fn factory(bridge: &Obj, field: &str) -> Option<Obj> {
    obj(bridge, field)?.call("new", &[]).try_to().ok()
}

fn table(bridge: &Obj, field: &str) -> VarDictionary {
    bridge.get(field).try_to().unwrap_or_default()
}

fn unregister(bridge: &Obj, id: i64) {
    static REGISTRY: Stock = Stock::new("gs_net_registry.gd", &["unregister"]);
    let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) else {
        return;
    };
    if REGISTRY.own(&registry) != 0 {
        registry.call("unregister", vslice![id]);
    } else {
        crate::gs_net::registry::unregister(&mut registry, id);
    }
}

/// The behaviour goes in before the identity, which collects behaviours in its `_ready`.
/// `net_id` 0 allocates one (the server). Returns the id and the behaviour, or nothing when refused.
fn replicate(
    bridge: &Obj,
    body: &Gd<Node3D>,
    vehicle: Option<&Obj>,
    copter: bool,
    net_id: i64,
) -> Option<(i64, Obj)> {
    let net = obj(bridge, "net")?;
    let mut registry = obj(&net, "registry")?;
    let mut behaviour = factory(bridge, if copter { "ScCopterNet" } else { "ScPropNet" })?;
    let mut parent = body.clone().upcast::<Node>();
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("prop", &body.to_variant());
    if let Some(vehicle) = vehicle {
        behaviour.set("vehicle", &vehicle.to_variant());
    }
    parent.add_child(&behaviour.clone().cast::<Node>());
    let mut identity = factory(bridge, "_identity_script")?;
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &0i64.to_variant());
    // Authority.SERVER: nothing about a rigid body is predicted here.
    identity.set("authority", &0i64.to_variant());
    identity.set("always_relevant", &true.to_variant());
    parent.add_child(&identity.clone().cast::<Node>());
    let tick = obj(&net, "clock").map_or(0, |clock| clock.get("tick").to::<i64>());
    let result = crate::gs_net::registry::register(
        &mut registry,
        Some(identity.clone()),
        net_id,
        tick,
        &net.get("config"),
    );
    let answer = result.try_to::<Obj>().ok();
    if !answer.as_ref().is_some_and(|r| flag(r, "ok")) {
        let error = answer.map_or_else(GString::new, |r| r.get("error").stringify());
        warn(
            bridge,
            "could not replicate a body",
            vdict! {"error" => &error},
        );
        return None;
    }
    let id = identity.get("net_id").to::<i64>();
    table(bridge, "_bodies").set(id, &behaviour);
    Some((id, behaviour))
}

fn is_server(bridge: &Obj) -> bool {
    obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"))
}

fn announce(bridge: &mut Obj, thing: &Obj, body: Option<Gd<Node3D>>, copter: bool) {
    let Some(body) = body.filter(|_| is_server(bridge)) else {
        return;
    };
    let Some((id, mut behaviour)) = replicate(bridge, &body, copter.then_some(thing), copter, 0)
    else {
        return;
    };
    table(bridge, "_net_of").set(&key(thing, copter), id);
    crate::body_mirror::pull_one(&mut behaviour);
    let kind = obj(thing, "def").map_or_else(GString::new, |def| def.get("id").stringify());
    let at = body.get_global_position();
    let mut w = Writer::new();
    w.write_varint(id);
    write_text(&mut w, &kind.to_string(), 64);
    w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
    w.write_bits(i64::from(copter), 1);
    outgoing::send(bridge, PROP, PackedByteArray::from(w.bytes));
}

fn key(thing: &Obj, copter: bool) -> GString {
    let id = thing.get("instance_id").to::<i64>();
    GString::from(&format!("{}{id}", if copter { 'v' } else { 'p' }))
}

fn forget(bridge: &mut Obj, key: &GString, reason: &StringName) {
    if !is_server(bridge) {
        return;
    }
    let Some(id) = table(bridge, "_net_of").remove(&key.clone()) else {
        return;
    };
    let id = id.to::<i64>();
    table(bridge, "_bodies").remove(id);
    unregister(bridge, id);
    // The tick in progress also has lag compensation forget it.
    if flag(bridge, "_in_server_tick") {
        bridge
            .get("_unregistered_in_tick")
            .call("append", vslice![id]);
    }
    let mut w = Writer::new();
    w.write_varint(id);
    write_text(&mut w, &reason.to_string(), 64);
    outgoing::send(bridge, PROP_GONE, PackedByteArray::from(w.bytes));
}

/// Where this build keeps the scene for a catalogue id the server named; empty when it has none.
fn scene_path(game: &Obj, kind: &StringName, copter: bool) -> GString {
    let (owner, find) = if copter {
        ("vehicles", "get_vehicle")
    } else {
        ("props", "get_prop")
    };
    obj(game, owner)
        .and_then(|spawner| obj(&spawner, "catalogue"))
        .and_then(|mut catalogue| catalogue.call(find, vslice![*kind]).try_to::<Obj>().ok())
        .map_or_else(GString::new, |def| def.get("scene_path").stringify())
}

/// Client: something the server has put out.
pub(super) fn arrived(bridge: &mut Obj, game: &Obj, r: &mut Reader) {
    let id = r.read_varint();
    let kind = StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
    let [x, y, z] = r.read_vec3_range(-256., 256., 24);
    let copter = r.read_bits(1) != 0;
    if r.exhausted || table(bridge, "_bodies").contains_key(id) {
        return;
    }
    let path = scene_path(game, &kind, copter);
    if path.is_empty() {
        // Not an error: a server may run a catalogue this build does not have.
        log(
            bridge,
            "debug",
            "something this build does not have",
            vdict! {"id" => &kind},
        );
        return;
    }
    let Ok(scene) = godot::tools::try_load::<PackedScene>(&path) else {
        warn(bridge, "a scene would not load", vdict! {"path" => &path});
        return;
    };
    let Some(node) = scene.instantiate() else {
        return;
    };
    let mut body = match node.try_cast::<Node3D>() {
        Ok(body) => body,
        Err(node) => {
            node.free();
            return;
        }
    };
    game.clone().cast::<Node>().add_child(&body);
    body.set_global_position(Vector3::new(x, y, z));
    // Frozen first: an unfrozen body fights every position the snapshot writes into it.
    if let Ok(mut rigid) = body.clone().try_cast::<RigidBody3D>() {
        rigid.set_freeze_enabled(true);
        if copter {
            // What a player standing on it is carried by.
            rigid.set_meta("sc_carrier", &true.to_variant());
            if let Some(mut physics) = obj(game, "physics") {
                let put = physics.call("apply_to", vslice![rigid, StringName::from("vehicle")]);
                if let Some(put) = put.try_to::<Obj>().ok().filter(|put| !flag(put, "ok")) {
                    let why = obj(&put, "error")
                        .map_or_else(GString::new, |error| error.get("message").stringify());
                    warn(
                        bridge,
                        "a mirrored chopper could not be put on its layer",
                        vdict! {"why" => &why},
                    );
                }
            }
        }
    }
    if replicate(bridge, &body, None, copter, id).is_none() {
        body.queue_free();
        return;
    }
    let at = body.get_global_position();
    bridge.emit_signal("prop_arrived", vslice![at, copter]);
}

/// Client: something the server took away. A disconnect frees the scene with entries still in
/// `_bodies`, so an entry is checked for life before it is used.
pub(super) fn gone(bridge: &mut Obj, r: &mut Reader) {
    static BODY: Stock = Stock::new("sc_prop_net.gd", &[]);
    let id = r.read_varint();
    r.read_bytes(64);
    if r.exhausted {
        return;
    }
    let Some(behaviour) = table(bridge, "_bodies")
        .remove(id)
        .and_then(|entry| entry.try_to::<Obj>().ok())
        .filter(|entry| entry.is_instance_valid() && BODY.extends(entry))
    else {
        return;
    };
    unregister(bridge, id);
    if let Some(prop) = obj(&behaviour, "prop").filter(Gd::is_instance_valid) {
        prop.cast::<Node>().queue_free();
    }
}

pub(super) fn connect(this: &Gd<GSSimCopter>, bridge: &Obj, game: &Obj) {
    let bound = varray![bridge];
    for (owner, spawned, removed) in [
        ("props", "prop_spawned", "prop_removed"),
        ("vehicles", "vehicle_spawned", "vehicle_removed"),
    ] {
        if let Some(mut spawner) = obj(game, owner) {
            spawner.connect("spawned", &this.callable(spawned).bindv(&bound));
            spawner.connect("removed", &this.callable(removed).bindv(&bound));
        }
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn prop_spawned(&self, prop: Obj, mut bridge: Obj) {
        let body = obj(&prop, "node").and_then(|node| node.try_cast::<Node3D>().ok());
        announce(&mut bridge, &prop, body, false);
    }
    #[func]
    fn prop_removed(&self, prop: Obj, reason: StringName, mut bridge: Obj) {
        forget(&mut bridge, &key(&prop, false), &reason);
    }
    #[func]
    fn vehicle_spawned(&self, mut vehicle: Obj, mut bridge: Obj) {
        let body = vehicle.call("body", &[]).try_to::<Gd<Node3D>>().ok();
        announce(&mut bridge, &vehicle, body, true);
    }
    #[func]
    fn vehicle_removed(&self, vehicle: Obj, reason: StringName, mut bridge: Obj) {
        forget(&mut bridge, &key(&vehicle, true), &reason);
    }
    /// A round's old field: every platform entity let go of before its body is freed.
    #[func]
    fn forget_platforms(&self, mut bridge: Obj, reason: StringName) {
        for key in table(&bridge, "_net_of").keys_array().iter_shared() {
            let key = key.stringify();
            if key.to_string().starts_with('d') {
                forget(&mut bridge, &key, &reason);
            }
        }
    }
}
