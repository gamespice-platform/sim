//! The map's network entities and their state are independent of the local map load.
//! A client registers each toy immediately, then pairs it by index when that map is available.
use super::{
    GSSimFcEventWire as Wire,
    dispatch::{GSSimFcPropTransport, GSSimFcTransportNode},
    seats,
};
use crate::fatal_contact::send::{event, tell_props};
use crate::game_frame::obj;
use crate::net_bits::stream::GSSimNetReader;
use crate::net_glue::{add, at, flag, int, len, prop, whole};
use crate::stock::Stock;
use godot::classes::{Node, Node3D, SceneTree};
use godot::prelude::*;
type Obj = Gd<Object>;

static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &[
        "_apply_toys",
        "_toy_entity",
        "_release_toys",
        "_pair_pending_toys",
        "_apply_pane_broken",
        "_apply_prop_broken",
        "_pane_fx",
        "_pane_quiet",
        "_burst_at",
        "_send_event",
        "_watch_horde",
        "_watch_panes",
    ],
);
static SIDE: Stock = Stock::new(
    "fc_net_props.gd",
    &[
        "add_peer",
        "_state",
        "_give_state",
        "_catch_up",
        "_tell",
        "_same_map",
        "_props_now",
    ],
);
static FIELD: Stock = Stock::new("gs_prop_phys_field.gd", &["snapshot"]);
static GLASS: Stock = Stock::new("gs_map_glass.gd", &["apply_broken"]);
fn release(bridge: &Obj) {
    let net = obj(bridge, "net");
    let rows = bridge.get("_toy_nets");
    let holder = obj(bridge, "_toy_holder");
    for i in 0..len(&rows) {
        let Ok(behaviour) = at(&rows, i).try_to::<Gd<Node>>() else {
            continue;
        };
        let identity = obj(&behaviour.clone().upcast(), "identity");
        if let (Some(net), Some(identity)) = (net.as_ref(), identity.as_ref()) {
            let id = whole(identity, "net_id");
            if let Some(mut registry) = obj(net, "registry")
                && !crate::net_tables::identity(&mut registry, &id.to_variant()).is_nil()
            {
                seats::unregister(net, id);
            }
        }
        let parent = behaviour.get_parent();
        for mut node in [
            identity.and_then(|v| v.try_cast::<Node>().ok()),
            Some(behaviour),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(mut home) = node.get_parent() {
                home.remove_child(&node);
                node.queue_free();
            }
        }
        if let Some(mut parent) = parent
            && let Some(mut holder) = holder.clone().and_then(|h| h.try_cast::<Node>().ok())
            && parent.get_parent() == Some(holder.clone())
        {
            holder.remove_child(&parent);
            parent.queue_free();
        }
    }
    rows.call("clear", &[]);
}
fn reset_toys(bridge: &mut Obj) {
    if BRIDGE.own(bridge) & 4 != 0 {
        bridge.call("_release_toys", &[]);
    } else {
        release(bridge);
    }
}
fn build(bridge: &Obj, toy: Option<Obj>, parent: Obj, id: i64) -> Option<Obj> {
    let net = obj(bridge, "net")?;
    let mut behaviour = obj(bridge, "_toy_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    behaviour.set("toy", &toy.to_variant());
    let rows = bridge.get("_toy_nets");
    let holder = if toy.as_ref() != Some(&parent) {
        let node = Node3D::new_alloc().upcast::<Object>();
        seats::child(&parent, &node, &format!("Toy{}", len(&rows)));
        Some(node)
    } else {
        None
    };
    let root = holder.as_ref().unwrap_or(&parent);
    seats::child(root, &behaviour, "Net");
    if flag(&net, "is_server") {
        crate::body_mirror::pull_one(&mut behaviour);
    }
    let identity = seats::identity(bridge, root, 0, false, false)?;
    if !prop(&seats::register(&net, identity.clone(), id), "ok").booleanize() {
        for mut child in [behaviour, identity]
            .into_iter()
            .filter_map(|v| v.try_cast::<Node>().ok())
        {
            if let Some(mut node) = child.get_parent() {
                node.remove_child(&child);
            }
            child.queue_free();
        }
        if let Some(mut holder) = holder.and_then(|h| h.try_cast::<Node>().ok()) {
            if let Some(mut parent) = holder.get_parent() {
                parent.remove_child(&holder);
            }
            holder.queue_free();
        }
        return None;
    }
    rows.call("append", &[behaviour.to_variant()]);
    Some(behaviour)
}
fn entity(bridge: &mut Obj, toy: Option<Obj>, parent: Obj, id: i64) -> Option<Obj> {
    if BRIDGE.own(bridge) & 2 != 0 {
        bridge
            .call("_toy_entity", vslice![toy, parent, id])
            .try_to()
            .ok()
    } else {
        build(bridge, toy, parent, id)
    }
}
fn register_toys(bridge: &mut Obj) {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    reset_toys(bridge);
    let mut ids = PackedInt64Array::new();
    if let Some(toys) = obj(&game, "toys") {
        let bodies = toys.get("toys");
        for i in 0..len(&bodies) {
            let Ok(toy) = at(&bodies, i).try_to::<Obj>() else {
                break;
            };
            let Some(behaviour) = entity(bridge, Some(toy.clone()), toy, 0) else {
                break;
            };
            if let Some(identity) = obj(&behaviour, "identity") {
                ids.push(whole(&identity, "net_id"));
            }
        }
    }
    let map = obj(&game, "map").map_or_else(StringName::default, |map| map.get("id").to());
    let body = Wire::write_toys(map, ids);
    bridge.set("_toys_body", &body.to_variant());
    event(bridge, 0, 16, body);
}
fn pair(bridge: &Obj) {
    let (Some(net), Some(game)) = (obj(bridge, "net"), obj(bridge, "game")) else {
        return;
    };
    if flag(&net, "is_server") {
        return;
    }
    let toys = obj(&game, "toys")
        .filter(|_| obj(&game, "map").is_some_and(|map| map.get("id") == bridge.get("_toys_map")));
    let bodies = toys.map(|box_| box_.get("toys"));
    let rows = bridge.get("_toy_nets");
    for i in 0..len(&rows) {
        let Ok(mut behaviour) = at(&rows, i).try_to::<Obj>() else {
            continue;
        };
        let toy = bodies
            .as_ref()
            .filter(|list| i < len(list))
            .map_or_else(Variant::nil, |list| at(list, i));
        behaviour.set("toy", &toy);
    }
}
fn apply_toys(bridge: &mut Obj, told: VarDictionary) {
    if !obj(bridge, "net").is_some_and(|net| !flag(&net, "is_server")) {
        return;
    }
    reset_toys(bridge);
    let holder = obj(bridge, "_toy_holder").unwrap_or_else(|| {
        let holder = Node3D::new_alloc().upcast::<Object>();
        seats::child(bridge, &holder, "ToyMirrors");
        bridge.set("_toy_holder", &holder.to_variant());
        holder
    });
    bridge.set("_toys_map", &told.at("map_id"));
    for &id in told.at("ids").to::<PackedInt64Array>().as_slice() {
        entity(bridge, None, holder.clone(), id);
    }
    if BRIDGE.own(bridge) & 8 != 0 {
        bridge.call("_pair_pending_toys", &[]);
    } else {
        pair(bridge);
    }
}
pub(crate) fn toys(bridge: &mut Obj, told: VarDictionary) {
    if BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("_apply_toys", &[told.to_variant()]);
    } else {
        apply_toys(bridge, told);
    }
}
fn tree(bridge: &Obj) -> Option<Gd<SceneTree>> {
    bridge.clone().try_cast::<Node>().ok()?.get_tree_or_null()
}
fn burst(bridge: &Obj, material: GString, at: Vector3) {
    if let Some(mut fx) = tree(bridge).and_then(|tree| tree.get_first_node_in_group("fc_break_fx"))
    {
        fx.call("burst", vslice![material, at, Vector3::UP, 1.0]);
    }
}
fn fx(bridge: &mut Obj, pane: &Obj, at: Vector3) {
    if BRIDGE.own(bridge) & 64 != 0 {
        bridge.call("_pane_fx", vslice![*pane, at]);
    } else {
        burst(bridge, pane.get("kind").stringify(), at);
    }
}
fn quiet(bridge: &mut Obj, pane: &mut Obj) {
    if BRIDGE.own(bridge) & 128 != 0 {
        bridge.call("_pane_quiet", vslice![*pane]);
    } else if tree(bridge).is_some_and(|tree| tree.get_first_node_in_group("fc_break_fx").is_some())
    {
        pane.set("shard_count", &0.to_variant());
    }
}
fn broken_stock(bridge: &mut Obj, reader: Gd<GSSimNetReader>, glass: bool) {
    let row = if glass {
        Wire::read_taken(reader)
    } else {
        Wire::read_npc(reader)
    };
    if !row.at("ok").booleanize() {
        return;
    }
    let Some(tree) = tree(bridge) else { return };
    if !glass {
        let material = row.at("kind_id").stringify();
        let point = row.at("position").to::<Vector3>();
        if BRIDGE.own(bridge) & 256 != 0 {
            bridge.call("_burst_at", vslice![material, point]);
        } else {
            burst(bridge, material, point);
        }
        return;
    }
    let id = int(&row.at("id"));
    for pane in tree.get_nodes_in_group("gs_map_glass").iter_shared() {
        let mut pane = pane.upcast::<Object>();
        if whole(&pane, "model") != id {
            continue;
        }
        pane.set("authoritative", &false.to_variant());
        quiet(bridge, &mut pane);
        #[cfg(feature = "movers")]
        if GLASS.extends(&pane) && GLASS.own(&pane) == 0 {
            if let Ok(mut glass) = pane.clone().try_cast::<Node3D>() {
                crate::map_glass::broken(&mut glass, Vector3::ZERO, StringName::default());
            }
        } else {
            pane.call("apply_broken", &[]);
        }
        #[cfg(not(feature = "movers"))]
        pane.call("apply_broken", &[]);
        fx(bridge, &pane, pane.get("global_position").to());
    }
}
pub(crate) fn broken(bridge: &mut Obj, reader: Gd<GSSimNetReader>, glass: bool) {
    let (mask, name) = if glass {
        (16, "_apply_pane_broken")
    } else {
        (32, "_apply_prop_broken")
    };
    if BRIDGE.own(bridge) & mask != 0 {
        bridge.call(name, vslice![reader]);
    } else {
        broken_stock(bridge, reader, glass);
    }
}
pub(super) fn watch_panes(bridge: &mut Obj) {
    let (Some(tree), Some(mut game)) = (tree(bridge), obj(bridge, "game")) else {
        return;
    };
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return;
    }
    if game.to_variant() != bridge.get("_panes_game_hooked") {
        bridge.set("_panes_game_hooked", &game.to_variant());
        if game.has_signal("map_changed") {
            game.connect(
                "map_changed",
                &Callable::from_object_method(bridge, "_pane_map_changed"),
            );
        }
    }
    if let Some(mut props) = tree.get_first_node_in_group("arena_props")
        && !props.has_meta("fc_watched")
    {
        props.set_meta("fc_watched", &true.to_variant());
        props.connect(
            "prop_broke",
            &Callable::from_object_method(bridge, "_on_prop_broke"),
        );
    }
    let count = i64::from(tree.get_node_count_in_group("gs_map_glass"));
    let epoch = whole(bridge, "_panes_epoch");
    if count == whole(bridge, "_panes_seen") && epoch == whole(bridge, "_panes_done") {
        return;
    }
    bridge.set("_panes_seen", &count.to_variant());
    bridge.set("_panes_done", &epoch.to_variant());
    for pane in tree.get_nodes_in_group("gs_map_glass").iter_shared() {
        let mut pane = pane.upcast::<Object>();
        if pane.has_meta("fc_watched") {
            continue;
        }
        pane.set_meta("fc_watched", &true.to_variant());
        quiet(bridge, &mut pane);
        let call = Callable::from_object_method(bridge, "_on_pane_broken").bind(vslice![pane]);
        pane.connect("broken", &call);
    }
}
fn state(side: &mut Obj, peer: i64) {
    if SIDE.own(side) & 2 != 0 {
        side.call("_state", &[peer.to_variant()]);
    } else {
        state_stock(side, peer);
    }
}
fn state_stock(side: &mut Obj, peer: i64) {
    if peer == 0 {
        side.set("_news", &0.to_variant());
    }
    let bytes = obj(side, "_field").map_or_else(PackedByteArray::new, |mut field| {
        #[cfg(feature = "prop_field")]
        if FIELD.extends(&field) && FIELD.own(&field) == 0 {
            return crate::prop_field::transport::native(&field)
                .map(|mut n| n.bind_mut().snapshot())
                .unwrap_or_default();
        }
        field.call("snapshot", &[]).to()
    });
    if SIDE.own(side) & 16 != 0 {
        side.call("_tell", vslice![peer, 1i64, bytes]);
    } else {
        tell_props(side, peer, 1, &bytes);
    }
}
pub(crate) fn add_peer(side: &mut Obj, peer: i64) {
    if SIDE.own(side) & 1 != 0 {
        side.call("add_peer", &[peer.to_variant()]);
    } else if obj(side, "_field").is_some() {
        state(side, peer);
    }
}
fn apply_state(field: &mut Obj, bytes: PackedByteArray) {
    #[cfg(feature = "prop_field")]
    crate::prop_field::transport::receive(field, bytes);
    #[cfg(not(feature = "prop_field"))]
    field.call("receive", &[bytes.to_variant()]);
}
fn give_stock(side: &Obj, bytes: PackedByteArray) {
    let Some(mut field) = obj(side, "_field") else {
        return;
    };
    #[cfg(feature = "prop_field")]
    crate::prop_field::transport::reset(&mut field);
    #[cfg(not(feature = "prop_field"))]
    field.call("reset", &[]);
    apply_state(&mut field, bytes);
}
pub(crate) fn give_state(side: &mut Obj, bytes: PackedByteArray) {
    if SIDE.own(side) & 4 != 0 {
        side.call("_give_state", &[bytes.to_variant()]);
    } else {
        give_stock(side, bytes);
    }
}
fn same(side: &Obj) -> bool {
    obj(side, "bridge")
        .and_then(|bridge| obj(&bridge, "game"))
        .and_then(|game| obj(&game, "map"))
        .is_some_and(|map| map.get("id").stringify() == side.get("_told_map").stringify())
}
fn catch_stock(side: &mut Obj) {
    let props = if SIDE.own(side) & 64 != 0 {
        side.call("_props_now", &[]).try_to::<Obj>().ok()
    } else {
        obj(side, "bridge")
            .and_then(|bridge| obj(&bridge, "game"))
            .and_then(|game| obj(&game, "map_props"))
    };
    let field = props.and_then(|props| obj(&props, "field"));
    side.set("_field", &field.to_variant());
    let Some(mut field) = field else { return };
    let told = side.get("_told");
    if len(&told) == 0 {
        return;
    }
    let fits = if SIDE.own(side) & 32 != 0 {
        side.call("_same_map", &[]).booleanize()
    } else {
        same(side)
    };
    if !fits {
        return;
    }
    give_state(side, at(&told, 0).to());
    for i in 1..len(&told) {
        apply_state(&mut field, at(&told, i).to());
    }
}
pub(crate) fn catch_up(side: &mut Obj) {
    if SIDE.own(side) & 8 != 0 {
        side.call("_catch_up", &[]);
    } else {
        catch_stock(side);
    }
}
#[godot_api(secondary)]
impl GSSimFcPropTransport {
    #[func(gd_self)]
    fn _state(this: Gd<Self>, peer: i64) {
        state_stock(&mut this.upcast(), peer);
    }
    #[func(gd_self)]
    fn _refresh(this: Gd<Self>) {
        let mut side = this.upcast();
        if obj(&side, "_field").is_some() {
            state(&mut side, 0);
        }
    }
    #[func(gd_self)]
    fn add_peer(this: Gd<Self>, peer: i64) {
        let mut side = this.upcast();
        if obj(&side, "_field").is_some() {
            state(&mut side, peer);
        }
    }
    #[func(gd_self)]
    fn _give_state(this: Gd<Self>, bytes: PackedByteArray) {
        give_stock(&this.upcast(), bytes);
    }
    #[func(gd_self)]
    fn _catch_up(this: Gd<Self>) {
        catch_stock(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _same_map(this: Gd<Self>) -> bool {
        same(&this.upcast())
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn _register_toys(this: Gd<Self>) {
        register_toys(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _release_toys(this: Gd<Self>) {
        release(&this.upcast());
    }
    #[func(gd_self)]
    fn _toy_entity(this: Gd<Self>, toy: Option<Obj>, parent: Obj, net_id: i64) -> Option<Obj> {
        build(&this.upcast(), toy, parent, net_id)
    }
    #[func(gd_self)]
    fn _apply_toys(this: Gd<Self>, told: VarDictionary) {
        apply_toys(&mut this.upcast(), told);
    }
    #[func(gd_self)]
    fn _pair_pending_toys(this: Gd<Self>) {
        pair(&this.upcast());
    }
    #[func(gd_self)]
    fn _unpair_toys(this: Gd<Self>) {
        let list = this.upcast::<Object>().get("_toy_nets");
        for i in 0..len(&list) {
            if let Ok(mut net) = at(&list, i).try_to::<Obj>() {
                net.set("toy", &Variant::nil());
            }
        }
    }
    #[func(gd_self)]
    fn toy_count(this: Gd<Self>) -> i64 {
        let bridge = this.upcast::<Object>();
        let server = obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server"));
        let rows = bridge.get("_toy_nets");
        (0..len(&rows))
            .filter(|&i| {
                at(&rows, i)
                    .try_to::<Obj>()
                    .is_ok_and(|v| server || obj(&v, "toy").is_some())
            })
            .count() as i64
    }
    #[func(gd_self)]
    fn _watch_panes(this: Gd<Self>) {
        watch_panes(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _pane_map_changed(this: Gd<Self>, _map: Variant) {
        add(&mut this.upcast(), "_panes_epoch", 1);
    }
    #[func(gd_self)]
    fn _pane_quiet(this: Gd<Self>, mut pane: Obj) {
        if tree(&this.upcast())
            .is_some_and(|tree| tree.get_first_node_in_group("fc_break_fx").is_some())
        {
            pane.set("shard_count", &0.to_variant());
        }
    }
    #[func(gd_self)]
    fn _pane_fx(this: Gd<Self>, pane: Obj, at: Vector3) {
        burst(&this.upcast(), pane.get("kind").stringify(), at);
    }
    #[func(gd_self)]
    fn _burst_at(this: Gd<Self>, material: GString, at: Vector3) {
        burst(&this.upcast(), material, at);
    }
    #[func(gd_self)]
    fn _apply_pane_broken(this: Gd<Self>, reader: Gd<GSSimNetReader>) {
        broken_stock(&mut this.upcast(), reader, true);
    }
    #[func(gd_self)]
    fn _apply_prop_broken(this: Gd<Self>, reader: Gd<GSSimNetReader>) {
        broken_stock(&mut this.upcast(), reader, false);
    }
    #[func(gd_self)]
    fn _on_pane_broken(this: Gd<Self>, at: Vector3, _by: StringName, pane: Obj) {
        let mut bridge = this.upcast();
        fx(&mut bridge, &pane, at);
        event(
            &mut bridge,
            0,
            27,
            Wire::write_taken(whole(&pane, "model"), 0),
        );
    }
    #[func(gd_self)]
    fn _on_prop_broke(this: Gd<Self>, material: GString, at: Vector3) {
        let mut bridge = this.upcast();
        burst(&bridge, material.clone(), at);
        event(
            &mut bridge,
            0,
            28,
            Wire::write_npc(0, StringName::from(&material), at),
        );
    }
    #[func(gd_self)]
    fn _send_event(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        event(&mut this.upcast(), peer_id, kind, body);
    }
}
