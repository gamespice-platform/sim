//! The body and identity are registered together, before the new id can appear
//! in a snapshot. The client's scene factory receives the decoded announcement.
use super::events::{net_id, obj_from, pos, put, session, text};
use super::{GSSimPlaylotNet, Obj, broadcast, flag, obj, tell, whole};
use crate::gs_net::death::{read_death, write_death};
use crate::net_bits::stream::write_text;
use crate::stock::Stock;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

fn create(bridge: &Obj, name: &str) -> Option<Obj> {
    obj(bridge, name)?.call("new", &[]).try_to().ok()
}

fn unregister(bridge: &Obj, id: i64) {
    let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) else {
        return;
    };
    static REGISTRY: Stock = Stock::new("gs_net_registry.gd", &["unregister"]);
    if REGISTRY.extends(&registry) && REGISTRY.own(&registry) == 0 {
        crate::gs_net::registry::unregister(&mut registry, id);
    } else {
        registry.call("unregister", &[id.to_variant()]);
    }
}

fn spawn(bridge: Obj, prop: Obj, npc: bool) {
    let (Some(net), Some(def), Some(mut body)) = (
        obj(&bridge, "net").filter(|net| flag(net, "is_server")),
        obj(&prop, "def"),
        obj(&prop, "node").and_then(|node| node.try_cast::<Node3D>().ok()),
    ) else {
        return;
    };
    let meta = def.get("meta");
    let kind = meta
        .call("get", &["kind".to_variant()])
        .stringify()
        .to_string()
        .to_lowercase();
    let vehicle = !npc && kind == "vehicle";
    let entity = npc || kind == "npc" || kind == "entity";
    let armed = !npc && meta.call("get", &["armed".to_variant()]).booleanize();
    let name = if vehicle {
        "PlaylotVehicleNet"
    } else if armed {
        "PlaylotNpcNet"
    } else {
        "PlaylotPropNet"
    };
    let (Some(mut behaviour), Some(mut identity)) =
        (create(&bridge, name), create(&bridge, "Identity"))
    else {
        return;
    };
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("prop", &body.to_variant());
    let Ok(child) = behaviour.clone().try_cast::<Node>() else {
        return;
    };
    body.add_child(&child);
    if vehicle
        && let Some(mut vehicles) = obj(&bridge, "game").and_then(|game| obj(&game, "vehicles"))
    {
        let tied = vehicles.call("vehicle_for_node", &[body.to_variant()]);
        behaviour.set("vehicle", &tied);
    }
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &0i64.to_variant());
    identity.set("authority", &0i64.to_variant());
    let Ok(child) = identity.clone().try_cast::<Node>() else {
        return;
    };
    body.add_child(&child);
    let (Some(mut registry), Some(clock)) = (obj(&net, "registry"), obj(&net, "clock")) else {
        return;
    };
    let result = registry.call(
        "register",
        &[
            identity.to_variant(),
            0i64.to_variant(),
            clock.get("tick"),
            net.get("config"),
        ],
    );
    if !crate::net_glue::prop(&result, "ok").booleanize() {
        godot_warn!(
            "Could not replicate a body: {}",
            crate::net_glue::prop(&result, "error")
        );
        return;
    }
    let instance = prop.get("instance_id");
    bridge
        .get("_prop_nets")
        .call("set", &[instance.clone(), behaviour.to_variant()]);
    if npc {
        bridge
            .get("_npc_kinds")
            .call("set", &[instance, def.get("id")]);
    }
    behaviour.set(
        "net_id_of",
        &Callable::from_object_method(&bridge, "net_id_of_node").to_variant(),
    );
    crate::body_mirror::pull_one(&mut behaviour);
    let mut w = Writer::new();
    w.write_varint(whole(&identity, "net_id"));
    write_text(&mut w, &def.get("id").stringify().to_string(), 64);
    let owner = if npc {
        0
    } else {
        session(&StringName::from(&prop.get("owner_id").stringify()))
    };
    w.write_varint(owner);
    w.write_bits(i64::from(entity), 1);
    put(&mut w, body.get_global_position());
    broadcast(&bridge, 4, &PackedByteArray::from(w.bytes));
}

fn removed(bridge: Obj, prop: Obj, reason: StringName, npc: bool) {
    let instance = prop.get("instance_id");
    let nets = bridge.get("_prop_nets");
    let behaviour = nets.call("get", std::slice::from_ref(&instance));
    nets.call("erase", std::slice::from_ref(&instance));
    if npc {
        bridge.get("_npc_kinds").call("erase", &[instance]);
    }
    let Some(identity) = behaviour
        .try_to::<Obj>()
        .ok()
        .and_then(|behaviour| obj(&behaviour, "identity"))
    else {
        return;
    };
    let id = whole(&identity, "net_id");
    unregister(&bridge, id);
    let mut w = Writer::new();
    w.write_varint(id);
    write_text(&mut w, &reason.to_string(), 64);
    if reason == "killed"
        && let Some(node) = obj(&prop, "node")
        && node.has_meta("pg_death")
        && let Ok(death) = node.get_meta("pg_death").try_to::<Obj>()
    {
        write_death(&mut w, &death);
    }
    broadcast(&bridge, 5, &PackedByteArray::from(w.bytes));
}

pub(super) fn receive(bridge: &mut Obj, kind: i64, r: &mut Reader) {
    let id = r.read_varint();
    if kind == 4 {
        let mut info = VarDictionary::new();
        info.set("net_id", id);
        info.set("kind_id", StringName::from(&text(r, 64)));
        info.set("owner_id", r.read_varint());
        info.set("is_entity", r.read_bits(1) != 0);
        info.set("position", pos(r));
        info.set("ok", !r.exhausted);
        if !r.exhausted {
            bridge.call("_apply_prop", &[info.to_variant()]);
        }
        return;
    }
    text(r, 64);
    let death = (r.end - r.bit_pos >= 8).then(|| read_death(bridge, r));
    if r.exhausted {
        return;
    }
    let behaviour = obj_from(bridge, "_prop_nets", id);
    bridge.get("_prop_nets").call("erase", &[id.to_variant()]);
    let Some(behaviour) = behaviour else { return };
    unregister(bridge, id);
    if let Some(mut body) = obj(&behaviour, "prop") {
        if let Some(death) = death {
            let figure = body.call("get_node_or_null", &[NodePath::from("Figure").to_variant()]);
            if !figure.is_nil() {
                bridge.emit_signal("body_fell", &[figure, death]);
            }
        }
        body.call("queue_free", &[]);
    }
    bridge.emit_signal("props_changed", &[]);
}

#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn net_id_of_node(this: Gd<Self>, node: Option<Obj>) -> i64 {
        node.map_or(0, |node| net_id(&this.upcast(), &node.to_variant()))
    }
    #[func(gd_self)]
    fn _mirror_node(this: Gd<Self>, net_id: i64) -> Option<Obj> {
        obj_from(&this.upcast(), "_prop_nets", net_id).and_then(|behaviour| obj(&behaviour, "prop"))
    }
    #[func(gd_self)]
    fn _tick_seconds(this: Gd<Self>) -> f64 {
        obj(&this.upcast(), "net")
            .and_then(|net| obj(&net, "clock"))
            .map_or(0., |clock| crate::net_clock_frame::tick_duration(&clock))
    }
    #[func(gd_self)]
    fn _on_prop_spawned(this: Gd<Self>, prop: Option<Obj>) {
        if let Some(prop) = prop {
            spawn(this.upcast(), prop, false);
        }
    }
    #[func(gd_self)]
    fn _on_npc_spawned(this: Gd<Self>, npc: Obj) {
        spawn(this.upcast(), npc, true);
    }
    #[func(gd_self)]
    fn _on_prop_removed(this: Gd<Self>, prop: Option<Obj>, reason: StringName) {
        if let Some(prop) = prop {
            removed(this.upcast(), prop, reason, false);
        }
    }
    #[func(gd_self)]
    fn _on_npc_removed(this: Gd<Self>, npc: Obj, reason: StringName) {
        removed(this.upcast(), npc, reason, true);
    }
    #[func(gd_self)]
    fn _on_prop_refused(
        this: Gd<Self>,
        player_id: StringName,
        prop_id: StringName,
        reason: GString,
    ) {
        let bridge = this.upcast::<Object>();
        let id = session(&player_id);
        let peer = crate::net_glue::int(
            &bridge
                .get("_peer_of_player")
                .call("get", &[id.to_variant()]),
        );
        let mut w = Writer::new();
        w.write_varint(id);
        write_text(&mut w, &format!("Cannot spawn {prop_id}: {reason}"), 256);
        tell(&bridge, peer, 10, &PackedByteArray::from(w.bytes));
    }
}
