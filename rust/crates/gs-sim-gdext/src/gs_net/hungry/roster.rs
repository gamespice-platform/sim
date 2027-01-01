//! The roster and its optional avatar and loadout sections arrive on the reliable channel.
use super::{GSSimHungryNet, Obj, broadcast, dress, flag, lookup, monster, obj, whole, wires};
use crate::{
    gs_net::{moderation, peers},
    net_bits::stream::{GSSimNetReader, write_text},
    stock::Stock,
};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
static SERVER: Stock = Stock::new(
    "hungry_net_bridge_server.gd",
    &[
        "_join_body",
        "_announce",
        "_apply_avatar",
        "_send_full_field",
    ],
);
static CLIENT: Stock = Stock::new("hungry_net_bridge_client.gd", &["_ensure_monster"]);
static NET: Stock = Stock::new("gs_net_manager.gd", &["peers", "remove_peer"]);
fn table(bridge: &Obj, key: &str) -> VarDictionary {
    bridge.get(key).to()
}
fn ask(bridge: &Obj, kind: i64, writer: Writer) {
    let Some(mut net) = obj(bridge, "net").filter(|n| !flag(n, "is_server")) else {
        return;
    };
    if let Some(mut factory) = obj(bridge, "HungryRequest") {
        crate::net_packets::send_body(
            &mut net,
            &mut factory,
            "hungry.request",
            0,
            kind,
            &PackedByteArray::from(writer.bytes),
            4,
        );
    }
}
pub(super) fn body(bridge: &mut Obj, monster: &Obj) -> PackedByteArray {
    if SERVER.own(bridge) & 1 != 0 {
        return bridge.call("_join_body", vslice![*monster]).to();
    }
    let id = whole(monster, "id");
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(lookup(bridge, "_peer_of_player", id));
    write_text(
        &mut w,
        &monster.get("display_name").stringify().to_string(),
        32,
    );
    let avatar = obj(monster, "avatar").zip(obj(bridge, "avatar_schema"));
    w.write_bits(i64::from(avatar.is_some()), 1);
    if let Some((avatar, schema)) = avatar {
        dress::write_avatar(&mut w, &schema, &avatar);
    }
    let loadout = obj(monster, "loadout");
    w.write_bits(i64::from(loadout.is_some()), 1);
    if let Some(loadout) = loadout {
        dress::write_loadout(&mut w, &loadout);
    }
    PackedByteArray::from(w.bytes)
}
fn announce(bridge: &mut Obj, monster: &Obj) {
    if SERVER.own(bridge) & 2 != 0 {
        bridge.call("_announce", vslice![*monster]);
        return;
    }
    let body = body(bridge, monster);
    broadcast(bridge, 1, &body);
}
pub(super) fn ensure(bridge: &mut Obj, world: &mut Obj, id: i64, mut name: GString) -> Option<Obj> {
    if CLIENT.own(bridge) != 0 {
        return bridge
            .call("_ensure_monster", vslice![id, name])
            .try_to()
            .ok();
    }
    if id <= 0 {
        return None;
    }
    if let Some(monster) = monster(world, id) {
        return Some(monster);
    }
    if name.is_empty() {
        name = GString::from(format!("Player {id}").as_str())
    }
    let added = super::pieces::add(world, id, name)?;
    if !flag(&added, "ok") {
        return None;
    }
    obj(&added, "_value")
}
pub(super) fn joined(bridge: &mut Obj, world: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    r.read_varint();
    let name = PackedByteArray::from(r.read_bytes(32)).get_string_from_utf8();
    let avatar = if r.read_bits(1) != 0 {
        dress::read_avatar(bridge, r)
    } else {
        None
    };
    let loadout = if r.read_bits(1) != 0 {
        dress::read_loadout(bridge, r)
    } else {
        None
    };
    if r.exhausted {
        return;
    }
    let Some(mut monster) = ensure(bridge, world, id, name.clone()) else {
        return;
    };
    monster.set("display_name", &name.to_variant());
    if let Some(avatar) = avatar {
        monster.set("avatar", &avatar.to_variant());
    }
    if let Some(loadout) = loadout {
        dress::wear(&mut monster, loadout);
    }
    bridge.emit_signal("roster_changed", vslice![id]);
}
pub(super) fn avatar(bridge: &mut Obj, id: i64, r: &mut Reader) {
    if SERVER.own(bridge) & 4 != 0 {
        let reader = wires::as_reader(bridge, r.bytes);
        bridge.call("_apply_avatar", vslice![id, reader]);
        return;
    }
    let Some(mut monster) = obj(bridge, "world").and_then(|world| monster(&world, id)) else {
        return;
    };
    let Some(avatar) = dress::read_avatar(bridge, r) else {
        return;
    };
    let Some(mut schema) = obj(bridge, "avatar_schema") else {
        return;
    };
    let Some(mut entitlements) = obj(bridge, "_entitlements_type") else {
        return;
    };
    let owns = entitlements.call("everything", &[]);
    let conformed = schema.call("conform", vslice![avatar, owns]);
    if !conformed
        .try_to::<Obj>()
        .is_ok_and(|result| flag(&result, "ok"))
    {
        return;
    }
    monster.set("avatar", &avatar.to_variant());
    announce(bridge, &monster);
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn add(bridge: &mut Obj, peer: i64, id: i64, name: GString, avatar: Option<Obj>) -> Option<Obj> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return moderation::fail("forbidden", "Only the server adds players.", "");
    }
    let mut world = obj(bridge, "world")?;
    let added = super::pieces::add(&mut world, id, name)?;
    if !flag(&added, "ok") {
        return Some(added);
    }
    let mut monster = obj(&added, "_value")?;
    if let Some(avatar) = avatar {
        monster.set("avatar", &avatar.to_variant());
    }
    if peer > 0 {
        table(bridge, "_player_of_peer").set(peer, id);
        table(bridge, "_peer_of_player").set(id, peer);
    }
    announce(bridge, &monster);
    super::pieces::spawn(&mut world, id, Vector2::INF);
    bridge.emit_signal("roster_changed", vslice![id]);
    if peer > 0 && table(bridge, "_ready_unseated").remove(peer).is_some() {
        wires::admit(bridge, peer, id);
    }
    moderation::success(monster.to_variant())
}
fn remove(bridge: &mut Obj, peer: i64) {
    table(bridge, "_ready_unseated").remove(peer);
    let Some(id) = table(bridge, "_player_of_peer")
        .remove(peer)
        .map(|v| v.to::<i64>())
    else {
        return;
    };
    table(bridge, "_peer_of_player").remove(id);
    table(bridge, "_ready_peers").remove(peer);
    table(bridge, "_commands").remove(id);
    if let Some(mut world) = obj(bridge, "world") {
        super::pieces::remove(&mut world, id);
    }
    if let Some(mut net) = obj(bridge, "net") {
        let hooks = NET.own(&net);
        let known = if hooks & 1 != 0 {
            net.call("peers", &[])
        } else {
            net.get("_peers")
        };
        if known.call("has", vslice![peer]).booleanize() {
            if hooks & 2 != 0 {
                net.call("remove_peer", vslice![peer]);
            } else {
                peers::remove(&net, peer);
            }
        }
        if let Some(mut interest) = obj(&net, "interest") {
            interest.call("forget_peer", vslice![peer]);
        }
    }
    let mut w = Writer::new();
    w.write_varint(id);
    broadcast(bridge, 2, &PackedByteArray::from(w.bytes));
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn reset(bridge: &mut Obj) {
    let peers = table(bridge, "_ready_peers").keys_array();
    for peer in peers.iter_shared() {
        let peer = peer.to::<i64>();
        if SERVER.own(bridge) & 8 != 0 {
            bridge.call("_send_full_field", vslice![peer]);
        } else {
            wires::full_field(bridge, peer);
        }
    }
    if let Some(field) = obj(bridge, "world").and_then(|world| obj(&world, "field")) {
        for key in ["_added", "_removed"] {
            table(&field, key).clear();
        }
    }
    bridge.set("_field_dirty", &false.to_variant());
}
#[godot_api(secondary)]
impl GSSimHungryNet {
    #[func(gd_self)]
    fn add_player(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        display_name: GString,
        #[opt(default=crate::any_dict::Opt(None::<Obj>))] avatar: crate::any_dict::Opt<Option<Obj>>,
    ) -> Option<Obj> {
        add(
            &mut this.upcast(),
            peer_id,
            session_id,
            display_name,
            avatar.0,
        )
    }
    #[func(gd_self)]
    fn remove_peer(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "remove_peer");
        remove(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _join_body(this: Gd<Self>, monster: Obj) -> PackedByteArray {
        let _entered = crate::stock::entered(&this, "_join_body");
        body(&mut this.upcast(), &monster)
    }
    #[func(gd_self)]
    fn _announce(this: Gd<Self>, monster: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "_announce");
        if let Some(monster) = monster {
            announce(&mut this.upcast(), &monster)
        }
    }
    #[func(gd_self)]
    fn _ensure_monster(this: Gd<Self>, player_id: i64, display_name: GString) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_ensure_monster");
        let mut bridge = this.upcast();
        let mut world = obj(&bridge, "world")?;
        ensure(&mut bridge, &mut world, player_id, display_name)
    }
    #[func(gd_self)]
    fn _apply_join(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast();
        if let Some(mut world) = obj(&bridge, "world") {
            reader
                .bind_mut()
                .cursor(|r| joined(&mut bridge, &mut world, r));
        }
    }
    #[func(gd_self)]
    fn _apply_avatar(this: Gd<Self>, player_id: i64, mut reader: Gd<GSSimNetReader>) {
        let _entered = crate::stock::entered(&this, "_apply_avatar");
        reader
            .bind_mut()
            .cursor(|r| avatar(&mut this.upcast(), player_id, r));
    }
    #[func(gd_self)]
    fn _read_loadout(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) -> Option<Obj> {
        reader
            .bind_mut()
            .cursor(|r| dress::read_loadout(&this.upcast(), r))
    }
    #[func(gd_self)]
    fn _accept_loadout(this: Gd<Self>, mut monster: Obj, loadout: Obj) {
        let mut bridge = this.upcast();
        dress::wear(&mut monster, loadout);
        announce(&mut bridge, &monster);
        bridge.emit_signal("roster_changed", vslice![whole(&monster, "id")]);
    }
    #[func(gd_self)]
    fn _on_field_changed(this: Gd<Self>) {
        this.upcast::<Object>()
            .set("_field_dirty", &true.to_variant())
    }
    #[func(gd_self)]
    fn _on_match_state_changed(this: Gd<Self>, _from: i64, to: i64) {
        if to == 3 {
            reset(&mut this.upcast())
        }
    }
    #[func(gd_self)]
    fn ask_for_world(this: Gd<Self>) {
        ask(&this.upcast(), 0, Writer::new())
    }
    #[func(gd_self)]
    fn publish_avatar(this: Gd<Self>, avatar: Option<Obj>) {
        let bridge = this.upcast();
        let Some((avatar, schema)) = avatar.zip(obj(&bridge, "avatar_schema")) else {
            return;
        };
        let mut writer = Writer::new();
        dress::write_avatar(&mut writer, &schema, &avatar);
        ask(&bridge, 1, writer);
    }
    #[func(gd_self)]
    fn publish_loadout(this: Gd<Self>, loadout: Option<Obj>) {
        let Some(loadout) = loadout else { return };
        let mut writer = Writer::new();
        dress::write_loadout(&mut writer, &loadout);
        ask(&this.upcast(), 2, writer);
    }
    #[func(gd_self)]
    fn say(this: Gd<Self>, channel_id: StringName, text: GString) {
        if text.to_string().trim().is_empty() {
            return;
        }
        let mut writer = Writer::new();
        write_text(&mut writer, &channel_id.to_string(), 24);
        write_text(&mut writer, &text.to_string(), 160);
        ask(&this.upcast(), 3, writer);
    }
    #[func(gd_self)]
    fn vote(this: Gd<Self>, token: GString) {
        if token.to_string().trim().is_empty() {
            return;
        }
        let mut writer = Writer::new();
        write_text(&mut writer, &token.to_string(), 40);
        ask(&this.upcast(), 4, writer);
    }
    #[func(gd_self)]
    fn player_of_peer(this: Gd<Self>, peer_id: i64) -> i64 {
        for (_, row) in table(&this.upcast(), "_behaviours").iter_shared() {
            let Ok(behaviour) = row.try_to::<Obj>() else {
                continue;
            };
            if obj(&behaviour, "identity").is_some_and(|i| whole(&i, "owner_peer_id") == peer_id)
                && let Some(piece) = obj(&behaviour, "piece")
            {
                return whole(&piece, "owner_id");
            }
        }
        0
    }
    #[func(gd_self)]
    fn mass_rules(this: Gd<Self>) -> Option<Obj> {
        obj(&this.upcast(), "world")
            .and_then(|world| obj(&world, "tunables"))
            .and_then(|t| obj(&t, "mass_rules"))
    }
    #[func(gd_self)]
    fn match_behaviour(this: Gd<Self>) -> Option<Obj> {
        obj(&this.upcast(), "_match_behaviour")
    }
    #[func(gd_self)]
    fn monster_for_peer(this: Gd<Self>, peer_id: i64) -> Option<Obj> {
        let bridge = this.upcast();
        let id = table(&bridge, "_player_of_peer").get(peer_id)?.to::<i64>();
        monster(&obj(&bridge, "world")?, id)
    }
    #[func(gd_self)]
    fn ready_peers(this: Gd<Self>) -> PackedInt32Array {
        let mut peers = PackedInt32Array::new();
        for (key, _) in table(&this.upcast(), "_ready_peers").iter_shared() {
            peers.push(key.to::<i64>() as i32);
        }
        peers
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
    fn behaviour_for(this: Gd<Self>, piece_id: i64) -> Option<Obj> {
        table(&this.upcast(), "_behaviours")
            .get(piece_id)?
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn piece_count(this: Gd<Self>) -> i64 {
        table(&this.upcast(), "_behaviours").len() as i64
    }
}
