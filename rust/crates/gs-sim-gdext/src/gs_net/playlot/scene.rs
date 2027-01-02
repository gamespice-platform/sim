//! A late peer receives a complete roster and all bodies before its first snapshot.
use super::{
    GSSimPlaylotNet, Obj, broadcast,
    events::{put, session},
    flag, obj, tell, whole,
};
use crate::{
    body_mirror::GSSimBodyMirror,
    gs_net::{arena_join, registry},
    net_bits::stream::write_text,
    stock::Stock,
};
use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D, PackedScene, RigidBody3D};
use godot::prelude::*;
use gs_sim_snapshot::Writer;
static MID: Stock = Stock::new(
    "playlot_net_bridge_mid.gd",
    &["_admit", "_tell_world_props", "_register_toys"],
);
static BASE: Stock = Stock::new(
    "playlot_net_bridge_base.gd",
    &[
        "_toy_entity",
        "_release_toys",
        "_pair_pending_toys",
        "_apply_toys",
        "_behaviour_for",
    ],
);
static BRIDGE: Stock = Stock::new("playlot_net_bridge.gd", &["_apply_prop", "_mirror_arrived"]);
fn make(bridge: &Obj, field: &str) -> Option<Obj> {
    obj(bridge, field)?.call("new", &[]).try_to().ok()
}
fn enter(bridge: &Obj, identity: &Obj, id: i64) -> bool {
    let Some(net) = obj(bridge, "net") else {
        return false;
    };
    let (Some(mut registry), Some(clock)) = (obj(&net, "registry"), obj(&net, "clock")) else {
        return false;
    };
    let result = registry::register(
        &mut registry,
        Some(identity.clone()),
        id,
        whole(&clock, "tick"),
        &net.get("config"),
    );
    result.try_to::<Obj>().is_ok_and(|v| flag(&v, "ok"))
}
fn identity(bridge: &Obj, parent: &mut Gd<Node>) -> Option<Obj> {
    let mut identity = make(bridge, "Identity")?;
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &0i64.to_variant());
    identity.set("authority", &0i64.to_variant());
    parent.add_child(&identity.clone().try_cast::<Node>().ok()?);
    Some(identity)
}
fn remove(node: Obj) {
    let Ok(mut node) = node.try_cast::<Node>() else {
        return;
    };
    if let Some(mut parent) = node.get_parent() {
        parent.remove_child(&node);
        node.queue_free();
    }
}
fn toy(bridge: &mut Obj, toy: Option<Obj>, parent: &Obj, id: i64) -> Option<Obj> {
    if BASE.own(bridge) & 1 != 0 {
        return bridge
            .call("_toy_entity", vslice![toy, *parent, id])
            .try_to()
            .ok();
    }
    let mut behaviour = make(bridge, "PlaylotToyNet")?;
    let mut at = parent.clone().try_cast::<Node>().ok()?;
    let list = bridge.get("_toy_nets");
    let holder = toy.as_ref() != Some(parent);
    if holder {
        let mut child = Node3D::new_alloc();
        child.set_name(&format!("Toy{}", crate::net_glue::len(&list)));
        at.add_child(&child);
        at = child.upcast();
    }
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("toy", &toy.to_variant());
    at.add_child(&behaviour.clone().try_cast::<Node>().ok()?);
    if obj(bridge, "net").is_some_and(|n| flag(&n, "is_server")) {
        crate::body_mirror::pull_one(&mut behaviour);
    }
    let identity = identity(bridge, &mut at)?;
    if !enter(bridge, &identity, id) {
        remove(behaviour);
        remove(identity);
        if holder {
            remove(at.upcast());
        }
        return None;
    }
    list.call("append", vslice![behaviour]);
    Some(behaviour)
}
fn release(bridge: &mut Obj) {
    if BASE.own(bridge) & 2 != 0 {
        bridge.call("_release_toys", &[]);
        return;
    }
    let mut list = bridge.get("_toy_nets").to::<AnyArray>();
    let holder = obj(bridge, "_toy_holder");
    let mut reg = obj(bridge, "net").and_then(|n| obj(&n, "registry"));
    for item in list.iter_shared() {
        let Ok(behaviour) = item.try_to::<Obj>() else {
            continue;
        };
        if !behaviour.is_instance_valid() {
            continue;
        }
        let parent = behaviour
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|n| n.get_parent());
        if let Some(identity) = obj(&behaviour, "identity") {
            let id = whole(&identity, "net_id");
            if let Some(reg) = reg.as_mut()
                && reg.get("_by_id").to::<VarDictionary>().contains_key(id)
            {
                registry::unregister(reg, id);
            }
            remove(identity);
        }
        remove(behaviour);
        if let Some(parent) = parent
            && holder.is_some()
            && parent.get_parent().map(|p| p.upcast::<Object>()) == holder
        {
            remove(parent.upcast());
        }
    }
    list.clear();
}
fn map(game: &Obj) -> StringName {
    obj(game, "maps")
        .and_then(|m| obj(&m, "current"))
        .map_or_else(StringName::default, |m| m.get("id").to())
}
fn pair(bridge: &mut Obj) {
    if BASE.own(bridge) & 4 != 0 {
        bridge.call("_pair_pending_toys", &[]);
        return;
    }
    if !obj(bridge, "net").is_some_and(|n| !flag(&n, "is_server")) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let mut box_node =
        obj(&game, "toys").filter(|_| map(&game) == bridge.get("_toys_map").to::<StringName>());
    let list = bridge.get("_toy_nets").to::<AnyArray>();
    for (i, item) in list.iter_shared().enumerate() {
        let Ok(mut behaviour) = item.try_to::<Obj>() else {
            continue;
        };
        let body = box_node
            .as_mut()
            .map_or_else(Variant::nil, |b| b.call("toy", vslice![i as i64]));
        behaviour.set("toy", &body);
    }
}
pub(super) fn toys(bridge: &mut Obj, level: StringName, ids: PackedInt64Array) {
    if BASE.own(bridge) & 8 != 0 {
        bridge.call(
            "_apply_toys",
            vslice![vdict! {"map_id"=>&level,"ids"=>&ids,"ok"=>true}],
        );
        return;
    }
    if !obj(bridge, "net").is_some_and(|n| !flag(&n, "is_server")) {
        return;
    }
    release(bridge);
    let holder = if let Some(holder) = obj(bridge, "_toy_holder") {
        holder
    } else {
        let Ok(mut host) = bridge.clone().try_cast::<Node>() else {
            return;
        };
        let mut node = Node3D::new_alloc();
        node.set_name("ToyMirrors");
        host.add_child(&node);
        bridge.set("_toy_holder", &node.to_variant());
        node.upcast()
    };
    bridge.set("_toys_map", &level.to_variant());
    for &id in ids.as_slice() {
        toy(bridge, None, &holder, id);
    }
    pair(bridge);
}
fn register_toys(bridge: &mut Obj) {
    if MID.own(bridge) & 4 != 0 {
        bridge.call("_register_toys", &[]);
        return;
    }
    if !obj(bridge, "net").is_some_and(|n| flag(&n, "is_server")) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    release(bridge);
    let mut ids = Vec::new();
    if let Some(box_node) = obj(&game, "toys") {
        for row in box_node.get("toys").to::<AnyArray>().iter_shared() {
            let Ok(body) = row.try_to::<Obj>() else {
                continue;
            };
            let Some(identity) =
                toy(bridge, Some(body.clone()), &body, 0).and_then(|b| obj(&b, "identity"))
            else {
                break;
            };
            ids.push(whole(&identity, "net_id"));
        }
    }
    let mut w = Writer::new();
    write_text(&mut w, &map(&game).to_string(), 64);
    w.write_varint(ids.len() as i64);
    for id in ids {
        w.write_varint(id);
    }
    let body = PackedByteArray::from(w.bytes);
    bridge.set("_toys_body", &body.to_variant());
    broadcast(bridge, 24, &body);
}
fn behaviour(bridge: &mut Obj, def: Option<&Obj>) -> Option<Obj> {
    if BASE.own(bridge) & 16 != 0 {
        return bridge
            .call("_behaviour_for", vslice![def.cloned()])
            .try_to()
            .ok();
    }
    let meta = def.map_or_else(VarDictionary::new, |def| def.get("meta").to());
    let kind = meta
        .get("kind")
        .map_or_else(String::new, |v| v.stringify().to_string().to_lowercase());
    let field = if kind == "vehicle" {
        "PlaylotVehicleNet"
    } else if meta.get("armed").is_some_and(|v| v.booleanize()) {
        "PlaylotNpcNet"
    } else {
        "PlaylotPropNet"
    };
    make(bridge, field)
}
fn arrived(bridge: &mut Obj, id: i64, net: Option<&Obj>) {
    if BRIDGE.own(bridge) & 2 != 0 {
        bridge.call("_mirror_arrived", vslice![id, net.cloned()]);
        return;
    }
    if let Some(net) = net {
        net.clone().set(
            "mirror_of",
            &Callable::from_object_method(bridge, "_mirror_node").to_variant(),
        );
    }
    GSSimBodyMirror::new_gd()
        .bind()
        .peer_came(bridge.get("_prop_nets").to(), id);
}
pub(super) fn apply_prop(bridge: &mut Obj, info: &VarDictionary) {
    if BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("_apply_prop", vslice![*info]);
        return;
    }
    if !info.get("ok").is_some_and(|v| v.booleanize()) {
        return;
    }
    let id = info.at("net_id").to::<i64>();
    let mut nets = bridge.get("_prop_nets").to::<VarDictionary>();
    if nets.contains_key(id) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let Some(mut catalogue) = obj(&game, "props").and_then(|p| obj(&p, "catalogue")) else {
        return;
    };
    let kind = info.at("kind_id");
    let def = catalogue
        .call("get_prop", vslice![kind])
        .try_to::<Obj>()
        .ok();
    let mut waves = obj(bridge, "PlaylotWaves");
    let npc = if let Some(npc) = obj(bridge, "npc_catalogue") {
        Some(npc)
    } else {
        let found = waves
            .as_mut()
            .and_then(|w| w.call("shared_catalogue", &[]).try_to::<Obj>().ok());
        bridge.set("npc_catalogue", &found.to_variant());
        found
    };
    let source = def
        .clone()
        .or_else(|| npc.and_then(|mut c| c.call("get_npc", vslice![kind]).try_to::<Obj>().ok()));
    let Some(source) = source else {
        return;
    };
    let path = source.get("scene_path").stringify();
    if path.is_empty() {
        return;
    }
    let Ok(scene) = try_load::<PackedScene>(&path) else {
        return;
    };
    let Some(mut body) = scene
        .instantiate()
        .and_then(|n| n.try_cast::<Node3D>().ok())
    else {
        return;
    };
    if let Ok(mut rigid) = body.clone().try_cast::<RigidBody3D>() {
        rigid.set_freeze_enabled(true);
    }
    let Some(mut parent) = obj(&game, "world")
        .unwrap_or_else(|| game.clone())
        .try_cast::<Node>()
        .ok()
    else {
        return;
    };
    parent.add_child(&body);
    body.set_global_position(info.at("position").to());
    if let Some(def) = def.as_ref() {
        static PROP: Stock = Stock::new("playlot_prop.gd", &[]);
        if PROP.extends(&body) {
            body.call("configure", vslice![*def]);
        }
        if let Some(mut stack) = obj(&game, "player_stack")
            && let Some(mut factory) = obj(bridge, "Playlot")
        {
            let layer = factory.call("layer_for", vslice![*def, false]);
            stack.call("classify", vslice![body, layer]);
        }
    } else if let Some(waves) = waves.as_mut() {
        waves.call("dress", vslice![body, kind.stringify()]);
    }
    let Some(mut net) = behaviour(bridge, def.as_ref()) else {
        body.queue_free();
        return;
    };
    net.set("name", &"Net".to_variant());
    net.set("prop", &body.to_variant());
    if let Ok(child) = net.clone().try_cast::<Node>() {
        body.add_child(&child);
    }
    let Some(identity) = identity(bridge, &mut body.clone().upcast()) else {
        body.queue_free();
        return;
    };
    if !enter(bridge, &identity, id) {
        body.queue_free();
        return;
    }
    nets.set(id, &net);
    arrived(bridge, id, Some(&net));
    net.set(
        "tick_seconds_fn",
        &Callable::from_object_method(bridge, "_tick_seconds").to_variant(),
    );
    bridge.emit_signal("props_changed", &[]);
    bridge.emit_signal(
        "prop_arrived",
        vslice![body.get_global_position(), info.at("owner_id")],
    );
}
fn props(bridge: &mut Obj, peer: i64) {
    if MID.own(bridge) & 2 != 0 {
        bridge.call("_tell_world_props", vslice![peer]);
        return;
    }
    let Some(mut spawner) = obj(bridge, "game").and_then(|g| obj(&g, "props")) else {
        return;
    };
    let kinds = bridge.get("_npc_kinds").to::<VarDictionary>();
    for (instance, raw) in bridge.get("_prop_nets").to::<VarDictionary>().iter_shared() {
        let Ok(net) = raw.try_to::<Obj>() else {
            continue;
        };
        let Some(identity) = obj(&net, "identity") else {
            continue;
        };
        let prop = spawner
            .call("get_prop", vslice![instance])
            .try_to::<Obj>()
            .ok();
        let (kind, owner, entity) = if let Some(prop) = prop {
            let Some(def) = obj(&prop, "def") else {
                continue;
            };
            let owner = session(&StringName::from(&prop.get("owner_id").stringify()));
            let meta = def.get("meta").to::<VarDictionary>();
            let kind = meta
                .get("kind")
                .map_or_else(String::new, |v| v.stringify().to_string().to_lowercase());
            (def.get("id"), owner, kind == "entity" || kind == "npc")
        } else if let Some(id) = kinds.get(&instance) {
            (id, 0, true)
        } else {
            continue;
        };
        let mut w = Writer::new();
        w.write_varint(whole(&identity, "net_id"));
        write_text(&mut w, &kind.stringify().to_string(), 64);
        w.write_varint(owner);
        w.write_bits(i64::from(entity), 1);
        put(&mut w, net.get("net_position").to());
        tell(bridge, peer, 4, &PackedByteArray::from(w.bytes));
    }
}
pub(super) fn admit(bridge: &mut Obj, peer: i64) {
    if MID.own(bridge) & 1 != 0 {
        bridge.call("_admit", vslice![peer]);
        return;
    }
    let Some((id, fresh)) = arena_join::ready(bridge, peer) else {
        return;
    };
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let Some(clock) = obj(bridge, "net").and_then(|n| obj(&n, "clock")) else {
        return;
    };
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_bits(whole(&game, "tick_rate"), 9);
    w.write_varint(whole(&clock, "tick"));
    write_text(&mut w, &map(&game).to_string(), 64);
    let speed = super::joins::speed(&game);
    for value in [speed.x, speed.y, speed.z] {
        w.write_float32(value as f64);
    }
    tell(bridge, peer, 0, &PackedByteArray::from(w.bytes));
    for id in bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .keys_array()
        .iter_shared()
    {
        let body = super::joins::join_body(bridge, id.to());
        tell(bridge, peer, 1, &body);
    }
    if let Some(mut pickup) = obj(&game, "pickup") {
        for key in game
            .get("players")
            .to::<godot::builtin::AnyDictionary>()
            .keys_array()
            .iter_shared()
        {
            if pickup.call("is_held", vslice![key]).booleanize() {
                let mut w = Writer::new();
                w.write_varint(session(&key.to()));
                w.write_varint(0);
                w.write_bits(0, 8);
                w.write_bits(1, 1);
                tell(bridge, peer, 11, &PackedByteArray::from(w.bytes));
            }
        }
    }
    for (id, tool) in bridge.get("_tool_of").to::<VarDictionary>().iter_shared() {
        let mut w = Writer::new();
        w.write_varint(id.to());
        write_text(&mut w, &tool.stringify().to_string(), 64);
        tell(bridge, peer, 7, &PackedByteArray::from(w.bytes));
    }
    for pane in game.get("broken_panes").to::<AnyArray>().iter_shared() {
        let mut w = Writer::new();
        w.write_varint(pane.to());
        tell(bridge, peer, 22, &PackedByteArray::from(w.bytes));
    }
    for (holder, prop) in bridge.get("held_props").to::<VarDictionary>().iter_shared() {
        let mut w = Writer::new();
        w.write_varint(holder.to());
        w.write_varint(prop.to());
        w.write_bits(0, 1);
        tell(bridge, peer, 6, &PackedByteArray::from(w.bytes));
    }
    if let Some(weapons) = obj(bridge, "weapon_net") {
        super::weapons::snapshot(&weapons, peer, obj(&game, "weapon_layer"));
    }
    let toys = bridge.get("_toys_body").to::<PackedByteArray>();
    if !toys.is_empty() {
        tell(bridge, peer, 24, &toys);
    }
    let clock = bridge.get("clock_fn").to::<Callable>();
    if clock.is_valid() {
        tell(
            bridge,
            peer,
            17,
            &super::events::clock(&clock.call(&[]).to()),
        );
    }
    props(bridge, peer);
    if let Some(mut shots) = obj(&game, "projectiles") {
        for row in shots
            .call("join_launches", &[])
            .to::<AnyArray>()
            .iter_shared()
        {
            let row = row.to::<VarDictionary>();
            if let Ok(spawn) = row.at("spawn").try_to::<Obj>() {
                let body = super::events::launch(
                    row.at("serial").to(),
                    &spawn,
                    &row.at("owner_id"),
                    row.at("sticks").booleanize(),
                );
                tell(bridge, peer, 19, &body);
            }
        }
    }
    if let Some(mut inventory) = obj(bridge, "inventory_net") {
        super::inventory::admit(&mut inventory, peer, id);
    }
    if fresh {
        bridge.emit_signal("peer_admitted", vslice![peer]);
    }
}
#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn _admit(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_admit");
        admit(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _tell_world_props(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_tell_world_props");
        props(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _on_map_ready(this: Gd<Self>, map: Obj) {
        let mut bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        write_text(&mut w, &map.get("id").stringify().to_string(), 64);
        broadcast(&bridge, 3, &PackedByteArray::from(w.bytes));
        register_toys(&mut bridge);
        for id in bridge
            .get("_behaviours")
            .to::<VarDictionary>()
            .keys_array()
            .iter_shared()
        {
            let body = super::joins::join_body(&mut bridge, id.to());
            broadcast(&bridge, 1, &body);
        }
    }
    #[func(gd_self)]
    fn _register_toys(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_register_toys");
        register_toys(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _toy_entity(this: Gd<Self>, body: Option<Obj>, parent: Obj, net_id: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_toy_entity");
        toy(&mut this.upcast(), body, &parent, net_id)
    }
    #[func(gd_self)]
    fn _release_toys(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_release_toys");
        release(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _apply_toys(this: Gd<Self>, told: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_apply_toys");
        toys(
            &mut this.upcast(),
            told.at("map_id").to(),
            told.at("ids").to(),
        )
    }
    #[func(gd_self)]
    fn _pair_pending_toys(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_pair_pending_toys");
        pair(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _unpair_toys(this: Gd<Self>) {
        for row in this
            .upcast::<Object>()
            .get("_toy_nets")
            .to::<AnyArray>()
            .iter_shared()
        {
            if let Ok(mut net) = row.try_to::<Obj>()
                && net.is_instance_valid()
            {
                net.set("toy", &Variant::nil());
            }
        }
    }
    #[func(gd_self)]
    fn _apply_prop(this: Gd<Self>, info: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_apply_prop");
        apply_prop(&mut this.upcast(), &info)
    }
    #[func(gd_self)]
    fn _mirror_arrived(this: Gd<Self>, net_id: i64, behaviour: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "_mirror_arrived");
        arrived(&mut this.upcast(), net_id, behaviour.as_ref())
    }
}
