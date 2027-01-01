//! Roster changes also own the peer's input history, private bag, and equipped tool.
use super::{
    GSSimPlaylotNet, Obj, broadcast,
    events::{key, obj_from, peer, session},
    flag, obj, tell,
};
use crate::{
    gs_net::{
        arena_join as join,
        moderation::{fail, success},
        peers,
    },
    stock::Stock,
};
use godot::prelude::*;
use gs_sim_snapshot::Writer;
static MID: Stock = Stock::new(
    "playlot_net_bridge_mid.gd",
    &["_on_player_added", "_on_player_removed", "_drop_toy"],
);
static LINK: Stock = Stock::new("playlot_net_bridge.gd", &["remove_player"]);
static NET: Stock = Stock::new("gs_net_manager.gd", &["peers", "remove_peer"]);
fn table(bridge: &Obj, key: &str) -> VarDictionary {
    bridge.get(key).to()
}
fn joined(bridge: &mut Obj, id: i64) {
    let body = super::joins::join_body(bridge, id);
    broadcast(bridge, 1, &body);
}
fn dressed(bridge: &Obj, id: i64) -> Option<PackedInt32Array> {
    let skin = bridge.get("skin_fn").try_to::<Callable>().ok()?;
    if !skin.is_valid() {
        return None;
    }
    skin.call(vslice![id]).try_to().ok()
}
fn added(bridge: &mut Obj, name: StringName) {
    let id = session(&name);
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"))
        || table(bridge, "_behaviours").contains_key(id)
    {
        return;
    }
    let Some(mut player) = obj(bridge, "game").and_then(|g| join::player(&g, &name.to_variant()))
    else {
        return;
    };
    if let Some(skins) = dressed(bridge, id) {
        player.call("set_skins", vslice![skins]);
    }
    let Some(identity) = join::build(bridge, &player, peer(bridge, id)) else {
        return;
    };
    let Some(result) =
        join::register_body(bridge, identity, 0).and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    if !flag(&result, "ok") {
        if let Some(mut log) = obj(bridge, "_log_type") {
            log.call(
                "warn",
                vslice![
                    "pg.net",
                    "could not replicate a player",
                    vdict! {"error"=>&result.get("error").stringify()}
                ],
            );
        }
        return;
    }
    joined(bridge, id);
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn add(bridge: &mut Obj, peer_id: i64, id: i64, name: GString, record: StringName) -> Option<Obj> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return fail("forbidden", "Only the server adds players.", "");
    }
    if peer_id > 0 {
        table(bridge, "_player_of_peer").set(peer_id, id);
        table(bridge, "_peer_of_player").set(id, peer_id);
    }
    let mut game = obj(bridge, "game")?;
    let player = game.call("add_player", vslice![key(id), name, record]);
    if player.is_nil() {
        table(bridge, "_player_of_peer").remove(peer_id);
        table(bridge, "_peer_of_player").remove(id);
        return fail("state", "The game refused the player.", "");
    }
    if table(bridge, "_ready_unseated").remove(peer_id).is_some() {
        super::scene::admit(bridge, peer_id)
    }
    success(player)
}
pub(super) fn drop_toy(bridge: &mut Obj, id: i64) {
    if MID.own(bridge) & 4 != 0 {
        bridge.call("_drop_toy", vslice![id]);
        return;
    }
    if let Some(mut toy) = obj_from(bridge, "_toy_of", id) {
        toy.call("holster", &[]);
    }
    table(bridge, "_toy_of").remove(id);
}
fn leave(bridge: &mut Obj, id: i64, private_peer: Option<i64>) {
    let mut writer = Writer::new();
    writer.write_varint(id);
    let body = PackedByteArray::from(writer.bytes);
    broadcast(bridge, 2, &body);
    if let Some(peer_id) = private_peer
        && obj(bridge, "link")
            .is_some_and(|link| super::super::game_link::reachable(&link, peer_id))
    {
        tell(bridge, peer_id, 2, &body);
    }
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn removed(bridge: &mut Obj, id: i64) {
    if !table(bridge, "_behaviours").contains_key(id) {
        return;
    }
    join::release(bridge, id);
    leave(bridge, id, None);
}
fn remove(bridge: &mut Obj, id: i64) {
    if LINK.own(bridge) != 0 {
        bridge.call("remove_player", vslice![id]);
        return;
    }
    if !table(bridge, "_behaviours").contains_key(id) {
        return;
    }
    let peer_id = peer(bridge, id);
    let ready = table(bridge, "_ready_peers").remove(peer_id).is_some();
    table(bridge, "_player_of_peer").remove(peer_id);
    for field in ["_peer_of_player", "_tool_of", "held_props", "_prev_buttons"] {
        table(bridge, field).remove(id);
    }
    drop_toy(bridge, id);
    table(bridge, "_armed_of").remove(id);
    table(bridge, "_multi_pick_of").remove(id);
    join::release(bridge, id);
    if let Some(mut inventory) = obj(bridge, "inventory_net") {
        super::inventory::release(&mut inventory, peer_id, id);
    }
    if let Some(mut game) = obj(bridge, "game") {
        game.call("remove_player", vslice![key(id)]);
    }
    if peer_id > 0
        && let Some(mut net) = obj(bridge, "net")
    {
        let hooks = NET.own(&net);
        let known = if hooks & 1 == 0 {
            net.get("_peers")
        } else {
            net.call("peers", &[])
        };
        if known.call("has", vslice![peer_id]).booleanize() {
            if hooks & 2 != 0 {
                net.call("remove_peer", vslice![peer_id]);
            } else {
                peers::remove(&net, peer_id);
            }
        }
        if let Some(mut interest) = obj(&net, "interest") {
            interest.call("forget_peer", vslice![peer_id]);
        }
    }
    leave(bridge, id, ready.then_some(peer_id));
}
#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn add_player(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        display_name: GString,
        #[opt(default=&StringName::default())] record_key: StringName,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "add_player");
        add(
            &mut this.upcast(),
            peer_id,
            session_id,
            display_name,
            record_key,
        )
    }
    #[func(gd_self)]
    fn _on_player_added(this: Gd<Self>, id: StringName) {
        added(&mut this.upcast(), id)
    }
    #[func(gd_self)]
    fn _on_player_removed(this: Gd<Self>, id: StringName) {
        removed(&mut this.upcast(), session(&id))
    }
    #[func(gd_self)]
    fn remove_peer(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "remove_peer");
        let mut bridge = this.upcast();
        table(&bridge, "_ready_unseated").remove(peer_id);
        if let Some(id) = table(&bridge, "_player_of_peer").get(peer_id) {
            remove(&mut bridge, id.to());
        }
    }
    #[func(gd_self)]
    fn remove_player(this: Gd<Self>, session_id: i64) {
        let _entered = crate::stock::entered(&this, "remove_player");
        remove(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _drop_toy(this: Gd<Self>, session_id: i64) {
        let _entered = crate::stock::entered(&this, "_drop_toy");
        drop_toy(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn behaviour_for(this: Gd<Self>, session_id: i64) -> Option<Obj> {
        obj_from(&this.upcast(), "_behaviours", session_id)
    }
    #[func(gd_self)]
    fn peer_for_player(this: Gd<Self>, session_id: i64) -> i64 {
        peer(&this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn player_for_peer(this: Gd<Self>, peer_id: i64) -> i64 {
        table(&this.upcast(), "_player_of_peer")
            .get(peer_id)
            .map_or(0, |v| v.to())
    }
    #[func(gd_self)]
    fn ready_peers(this: Gd<Self>) -> PackedInt32Array {
        let mut out = PackedInt32Array::new();
        for (key, _) in table(&this.upcast(), "_ready_peers").iter_shared() {
            out.push(key.to::<i64>() as i32);
        }
        out
    }
    #[func(gd_self)]
    fn peer_is_ready(this: Gd<Self>, peer_id: i64) -> bool {
        table(&this.upcast(), "_ready_peers").contains_key(peer_id)
    }
    #[func(gd_self)]
    fn mark_not_ready(this: Gd<Self>, peer_id: i64) {
        table(&this.upcast(), "_ready_peers").remove(peer_id);
    }
    #[func(gd_self)]
    fn refresh_skins(this: Gd<Self>, session_id: i64) {
        let mut bridge = this.upcast();
        if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
            return;
        }
        let Some(mut player) =
            obj(&bridge, "game").and_then(|game| join::player(&game, &key(session_id)))
        else {
            return;
        };
        if let Some(skins) = dressed(&bridge, session_id)
            && player.get("skins") != skins.to_variant()
        {
            player.call("set_skins", vslice![skins]);
            joined(&mut bridge, session_id);
        }
    }
}
