//! Keep toy identities registered while a replacement lot is loading.
use super::{GSSimDeliveryTick, Obj, Stock, bodies, broadcast, obj};
use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D};
use godot::prelude::*;
static TOYS: Stock = Stock::new(
    "dd_net_bridge.gd",
    &[
        "_register_toys",
        "_release_toys",
        "_toy_entity",
        "_apply_toys",
        "_pair_pending_toys",
        "_unpair_toys",
    ],
);
fn nodes(bridge: &Obj) -> AnyArray {
    bridge.get("_toy_nets").to()
}
fn detach(mut object: Gd<Node>) {
    if let Some(mut parent) = object.get_parent() {
        parent.remove_child(&object);
    }
    object.queue_free();
}
fn entity(bridge: &mut Obj, toy: Option<Obj>, parent: &Obj, id: i64) -> Option<Obj> {
    if TOYS.own(bridge) & 4 != 0 {
        return bridge
            .call("_toy_entity", vslice![toy, *parent, id])
            .try_to()
            .ok();
    }
    let net = obj(bridge, "net")?;
    let mut registry = obj(&net, "registry")?;
    let mut behaviour = bodies::factory(bridge, "DdToyNet")?;
    let mut identity = bodies::factory(bridge, "_identity_script")?;
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("toy", &toy.to_variant());
    let mut parent = parent.clone().cast::<Node>();
    let mut at = if toy.is_some() {
        parent.clone()
    } else {
        let mut holder = Node3D::new_alloc();
        holder.set_name(&format!("Toy{}", nodes(bridge).len()));
        parent.add_child(&holder);
        holder.upcast::<Node>()
    };
    let child = behaviour.clone().cast::<Node>();
    at.add_child(&child);
    if net.get("is_server").booleanize() && !crate::body_mirror::pull_one(&mut behaviour) {
        behaviour.call("pull", &[]);
    }
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &0i64.to_variant());
    identity.set("authority", &0i64.to_variant());
    let identity_node = identity.clone().cast::<Node>();
    at.add_child(&identity_node);
    let tick = obj(&net, "clock").map_or(0, |c| c.get("tick").to::<i64>());
    let result = crate::gs_net::registry::register(
        &mut registry,
        Some(identity.clone()),
        id,
        tick,
        &net.get("config"),
    );
    if !result
        .try_to::<Obj>()
        .is_ok_and(|r| r.get("ok").booleanize())
    {
        detach(child);
        detach(identity_node);
        if at != parent {
            detach(at);
        }
        return None;
    }
    bridge.get("_toy_nets").call("append", vslice![behaviour]);
    Some(behaviour)
}
fn release(bridge: &mut Obj) {
    if TOYS.own(bridge) & 2 != 0 {
        bridge.call("_release_toys", &[]);
        return;
    }
    let holder = obj(bridge, "_toy_holder").and_then(|h| h.try_cast::<Node>().ok());
    for item in nodes(bridge).iter_shared() {
        let Some(behaviour) = item.try_to::<Obj>().ok().filter(Gd::is_instance_valid) else {
            continue;
        };
        let node = behaviour.clone().cast::<Node>();
        let at = node.get_parent();
        if let Some(identity) = obj(&behaviour, "identity").filter(Gd::is_instance_valid) {
            let id = identity.get("net_id").to::<i64>();
            bodies::unregister(bridge, id);
            if let Some(net) = obj(bridge, "net").filter(|n| n.get("is_server").booleanize()) {
                crate::net_frame::forget_history(&net, id);
            }
            detach(identity.cast::<Node>());
        }
        detach(node);
        if let Some(at) = at
            && holder.is_some()
            && at.get_parent() == holder
        {
            detach(at);
        }
    }
    bridge.get("_toy_nets").call("clear", &[]);
}
fn register(bridge: &mut Obj) {
    if obj(bridge, "net").is_none_or(|n| !n.get("is_server").booleanize()) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    release(bridge);
    let mut ids = VarArray::new();
    if let Some(toys) = obj(&game, "toys")
        && let Ok(list) = toys.get("toys").try_to::<AnyArray>()
    {
        for raw in list.iter_shared() {
            let Ok(toy) = raw.try_to::<Obj>() else {
                break;
            };
            let Some(behaviour) = entity(bridge, Some(toy.clone()), &toy, 0) else {
                break;
            };
            if let Some(identity) = obj(&behaviour, "identity") {
                ids.push(&identity.get("net_id"));
            }
        }
    }
    let body = vdict! {"map"=>"lot","ids"=>&ids};
    bridge.set("_toys_body", &body.to_variant());
    broadcast(bridge, 12, &body);
}
fn pair(bridge: &mut Obj) {
    if TOYS.own(bridge) & 16 != 0 {
        bridge.call("_pair_pending_toys", &[]);
        return;
    }
    if obj(bridge, "net").is_none_or(|n| n.get("is_server").booleanize()) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let toys = obj(&game, "toys").filter(|_| bridge.get("_toys_map").stringify() == "lot");
    let rows = toys.and_then(|t| t.get("toys").try_to::<AnyArray>().ok());
    for (i, item) in nodes(bridge).iter_shared().enumerate() {
        let Some(mut behaviour) = item.try_to::<Obj>().ok().filter(Gd::is_instance_valid) else {
            continue;
        };
        let toy = rows.as_ref().and_then(|a| a.get(i)).unwrap_or_default();
        behaviour.set("toy", &toy);
    }
}
pub(super) fn apply(bridge: &mut Obj, map: StringName, ids: PackedInt64Array) {
    if TOYS.own(bridge) & 8 != 0 {
        bridge.call("_apply_toys", vslice![vdict! {"map_id"=>&map,"ids"=>&ids}]);
        return;
    }
    if obj(bridge, "net").is_none_or(|n| n.get("is_server").booleanize()) {
        return;
    }
    release(bridge);
    let holder = obj(bridge, "_toy_holder").unwrap_or_else(|| {
        let mut node = Node3D::new_alloc();
        node.set_name("ToyMirrors");
        bridge.clone().cast::<Node>().add_child(&node);
        bridge.set("_toy_holder", &node.to_variant());
        node.upcast()
    });
    bridge.set("_toys_map", &map.to_variant());
    for &id in ids.as_slice() {
        entity(bridge, None, &holder, id);
    }
    pair(bridge);
}
fn clear(bridge: &Obj) {
    for raw in nodes(bridge).iter_shared() {
        if let Some(mut behaviour) = raw.try_to::<Obj>().ok().filter(Gd::is_instance_valid) {
            behaviour.set("toy", &Variant::nil());
        }
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn register_toys(mut bridge: Obj) {
        register(&mut bridge);
    }
    #[func]
    fn release_toys(mut bridge: Obj) {
        let _entered = crate::stock::entered(&bridge, "_release_toys");
        release(&mut bridge);
    }
    #[func]
    fn pair_toys(mut bridge: Obj) {
        let _entered = crate::stock::entered(&bridge, "_pair_pending_toys");
        pair(&mut bridge);
    }
    #[func]
    fn unpair_toys(bridge: Obj) {
        clear(&bridge);
    }
    #[func]
    fn apply_toys(mut bridge: Obj, map: StringName, ids: PackedInt64Array) {
        let _entered = crate::stock::entered(&bridge, "_apply_toys");
        apply(&mut bridge, map, ids);
    }
}
