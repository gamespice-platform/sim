//! A READY may precede the seat. Once both are present, release the held schema and send the
//! initial state in the same order as the live protocol: clock, weapon ids, rules, joins, then world.
use super::{GSSimFcEventWire as Wire, dispatch::GSSimFcTransportNode};
use crate::fatal_contact::{receive::GSSimFcReceive, send::event};
use crate::fc_tick::bridge::{self, GSSimFcBridge};
use crate::game_frame::{num, obj};
use crate::net_bits::stream::write_text;
use crate::net_glue::{at, flag, int, len, prop, whole};
use crate::stock::Stock;
use godot::classes::{Json, Node};
use godot::prelude::*;
use gs_sim_snapshot::Writer;

type Obj = Gd<Object>;
static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &[
        "mark_ready",
        "session_for_peer",
        "send_signon",
        "send_hello",
        "join_payload",
        "holds_unready",
        "_heard",
        "_send_match_state",
        "_send_ctf",
        "_send_teams",
        "_send_scores",
        "_jail_body",
        "_send_weapon_drops_signon",
        "_send_knives_signon",
        "_send_panes_signon",
        "_send_monsters_signon",
        "_weapon_drop_body",
    ],
);
static MANAGER: Stock = Stock::new("gs_net_manager.gd", &["announce_schema"]);
fn get(table: &Variant, id: i64) -> Variant {
    table.call("get", &[id.to_variant()])
}
fn has(table: &Variant, id: i64) -> bool {
    table.call("has", &[id.to_variant()]).booleanize()
}
fn server(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "net").filter(|net| flag(net, "is_server"))
}
fn session_stock(bridge: &Obj, peer: i64) -> i64 {
    int(&get(&bridge.get("_players_by_peer"), peer))
}
pub(crate) fn session(bridge: &mut Obj, peer: i64) -> i64 {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 2 != 0 {
        return int(&bridge.call("session_for_peer", &[peer.to_variant()]));
    }
    session_stock(bridge, peer)
}
fn holds(bridge: &Obj) -> bool {
    obj(bridge, "link").is_some_and(|link| !link.get("loopback").call("is_valid", &[]).booleanize())
}
pub(crate) fn ready(bridge: &mut Obj, peer: i64) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("mark_ready", &[peer.to_variant()]);
    } else {
        mark(bridge, peer);
    }
}
fn mark(bridge: &mut Obj, peer: i64) {
    let Some(mut net) = server(bridge) else {
        return;
    };
    let ready = bridge.get("_ready_peers");
    if has(&ready, peer) {
        return;
    }
    let pair = vslice![peer, true];
    if !has(&bridge.get("_players_by_peer"), peer) {
        bridge.get("_ready_unseated").call("set", pair);
        return;
    }
    ready.call("set", pair);
    let hooks = BRIDGE.own(bridge);
    if hooks & 64 != 0 {
        bridge.call("_heard", &[peer.to_variant()]);
    } else if let Ok(receiver) = bridge.get("_receive_native").try_to::<Gd<GSSimFcReceive>>() {
        receiver.bind().heard(bridge.clone(), peer);
    }
    let pending = if hooks & 32 != 0 {
        bridge.call("holds_unready", &[]).booleanize()
    } else {
        holds(bridge)
    };
    if pending {
        if MANAGER.own(&net) != 0 {
            net.call("announce_schema", &[peer.to_variant()]);
        } else {
            crate::gs_net::peers::announce(&net, peer);
        }
    }
    if hooks & 4 != 0 {
        bridge.call("send_signon", &[peer.to_variant()]);
    } else {
        signon(bridge, peer);
    }
    if let Ok(callback) = bridge.get("peer_ready_fn").try_to::<Callable>()
        && callback.is_valid()
    {
        callback.call(&[peer.to_variant()]);
    }
}
fn hello(bridge: &mut Obj, peer: i64) {
    let Some(net) = server(bridge) else { return };
    let (Some(config), Some(clock), Some(game)) =
        (obj(&net, "config"), obj(&net, "clock"), obj(bridge, "game"))
    else {
        return;
    };
    let map = obj(&game, "map").map_or_else(GString::new, |m| m.get("display_name").to());
    let body = Wire::write_hello(
        whole(&config, "tick_rate"),
        session(bridge, peer),
        peer,
        whole(&clock, "tick"),
        map,
        whole(&game, "score_limit"),
        num(&game, "time_limit_sec"),
        whole(&config, "snapshot_rate"),
    );
    event(bridge, peer, 0, body);
}
pub(super) fn join(bridge: &Obj, id: i64) -> PackedByteArray {
    let Ok(behaviour) = get(&bridge.get("_behaviours"), id).try_to::<Obj>() else {
        return PackedByteArray::new();
    };
    let (Some(identity), Some(player)) = (obj(&behaviour, "identity"), obj(&behaviour, "player"))
    else {
        return PackedByteArray::new();
    };
    let mut w = Writer::new();
    w.write_varint(whole(&identity, "net_id"));
    w.write_varint(whole(&identity, "owner_peer_id"));
    w.write_varint(id);
    write_text(
        &mut w,
        &player.get("display_name").stringify().to_string(),
        64,
    );
    let avatar = obj(&player, "avatar").map_or_else(GString::new, |mut avatar| {
        Json::stringify(&avatar.call("to_dict", &[]))
    });
    write_text(&mut w, &avatar.to_string(), 1024);
    PackedByteArray::from(w.bytes)
}
fn jail(bridge: &Obj) -> PackedByteArray {
    let Some(jail) = obj(bridge, "game")
        .and_then(|game| obj(&game, "map"))
        .and_then(|map| obj(&map, "jail"))
    else {
        return PackedByteArray::new();
    };
    Wire::write_jail(
        flag(&jail, "enabled"),
        whole(&jail, "open_ticks"),
        whole(&jail, "cooldown_ticks"),
        whole(&jail, "opened_at"),
    )
}
fn rules(bridge: &mut Obj, peer: i64, game: &Obj) {
    let Some(mut roles) = obj(bridge, "_signon_roles") else {
        return;
    };
    #[cfg(feature = "weapon")]
    {
        let ids = roles.call("wire_ids", &[]);
        let packs = roles.get("packs").to::<PackedStringArray>();
        let body = super::knife_wire::packs(&packs, &ids);
        event(bridge, peer, 31, body);
    }
    let rules = game.get("movement_rules").call("duplicate", &[]);
    roles.call("ensure", &[]);
    if let Some(mut set) = obj(&roles, "WeaponSet") {
        let extra = set.call("rules", &[roles.get("applied")]);
        rules.call("merge", &[extra]);
    }
    if !rules.call("is_empty", &[]).booleanize() {
        event(bridge, peer, 11, Wire::write_rules(rules.to()));
    }
}
fn scoreboard(bridge: &mut Obj, peer: i64, hooks: u32) {
    if hooks & 128 != 0 {
        bridge.call("_send_match_state", &[peer.to_variant()]);
    } else {
        bridge::match_state(bridge, peer);
    }
    let tick = whole(bridge, "_tick");
    let native = bridge
        .get("_bridge_native")
        .try_to::<Gd<GSSimFcBridge>>()
        .ok();
    for (index, name) in ["_send_ctf", "_send_teams", "_send_scores"]
        .into_iter()
        .enumerate()
    {
        if hooks & (256 << index) != 0 {
            bridge.call(name, vslice![peer, tick, true]);
        } else if let Some(native) = native.as_ref() {
            let native = native.bind();
            match index {
                0 => native.send_ctf(bridge.clone(), peer, tick, true),
                1 => native.send_teams(bridge.clone(), peer, tick, true),
                _ => native.send_scores(bridge.clone(), peer, tick, true),
            }
        }
    }
}
fn pickups(bridge: &mut Obj, peer: i64, game: &Obj) {
    let Some(mut drops) = obj(game, "drops") else {
        return;
    };
    let rows = drops.call("packs_out", &[]);
    for i in 0..len(&rows) {
        let row = at(&rows, i);
        let point = prop(&row, "at").to::<Vector3>();
        let body = Wire::write_drop(
            int(&prop(&row, "id")),
            int(&prop(&row, "kind")),
            int(&prop(&row, "value")),
            point,
            point,
        );
        event(bridge, peer, 12, body);
    }
}
fn weapons(bridge: &mut Obj, peer: i64) {
    let Some(mut layer) = obj(bridge, "game").and_then(|game| obj(&game, "weapon_drops")) else {
        return;
    };
    static DROPS: Stock = Stock::new("gs_weapon_drops.gd", &["snapshot"]);
    #[cfg(feature = "weapon")]
    let rows = if DROPS.extends(&layer) && DROPS.own(&layer) == 0 {
        crate::weapon_ticks::mirror::snapshot(&mut layer).to_variant()
    } else {
        layer.call("snapshot", &[])
    };
    #[cfg(not(feature = "weapon"))]
    let rows = layer.call("snapshot", &[]);
    let custom = BRIDGE.own(bridge) & 65536 != 0;
    for i in 0..len(&rows) {
        let row = at(&rows, i);
        let id = int(&prop(&row, "id"));
        let state = prop(&row, "state").to::<VarDictionary>();
        let at = prop(&row, "at").to::<Transform3D>();
        let life = prop(&row, "life").to::<f64>();
        let rest = prop(&row, "rest").booleanize();
        let team = int(&prop(&row, "team"));
        let body = if custom {
            bridge
                .call(
                    "_weapon_drop_body",
                    vslice![id, state, at, Vector3::ZERO, life, rest, team],
                )
                .to()
        } else {
            super::dispatch::weapons::pack(bridge, id, &state, at, Vector3::ZERO, life, rest, team)
        };
        event(bridge, peer, 23, body);
    }
}
fn knives(bridge: &mut Obj, peer: i64) {
    if let Some(mut vehicles) = obj(bridge, "_vehicle_net") {
        vehicles.call("signon", &[peer.to_variant()]);
    }
    let Some(mut layer) = obj(bridge, "game").and_then(|game| obj(&game, "knives")) else {
        return;
    };
    #[cfg(feature = "weapon")]
    let rows = crate::knives::mirror::entries(&mut layer).to_variant();
    #[cfg(not(feature = "weapon"))]
    let rows = layer.call("entries", &[]);
    for i in 0..len(&rows) {
        let row = at(&rows, i);
        let phase = int(&prop(&row, "phase"));
        let motion = prop(&row, if phase == 0 { "velocity" } else { "facing" });
        #[cfg(feature = "weapon")]
        let body = super::knife_wire::body(
            bridge,
            int(&prop(&row, "id")),
            int(&prop(&row, "owner")),
            phase,
            int(&prop(&row, "victim")),
            prop(&row, "at").to(),
            motion.to(),
        );
        #[cfg(not(feature = "weapon"))]
        let body = bridge
            .call(
                "_knife_body",
                vslice![
                    prop(&row, "id"),
                    prop(&row, "owner"),
                    phase,
                    prop(&row, "victim"),
                    prop(&row, "at"),
                    motion
                ],
            )
            .to();
        event(bridge, peer, 31, body);
    }
}
fn panes(bridge: &mut Obj, peer: i64) {
    let Ok(node) = bridge.clone().try_cast::<Node>() else {
        return;
    };
    let Some(tree) = node.get_tree_or_null() else {
        return;
    };
    for mut pane in tree.get_nodes_in_group("gs_map_glass").iter_shared() {
        if pane.call("is_broken", &[]).booleanize() {
            event(
                bridge,
                peer,
                27,
                Wire::write_taken(whole(&pane.upcast(), "model"), 0),
            );
        }
    }
}
fn monsters(bridge: &mut Obj, peer: i64) {
    let nets = bridge.get("_monster_nets");
    let ids = nets.call("keys", &[]);
    for i in 0..len(&ids) {
        let Ok(net) = nets.call("get", &[at(&ids, i)]).try_to::<Obj>() else {
            continue;
        };
        let (Some(identity), Some(mut npc)) = (obj(&net, "identity"), obj(&net, "npc")) else {
            continue;
        };
        if npc.call("is_alive", &[]).booleanize()
            && let Some(def) = obj(&npc, "def")
        {
            let body = Wire::write_npc(
                whole(&identity, "net_id"),
                def.get("id").to(),
                npc.call("position", &[]).to(),
            );
            event(bridge, peer, 8, body);
        }
    }
}
fn signon(bridge: &mut Obj, peer: i64) {
    if server(bridge).is_none() {
        return;
    }
    let hooks = BRIDGE.own(bridge);
    if hooks & 8 != 0 {
        bridge.call("send_hello", &[peer.to_variant()]);
    } else {
        hello(bridge, peer);
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    rules(bridge, peer, &game);
    let ids = bridge.get("_behaviours").call("keys", &[]);
    for i in 0..len(&ids) {
        let id = int(&at(&ids, i));
        let bytes = if hooks & 16 != 0 {
            bridge.call("join_payload", &[id.to_variant()]).to()
        } else {
            join(bridge, id)
        };
        event(bridge, peer, 1, bytes);
    }
    scoreboard(bridge, peer, hooks);
    pickups(bridge, peer, &game);
    for (bit, name, send) in [
        (
            4096,
            "_send_weapon_drops_signon",
            weapons as fn(&mut Obj, i64),
        ),
        (8192, "_send_knives_signon", knives),
        (16384, "_send_panes_signon", panes),
    ] {
        if hooks & bit != 0 {
            bridge.call(name, &[peer.to_variant()]);
        } else {
            send(bridge, peer);
        }
    }
    if let Some(mut map) = obj(&game, "map_io") {
        map.call("add_peer", &[peer.to_variant()]);
    }
    if let Some(mut props) = obj(bridge, "_props_net") {
        super::world_wire::add_peer(&mut props, peer);
    }
    if obj(&game, "map")
        .and_then(|map| obj(&map, "jail"))
        .is_some()
    {
        let bytes = if hooks & 2048 != 0 {
            bridge.call("_jail_body", &[]).to()
        } else {
            jail(bridge)
        };
        event(bridge, peer, 17, bytes);
    }
    let toys = bridge.get("_toys_body").to::<PackedByteArray>();
    if !toys.is_empty() {
        event(bridge, peer, 16, toys);
    }
    if hooks & 32768 != 0 {
        bridge.call("_send_monsters_signon", &[peer.to_variant()]);
    } else {
        monsters(bridge, peer);
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn mark_ready(this: Gd<Self>, peer_id: i64) {
        mark(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn holds_unready(this: Gd<Self>) -> bool {
        holds(&this.upcast())
    }
    #[func(gd_self)]
    fn session_for_peer(this: Gd<Self>, peer_id: i64) -> i64 {
        session_stock(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn peer_for_session(this: Gd<Self>, session_id: i64) -> i64 {
        let peers = this.upcast::<Object>().get("_players_by_peer");
        let ids = peers.call("keys", &[]);
        for i in 0..len(&ids) {
            let peer = int(&at(&ids, i));
            if int(&get(&peers, peer)) == session_id {
                return peer;
            }
        }
        0
    }
    #[func(gd_self)]
    fn send_signon(this: Gd<Self>, peer_id: i64) {
        signon(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn send_hello(this: Gd<Self>, peer_id: i64) {
        hello(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn join_payload(this: Gd<Self>, session_id: i64) -> PackedByteArray {
        join(&this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _jail_body(this: Gd<Self>) -> PackedByteArray {
        jail(&this.upcast())
    }
    #[func(gd_self)]
    fn _send_weapon_drops_signon(this: Gd<Self>, peer_id: i64) {
        weapons(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _send_knives_signon(this: Gd<Self>, peer_id: i64) {
        knives(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _send_panes_signon(this: Gd<Self>, peer_id: i64) {
        panes(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _send_monsters_signon(this: Gd<Self>, peer_id: i64) {
        monsters(&mut this.upcast(), peer_id);
    }
}
