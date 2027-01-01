//! Players and hunters enter the registry before their first state is sent.
//! Release the identity first so a removal signal cannot send a second LEAVE.
use super::{
    GSSimAirdriftNet, Obj, broadcast,
    events::{key, session},
    flag, obj, whole,
};
use crate::{
    gs_net::{
        arena_join as join,
        moderation::{fail, success},
        peers, registry,
    },
    stock::Stock,
};
use godot::classes::{Node, Node3D, PackedScene, RigidBody3D};
use godot::prelude::*;
use gs_sim_snapshot::Writer;
static WIRE: Stock = Stock::new(
    "airdrift_net_bridge_wire.gd",
    &[
        "dress",
        "_mirror_hunter",
        "_drop_hunter_mirror",
        "peer_for_player",
        "_on_player_removed",
    ],
);
static WORLD: Stock = Stock::new(
    "airdrift_net_bridge_world.gd",
    &["remove_player", "_map_forget", "_send_spectator_lists"],
);
static NET: Stock = Stock::new("gs_net_manager.gd", &["remove_peer"]);
fn make(bridge: &Obj, name: &str) -> Option<Obj> {
    obj(bridge, name)?.call("new", &[]).try_to().ok()
}
fn peer(bridge: &Obj, id: i64) -> i64 {
    if WIRE.own(bridge) & 8 != 0 {
        return bridge.clone().call("peer_for_player", vslice![id]).to();
    }
    bridge
        .get("_peer_of_player")
        .to::<VarDictionary>()
        .get(id)
        .map_or(0, |v| v.to())
}
fn announce(bridge: &mut Obj, id: i64) {
    let body = super::joins::join_body(bridge, id);
    broadcast(bridge, 1, &body);
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn leave(bridge: &mut Obj, id: i64) {
    let mut w = Writer::new();
    w.write_varint(id);
    broadcast(bridge, 2, &PackedByteArray::from(w.bytes));
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn ready(bridge: &mut Obj, peer: i64) {
    if bridge
        .get("_ready_unseated")
        .to::<VarDictionary>()
        .remove(peer)
        .is_some()
    {
        super::joins::admit(bridge, peer);
    }
}
fn add(
    bridge: &mut Obj,
    peer: i64,
    id: i64,
    name: GString,
    avatar: Option<Obj>,
    record: StringName,
) -> Option<Obj> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return fail("forbidden", "Only the server adds players.", "");
    }
    let mut game = obj(bridge, "game")?;
    let key = key(id);
    bridge.set("_adding", &true.to_variant());
    let player = game
        .call(
            "add_player",
            vslice![key, name, false, avatar, false, record],
        )
        .try_to::<Obj>()
        .ok();
    bridge.set("_adding", &false.to_variant());
    let Some(player) = player else {
        return fail("state", "The game refused the player.", "");
    };
    let identity = join::build(bridge, &player, peer)?;
    let result = join::register_body(bridge, identity, 0)?
        .try_to::<Obj>()
        .ok()?;
    if !flag(&result, "ok") {
        game.call("remove_player", vslice![key]);
        return Some(result);
    }
    if peer > 0 {
        bridge
            .get("_player_of_peer")
            .to::<VarDictionary>()
            .set(peer, id);
        bridge
            .get("_peer_of_player")
            .to::<VarDictionary>()
            .set(id, peer);
    }
    announce(bridge, id);
    ready(bridge, peer);
    success(player.to_variant())
}
fn remove(bridge: &mut Obj, id: i64) {
    if WORLD.own(bridge) & 1 != 0 {
        bridge.call("remove_player", vslice![id]);
        return;
    }
    if !bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .contains_key(id)
    {
        return;
    }
    let peer = peer(bridge, id);
    let was_ready = bridge
        .get("_ready_peers")
        .to::<VarDictionary>()
        .remove(peer)
        .is_some();
    bridge
        .get("_player_of_peer")
        .to::<VarDictionary>()
        .remove(peer);
    bridge
        .get("_peer_of_player")
        .to::<VarDictionary>()
        .remove(id);
    super::transfer::peer(bridge, peer, false);
    if let Some(mut zones) = obj(bridge, "zone_host") {
        zones.call("forget", vslice![peer]);
    }
    join::release(bridge, id);
    if let Some(mut game) = obj(bridge, "game") {
        game.call("remove_player", vslice![key(id)]);
    }
    super::watch::lists(bridge.clone(), false);
    if peer > 0
        && let Some(mut net) = obj(bridge, "net")
    {
        if was_ready {
            if NET.own(&net) != 0 {
                net.call("remove_peer", vslice![peer]);
            } else {
                peers::remove(&net, peer);
            }
        }
        if let Some(mut interest) = obj(&net, "interest") {
            interest.call("forget_peer", vslice![peer]);
        }
    }
    leave(bridge, id);
}
pub(super) fn dress(bridge: &mut Obj, id: i64, avatar: &Obj) -> bool {
    if WIRE.own(bridge) & 1 != 0 {
        return bridge.call("dress", vslice![id, *avatar]).booleanize();
    }
    let Some(game) = obj(bridge, "game") else {
        return false;
    };
    let Some(mut rig) = join::player(&game, &key(id)).and_then(|p| obj(&p, "rig")) else {
        return false;
    };
    let result = rig.call(
        "dress",
        vslice![
            *avatar,
            game.get("avatar_schema"),
            game.get("avatar_catalogue")
        ],
    );
    if !crate::net_glue::prop(&result, "ok").booleanize() {
        return false;
    }
    let body = super::joins::join_body(bridge, id);
    broadcast(bridge, 1, &body);
    true
}
pub(super) fn hunter(bridge: &mut Obj, info: &VarDictionary) {
    if WIRE.own(bridge) & 2 != 0 {
        bridge.call("_mirror_hunter", vslice![*info]);
        return;
    }
    let id = info.at("net_id").to::<i64>();
    let mut mirrors = bridge.get("_hunter_mirrors").to::<VarDictionary>();
    if mirrors.contains_key(id) || obj(bridge, "net").is_none() {
        return;
    }
    let Some(mut hunters) = obj(bridge, "AirdriftHunters") else {
        return;
    };
    let Ok(mut catalogue) = hunters.call("catalogue", &[]).try_to::<Obj>() else {
        return;
    };
    let Ok(def) = catalogue
        .call("get_npc", vslice![info.at("kind_id")])
        .try_to::<Obj>()
    else {
        return;
    };
    let path = def.get("scene_path").stringify();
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
    let mut parent = if let Some(parent) =
        obj(bridge, "_hunter_world").and_then(|o| o.try_cast::<Node3D>().ok())
    {
        parent
    } else {
        let Some(mut game) = obj(bridge, "game").and_then(|o| o.try_cast::<Node>().ok()) else {
            return;
        };
        let mut parent = Node3D::new_alloc();
        parent.set_name("HunterMirrors");
        game.add_child(&parent);
        bridge.set("_hunter_world", &parent.to_variant());
        parent
    };
    parent.add_child(&body);
    body.set_global_position(info.at("position").to());
    let (Some(mut behaviour), Some(mut identity)) =
        (make(bridge, "AirdriftNpcNet"), make(bridge, "Identity"))
    else {
        body.queue_free();
        return;
    };
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("body", &body.to_variant());
    if let Ok(child) = behaviour.clone().try_cast::<Node>() {
        body.add_child(&child);
    }
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &0i64.to_variant());
    identity.set("authority", &0i64.to_variant());
    if let Ok(child) = identity.clone().try_cast::<Node>() {
        body.add_child(&child);
    }
    if !join::register_body(bridge, identity, id)
        .is_some_and(|v| v.try_to::<Obj>().is_ok_and(|v| flag(&v, "ok")))
    {
        body.queue_free();
        return;
    }
    mirrors.set(id, &behaviour);
}
pub(super) fn drop_hunter(bridge: &mut Obj, id: i64) {
    if WIRE.own(bridge) & 4 != 0 {
        bridge.call("_drop_hunter_mirror", vslice![id]);
        return;
    }
    let Some(behaviour) = bridge
        .get("_hunter_mirrors")
        .to::<VarDictionary>()
        .remove(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    if let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) {
        registry::unregister(&mut registry, id);
    }
    if let Some(mut body) = obj(&behaviour, "body").and_then(|n| n.try_cast::<Node>().ok()) {
        body.queue_free();
    }
}
#[godot_api(secondary)]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn add_player(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        display_name: GString,
        #[opt(default=crate::any_dict::Opt(None::<Obj>))] avatar: crate::any_dict::Opt<Option<Obj>>,
        #[opt(default=&StringName::default())] record_key: StringName,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "add_player");
        add(
            &mut this.upcast(),
            peer_id,
            session_id,
            display_name,
            avatar.0,
            record_key,
        )
    }
    #[func(gd_self)]
    fn remove_peer(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "remove_peer");
        let mut bridge = this.upcast::<Object>();
        bridge
            .get("_ready_unseated")
            .to::<VarDictionary>()
            .remove(peer_id);
        if let Some(id) = bridge
            .get("_player_of_peer")
            .to::<VarDictionary>()
            .get(peer_id)
        {
            remove(&mut bridge, id.to());
        }
    }
    #[func(gd_self)]
    fn remove_player(this: Gd<Self>, session_id: i64) {
        let _entered = crate::stock::entered(&this, "remove_player");
        remove(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _on_player_added(this: Gd<Self>, player: Option<Obj>) {
        let mut bridge = this.upcast::<Object>();
        let Some(player) = player else {
            return;
        };
        if flag(&bridge, "_adding")
            || !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server"))
        {
            return;
        }
        let id = session(&player.get("player_id").to());
        if bridge
            .get("_behaviours")
            .to::<VarDictionary>()
            .contains_key(id)
        {
            return;
        }
        if join::register(&mut bridge, &player, 0, 0) {
            announce(&mut bridge, id);
        }
    }
    #[func(gd_self)]
    fn _on_player_removed(this: Gd<Self>, id: StringName) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut view) = obj(&bridge, "killview") {
            view.call("forget", vslice![id]);
        }
        let id = session(&id);
        if bridge
            .get("_behaviours")
            .to::<VarDictionary>()
            .contains_key(id)
        {
            join::release(&mut bridge, id);
            leave(&mut bridge, id);
        }
    }
    #[func(gd_self)]
    fn dress(this: Gd<Self>, session_id: i64, avatar: Option<Obj>) -> bool {
        let _entered = crate::stock::entered(&this, "dress");
        avatar.is_some_and(|v| dress(&mut this.upcast(), session_id, &v))
    }
    #[func(gd_self)]
    fn behaviour_for(this: Gd<Self>, session_id: i64) -> Option<Obj> {
        this.upcast::<Object>()
            .get("_behaviours")
            .to::<VarDictionary>()
            .get(session_id)?
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn peer_for_player(this: Gd<Self>, session_id: i64) -> i64 {
        let _entered = crate::stock::entered(&this, "peer_for_player");
        peer(&this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn player_for_peer(this: Gd<Self>, peer_id: i64) -> i64 {
        this.upcast::<Object>()
            .get("_player_of_peer")
            .to::<VarDictionary>()
            .get(peer_id)
            .map_or(0, |v| v.to())
    }
    #[func(gd_self)]
    fn local_player(this: Gd<Self>) -> Option<Obj> {
        let bridge = this.upcast::<Object>();
        join::player(
            &obj(&bridge, "game")?,
            &key(whole(&bridge, "local_player_id")),
        )
    }
    #[func(gd_self)]
    fn _track_of(this: Gd<Self>, id: StringName) -> i64 {
        let _entered = crate::stock::entered(&this, "_track_of");
        let mut bridge = this.upcast::<Object>();
        obj(&bridge, "game").map_or(0, |game| {
            super::joins::track(&mut bridge, &game, &id.to_variant())
        })
    }
    #[func(gd_self)]
    fn _mirror_hunter(this: Gd<Self>, info: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_mirror_hunter");
        hunter(&mut this.upcast(), &info)
    }
    #[func(gd_self)]
    fn _drop_hunter_mirror(this: Gd<Self>, net_id: i64) {
        let _entered = crate::stock::entered(&this, "_drop_hunter_mirror");
        drop_hunter(&mut this.upcast(), net_id)
    }
    #[func(gd_self)]
    fn _on_map_ready(this: Gd<Self>, _map: Obj) {
        let mut bridge = this.upcast::<Object>();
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
}
