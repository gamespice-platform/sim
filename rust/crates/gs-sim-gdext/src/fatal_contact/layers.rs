//! Rewire only layers that changed. Signals are connected to the bridge once and carry the
//! same argument order as the stock native packet handlers.
use super::{dispatch::GSSimFcTransportNode, seats, world_wire};
use crate::game_frame::obj;
use crate::net_glue::{at, flag, int, len, whole};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
const NAMES: [&str; 8] = [
    "_watch_horde",
    "_watch_projectiles",
    "_watch_drops",
    "_watch_weapon_drops",
    "_watch_knives",
    "_watch_panes",
    "_watch_map_io",
    "_watch_bullets",
];
static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &[
        "on_layers_changed",
        "_watch_horde",
        "_watch_projectiles",
        "_watch_drops",
        "_watch_weapon_drops",
        "_watch_knives",
        "_watch_panes",
        "_watch_map_io",
        "_watch_bullets",
        "_live_map_io",
    ],
);
fn server(bridge: &Obj) -> Option<Obj> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return None;
    }
    obj(bridge, "game")
}
fn connect(bridge: &Obj, layer: &mut Obj, signal: &str, method: &str) {
    let callback = Callable::from_object_method(bridge, method);
    if !layer.is_connected(signal, &callback) {
        layer.connect(signal, &callback);
    }
}
fn follow(bridge: &mut Obj, game: &Obj, name: &str, key: &str) -> Option<Obj> {
    let layer = obj(game, name);
    if layer.to_variant() == bridge.get(key) {
        return None;
    }
    bridge.set(key, &layer.to_variant());
    layer
}
fn projectiles(bridge: &mut Obj) {
    let Some(mut game) = server(bridge) else {
        return;
    };
    connect(bridge, &mut game, "grenade_effect", "_on_grenade_effect");
    if let Some(mut layer) = follow(bridge, &game, "projectiles", "_watched_projectiles") {
        connect(bridge, &mut layer, "launched", "_on_launched");
        if let Some(mut gadgets) = obj(&layer, "gadgets") {
            connect(bridge, &mut gadgets, "said", "_on_more");
        }
    }
}
fn drops(bridge: &mut Obj) {
    let Some(game) = server(bridge) else { return };
    if let Some(mut layer) = follow(bridge, &game, "drops", "_watched_drops") {
        connect(bridge, &mut layer, "dropped", "_on_dropped");
        connect(bridge, &mut layer, "taken", "_on_taken");
    }
}
fn weapons(bridge: &mut Obj) {
    let Some(game) = server(bridge) else { return };
    if let Some(mut layer) = follow(bridge, &game, "weapon_drops", "_watched_weapon_drops") {
        for (name, method) in [
            ("dropped", "_on_weapon_dropped"),
            ("settled", "_on_weapon_settled"),
            ("removed", "_on_weapon_gone"),
            ("pushed", "_on_weapon_pushed"),
            ("ammo_changed", "_on_weapon_ammo"),
        ] {
            connect(bridge, &mut layer, name, method);
        }
    }
}
fn knives(bridge: &mut Obj) {
    let Some(mut game) = server(bridge) else {
        return;
    };
    if !flag(bridge, "_watching_respawn_waits") {
        bridge.set("_watching_respawn_waits", &true.to_variant());
        connect(
            bridge,
            &mut game,
            "respawn_wait_started",
            "_on_respawn_wait_started",
        );
    }
    if let Some(mut layer) = follow(bridge, &game, "knives", "_watched_knives") {
        connect(bridge, &mut layer, "changed", "_on_knife_changed");
    }
}
fn map_io(bridge: &mut Obj) {
    let Some(game) = server(bridge) else { return };
    let map = obj(&game, "map_io");
    let old = if BRIDGE.own(bridge) & 512 != 0 {
        bridge.call("_live_map_io", &[])
    } else {
        obj(bridge, "_watched_map_io").to_variant()
    };
    let rate = whole(&game, "tick_rate");
    if map.to_variant() == old && rate == whole(bridge, "_map_state_rate") {
        return;
    }
    bridge.set("_map_state_rate", &rate.to_variant());
    bridge.set("_watched_map_io", &map.to_variant());
    let Some(mut map) = map else { return };
    if let Some(mut transport) = obj(&map, "transport") {
        transport.set(
            "raw_send",
            &Callable::from_object_method(bridge, "_send_map_state").to_variant(),
        );
    }
    let Some(mut world) = obj(&map, "world") else {
        return;
    };
    let peers = bridge.get("_ready_peers").call("keys", &[]);
    for i in 0..len(&peers) {
        let peer = at(&peers, i);
        world.call("remove_peer", std::slice::from_ref(&peer));
        map.call("add_peer", &[peer]);
    }
}
fn bullets(bridge: &mut Obj) {
    let Some(game) = server(bridge) else { return };
    if let Some(mut layer) = follow(bridge, &game, "bullet_bridge", "_watched_bullets") {
        connect(bridge, &mut layer, "bullet_spawned", "_on_bullet_spawned");
        if let Some(mut bullets) = obj(&layer, "bullets") {
            connect(bridge, &mut bullets, "hit", "_on_bullet_hit");
            connect(bridge, &mut bullets, "expired", "_on_bullet_ended");
        }
    }
}
fn watch(bridge: &mut Obj) {
    let hooks = BRIDGE.own(bridge);
    let actions: [fn(&mut Obj); 8] = [
        seats::watch,
        projectiles,
        drops,
        weapons,
        knives,
        world_wire::watch_panes,
        map_io,
        bullets,
    ];
    for (index, action) in actions.into_iter().enumerate() {
        if hooks & (2 << index) != 0 {
            bridge.call(NAMES[index], &[]);
        } else {
            action(bridge);
        }
    }
}
pub(crate) fn changed(bridge: &mut Obj) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("on_layers_changed", &[]);
    } else {
        watch(bridge);
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn on_layers_changed(this: Gd<Self>) {
        watch(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _watch_projectiles(this: Gd<Self>) {
        projectiles(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _watch_drops(this: Gd<Self>) {
        drops(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _watch_weapon_drops(this: Gd<Self>) {
        weapons(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _watch_knives(this: Gd<Self>) {
        knives(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _watch_bullets(this: Gd<Self>) {
        bullets(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _watch_map_io(this: Gd<Self>) {
        map_io(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _live_map_io(this: Gd<Self>) -> Option<Obj> {
        obj(&this.upcast(), "_watched_map_io")
    }
    #[func(gd_self)]
    fn _on_respawn_wait_started(this: Gd<Self>, victim: i64, seconds: f64) {
        let mut w = gs_sim_snapshot::Writer::new();
        w.write_varint(2);
        w.write_varint(victim);
        w.write_varint((seconds * 1000.).round().max(0.) as i64);
        crate::fatal_contact::send::event(
            &mut this.upcast(),
            0,
            31,
            PackedByteArray::from(w.bytes),
        );
    }
}
