//! FC's JOIN and LEAVE lifecycle. A peer owns a network identity, while player state is keyed
//! by session. The behaviour enters the scene first so the identity finds it before registration.
use super::{GSSimFcEventWire as Wire, dispatch::GSSimFcTransportNode, signon};
use crate::fatal_contact::send::event;
use crate::game_frame::obj;
use crate::gs_net::{peers, registry};
use crate::net_glue::{at, fail, flag, int, len, prop, success, whole};
use crate::stock::Stock;
use godot::classes::{Json, Node, Node3D, PackedScene, ResourceLoader};
use godot::prelude::*;
use gs_sim_snapshot::Reader;
type Obj = Gd<Object>;
static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &[
        "apply_join",
        "_drop_session",
        "mirror_player",
        "_build_identity",
        "join_payload",
        "_mirror_monster",
        "_drop_monster_mirror",
        "_forget_monster",
        "_on_monster_spawned",
        "_watch_horde",
    ],
);
static MANAGER: Stock = Stock::new("gs_net_manager.gd", &["add_peer", "remove_peer"]);
static REGISTRY: Stock = Stock::new("gs_net_registry.gd", &["unregister"]);
fn table(bridge: &Obj, name: &str, id: i64) -> Option<Obj> {
    bridge
        .get(name)
        .call("get", &[id.to_variant()])
        .try_to()
        .ok()
}
fn put(bridge: &Obj, name: &str, id: i64, value: &Variant) {
    bridge
        .get(name)
        .call("set", &[id.to_variant(), value.clone()]);
}
fn erase(bridge: &Obj, name: &str, id: i64) {
    bridge.get(name).call("erase", &[id.to_variant()]);
}
fn make(bridge: &Obj, name: &str) -> Option<Obj> {
    obj(bridge, name)?.call("new", &[]).try_to().ok()
}
fn player(bridge: &Obj, id: i64) -> Option<Obj> {
    obj(&table(bridge, "_behaviours", id)?, "player")
}
pub(super) fn child(parent: &Obj, node: &Obj, name: &str) {
    let Ok(mut parent) = parent.clone().try_cast::<Node>() else {
        return;
    };
    let Ok(mut child) = node.clone().try_cast::<Node>() else {
        return;
    };
    child.set_name(name);
    parent.add_child(&child);
}
pub(super) fn identity(
    bridge: &Obj,
    body: &Obj,
    owner: i64,
    player: bool,
    always: bool,
) -> Option<Obj> {
    let mut identity = make(bridge, "_identity_type")?;
    identity.set("owner_peer_id", &owner.to_variant());
    identity.set("authority", &(if player { 2 } else { 0 }).to_variant());
    if always {
        identity.set("always_relevant", &true.to_variant());
    }
    child(body, &identity, "Identity");
    Some(identity)
}
fn build(bridge: &Obj, player: &Obj, peer: i64) -> Option<Obj> {
    let mut behaviour = make(bridge, "_seat_type")?;
    behaviour.set("player", &player.to_variant());
    behaviour.set("bridge", &bridge.to_variant());
    child(player, &behaviour, "Net");
    let identity = identity(bridge, player, peer, true, false)?;
    put(
        bridge,
        "_behaviours",
        whole(player, "player_id"),
        &behaviour.to_variant(),
    );
    Some(identity)
}
pub(super) fn register(net: &Obj, identity: Obj, id: i64) -> Variant {
    let (Some(mut registry), Some(clock)) = (obj(net, "registry"), obj(net, "clock")) else {
        return Variant::nil();
    };
    registry::register(
        &mut registry,
        Some(identity),
        id,
        whole(&clock, "tick"),
        &net.get("config"),
    )
}
pub(super) fn unregister(net: &Obj, id: i64) {
    let Some(mut registry) = obj(net, "registry") else {
        return;
    };
    if REGISTRY.own(&registry) != 0 {
        registry.call("unregister", &[id.to_variant()]);
    } else {
        registry::unregister(&mut registry, id);
    }
}
fn remove(net: &mut Obj, peer: i64) {
    if MANAGER.own(net) & 2 != 0 {
        net.call("remove_peer", &[peer.to_variant()]);
    } else {
        peers::remove(net, peer);
    }
}
fn broadcast(bridge: &mut Obj, id: i64, announce: bool) {
    let payload = if BRIDGE.own(bridge) & 16 != 0 {
        bridge.call("join_payload", &[id.to_variant()]).to()
    } else {
        signon::join(bridge, id)
    };
    if announce {
        bridge.emit_signal("player_announced", &[payload.to_variant()]);
    }
    event(bridge, 0, 1, payload);
}
fn add(
    bridge: &mut Obj,
    net_id: i64,
    peer: i64,
    id: i64,
    name: GString,
    authority: bool,
) -> Variant {
    let Some(mut result) = obj(bridge, "_bridge_result") else {
        return Variant::nil();
    };
    let Some(mut net) = obj(bridge, "net").filter(|net| flag(net, "is_server") == authority) else {
        let reason = if authority {
            "Only the server adds players."
        } else {
            "Only a client mirrors."
        };
        return fail(&mut result, &"forbidden".to_variant(), reason);
    };
    if !authority && let Some(known) = table(bridge, "_behaviours", id) {
        return success(&mut result, &known.to_variant());
    }
    let Some(mut game) = obj(bridge, "game") else {
        return Variant::nil();
    };
    let added = game.call("add_player", vslice![id, name]);
    if !prop(&added, "ok").booleanize() {
        return added;
    }
    let Ok(mut player) = prop(&added, "value").try_to::<Obj>() else {
        return added;
    };
    if authority {
        if MANAGER.own(&net) & 1 != 0 {
            net.call("add_peer", &[peer.to_variant()]);
        } else {
            peers::add_peer(&mut net, peer);
        }
    }
    let identity = if BRIDGE.own(bridge) & 8 != 0 {
        bridge
            .call("_build_identity", vslice![player, peer])
            .try_to::<Obj>()
            .ok()
    } else {
        build(bridge, &player, peer)
    };
    let Some(identity) = identity else {
        return Variant::nil();
    };
    let registered = register(&net, identity.clone(), net_id);
    if !prop(&registered, "ok").booleanize() {
        erase(bridge, "_behaviours", id);
        if authority {
            remove(&mut net, peer);
        }
        game.call("remove_player", &[id.to_variant()]);
        return registered;
    }
    put(bridge, "_players_by_peer", peer, &id.to_variant());
    if authority {
        if obj(&player, "avatar").is_none()
            && let Ok(avatar) = bridge.get("avatar_fn").try_to::<Callable>()
            && avatar.is_valid()
        {
            let value = avatar.call(&[id.to_variant()]);
            if let Ok(avatar) = value.try_to::<Obj>()
                && obj(bridge, "_avatar_type")
                    .is_some_and(|a| avatar.get_script().to_variant() == a.to_variant())
            {
                player.set("avatar", &value);
            }
        }
        broadcast(bridge, id, true);
        if bridge
            .get("_ready_unseated")
            .call("erase", &[peer.to_variant()])
            .booleanize()
        {
            signon::ready(bridge, peer);
        }
    }
    success(&mut result, &identity.to_variant())
}
fn apply(bridge: &mut Obj, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_bridge_result") else {
        return Variant::nil();
    };
    let mut r = Reader::new(payload.as_slice());
    let net_id = r.read_varint();
    let peer = r.read_varint();
    let id = r.read_varint();
    let name = PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8();
    let text = PackedByteArray::from(r.read_bytes(1024)).get_string_from_utf8();
    if r.exhausted {
        return fail(&mut result, &"parse".to_variant(), "Truncated join.");
    }
    let mut avatar = Variant::nil();
    if !text.is_empty()
        && let Some(mut factory) = obj(bridge, "_avatar_type")
    {
        let parsed = Json::parse_string(&text);
        if parsed.try_to::<VarDictionary>().is_ok() {
            let built = factory.call("from_dict", &[parsed]);
            if prop(&built, "ok").booleanize() {
                avatar = prop(&built, "value");
            }
        }
    }
    if let Some(known) = table(bridge, "_behaviours", id) {
        if let Some(mut player) = obj(&known, "player") {
            player.set("display_name", &name.to_variant());
            player.call("rewear", &[avatar]);
        }
        return success(&mut result, &known.to_variant());
    }
    let mirrored = if BRIDGE.own(bridge) & 4 != 0 {
        bridge.call("mirror_player", vslice![net_id, peer, id, name])
    } else {
        add(bridge, net_id, peer, id, name, false)
    };
    if prop(&mirrored, "ok").booleanize()
        && let Some(mut player) = player(bridge, id)
    {
        player.set("avatar", &avatar);
    }
    mirrored
}
pub(crate) fn receive(bridge: &mut Obj, payload: PackedByteArray) {
    if BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("apply_join", &[payload.to_variant()]);
    } else {
        apply(bridge, payload);
    }
}
fn drop_session(bridge: &mut Obj, id: i64) {
    let Some(behaviour) = table(bridge, "_behaviours", id) else {
        return;
    };
    if let (Some(net), Some(identity)) = (obj(bridge, "net"), obj(&behaviour, "identity")) {
        unregister(&net, whole(&identity, "net_id"));
    }
    erase(bridge, "_behaviours", id);
    let players = bridge.get("_players_by_peer");
    let list = players.call("keys", &[]);
    for i in 0..len(&list) {
        let peer = at(&list, i);
        if int(&players.call("get", std::slice::from_ref(&peer))) == id {
            players.call("erase", &[peer]);
        }
    }
    if let Some(mut game) = obj(bridge, "game") {
        game.call("remove_player", &[id.to_variant()]);
    }
}
pub(crate) fn leave(bridge: &mut Obj, id: i64) {
    if BRIDGE.own(bridge) & 2 != 0 {
        bridge.call("_drop_session", &[id.to_variant()]);
    } else {
        drop_session(bridge, id);
    }
}
fn remove_peer(bridge: &mut Obj, peer: i64) {
    erase(bridge, "_ready_unseated", peer);
    let asks = bridge.get("_tick_asks");
    let mut kept = VarArray::new();
    for i in 0..len(&asks) {
        let row = at(&asks, i);
        if int(&at(&row, 0)) != peer {
            kept.push(&row);
        }
    }
    bridge.set("_tick_asks", &kept.to_variant());
    let players = bridge.get("_players_by_peer");
    if !players.call("has", &[peer.to_variant()]).booleanize() {
        return;
    }
    let id = int(&players.call("get", &[peer.to_variant()]));
    erase(bridge, "_players_by_peer", peer);
    erase(bridge, "_behaviours", id);
    erase(bridge, "_ready_peers", peer);
    if let Ok(mut quiet) = bridge
        .get("quiet_peers")
        .try_to::<Gd<crate::fc_server::quiet_peers::GSSimFcQuietPeers>>()
    {
        quiet.bind_mut().forget(peer);
    }
    let game = obj(bridge, "game");
    if let Some(mut map) = game.as_ref().and_then(|game| obj(game, "map_io")) {
        map.call("remove_peer", &[peer.to_variant()]);
    }
    if let Some(mut killview) = obj(bridge, "killview") {
        killview.call("forget", &[id.to_variant()]);
    }
    if let Some(mut net) = obj(bridge, "net") {
        if flag(&net, "is_server") {
            event(bridge, 0, 2, Wire::write_leave(id));
            remove(&mut net, peer);
        } else if let Some(mut registry) = obj(&net, "registry") {
            registry::take(&mut registry, peer);
        }
    }
    if let Some(mut game) = game {
        game.call("remove_player", &[id.to_variant()]);
    }
}
fn monster_body(bridge: &Obj, body: &Obj, npc: Option<&Obj>) -> Option<(Obj, Obj)> {
    let mut behaviour = make(bridge, "_monster_type")?;
    if let Some(npc) = npc {
        behaviour.set("npc", &npc.to_variant());
    }
    behaviour.set("body", &body.to_variant());
    child(body, &behaviour, "Net");
    let identity = identity(bridge, body, 0, false, npc.is_some())?;
    Some((behaviour, identity))
}
fn spawned(bridge: &mut Obj, npc: Obj) {
    let id = whole(&npc, "instance_id");
    let (Some(net), Some(body)) = (obj(bridge, "net"), obj(&npc, "node")) else {
        return;
    };
    if table(bridge, "_monster_nets", id).is_some() {
        return;
    }
    let Some((mut behaviour, identity)) = monster_body(bridge, &body, Some(&npc)) else {
        return;
    };
    if !prop(&register(&net, identity.clone(), 0), "ok").booleanize() {
        return;
    }
    put(bridge, "_monster_nets", id, &behaviour.to_variant());
    crate::body_mirror::pull_one(&mut behaviour);
    if let Some(def) = obj(&npc, "def")
        && let Ok(body) = body.try_cast::<Node3D>()
    {
        event(
            bridge,
            0,
            8,
            Wire::write_npc(
                whole(&identity, "net_id"),
                def.get("id").to(),
                body.get_global_position(),
            ),
        );
    }
}
fn forget_monster(bridge: &mut Obj, id: i64) {
    let behaviour = table(bridge, "_monster_nets", id);
    erase(bridge, "_monster_nets", id);
    let (Some(net), Some(identity)) = (
        obj(bridge, "net"),
        behaviour.and_then(|b| obj(&b, "identity")),
    ) else {
        return;
    };
    let net_id = whole(&identity, "net_id");
    unregister(&net, net_id);
    event(bridge, 0, 9, Wire::write_npc_gone(net_id));
}
fn forget(bridge: &mut Obj, id: i64) {
    if BRIDGE.own(bridge) & 128 != 0 {
        bridge.call("_forget_monster", &[id.to_variant()]);
    } else {
        forget_monster(bridge, id);
    }
}
pub(super) fn watch(bridge: &mut Obj) {
    let (Some(_net), Some(game)) = (
        obj(bridge, "net").filter(|net| flag(net, "is_server")),
        obj(bridge, "game"),
    ) else {
        return;
    };
    let spawner = obj(&game, "horde").and_then(|horde| obj(&horde, "spawner"));
    if spawner.to_variant() == bridge.get("_watched_spawner") {
        return;
    }
    let handlers = [
        (
            "spawned",
            Callable::from_object_method(bridge, "_on_monster_spawned"),
        ),
        (
            "removed",
            Callable::from_object_method(bridge, "_on_monster_removed"),
        ),
    ];
    if let Some(mut old) = obj(bridge, "_watched_spawner") {
        for (signal, call) in &handlers {
            if old.is_connected(*signal, call) {
                old.disconnect(*signal, call);
            }
        }
    }
    let ids = bridge.get("_monster_nets").call("keys", &[]);
    for i in 0..len(&ids) {
        forget(bridge, int(&at(&ids, i)));
    }
    bridge.set("_watched_spawner", &spawner.to_variant());
    let Some(mut spawner) = spawner else { return };
    for (signal, call) in &handlers {
        if !spawner.is_connected(*signal, call) {
            spawner.connect(*signal, call);
        }
    }
    let rows = spawner.call("all_npcs", &[]);
    for i in 0..len(&rows) {
        let Ok(npc) = at(&rows, i).try_to::<Obj>() else {
            continue;
        };
        if BRIDGE.own(bridge) & 256 != 0 {
            bridge.call("_on_monster_spawned", &[npc.to_variant()]);
        } else {
            spawned(bridge, npc);
        }
    }
}
fn mirror(bridge: &mut Obj, info: VarDictionary) {
    let id = int(&info.at("net_id"));
    if table(bridge, "_monster_mirrors", id).is_some() {
        return;
    }
    let (Some(net), Some(game), Some(mut catalogue)) = (
        obj(bridge, "net"),
        obj(bridge, "game"),
        obj(bridge, "_monster_catalogue"),
    ) else {
        return;
    };
    let Ok(mut catalogue) = catalogue.call("catalogue", &[]).try_to::<Obj>() else {
        return;
    };
    let Ok(def) = catalogue
        .call("get_npc", &[info.at("kind_id")])
        .try_to::<Obj>()
    else {
        return;
    };
    let path = def.get("scene_path").to::<GString>();
    let mut loader = ResourceLoader::singleton();
    if !loader.exists(&path) {
        return;
    }
    let Some(mut scene) = loader
        .load(&path)
        .and_then(|scene| scene.try_cast::<PackedScene>().ok())
    else {
        return;
    };
    let Some(mut body) = scene
        .instantiate()
        .and_then(|node| node.try_cast::<Node3D>().ok())
    else {
        return;
    };
    let mut world = obj(bridge, "_monster_world")
        .and_then(|world| world.try_cast::<Node3D>().ok())
        .unwrap_or_else(|| {
            let world = Node3D::new_alloc();
            child(&game, &world.clone().upcast(), "MonsterMirrors");
            bridge.set("_monster_world", &world.to_variant());
            world
        });
    world.add_child(&body);
    body.set_global_position(info.at("position").to());
    let Some((behaviour, identity)) = monster_body(bridge, &body.clone().upcast(), None) else {
        body.queue_free();
        return;
    };
    if !prop(&register(&net, identity, id), "ok").booleanize() {
        body.queue_free();
        return;
    }
    put(bridge, "_monster_mirrors", id, &behaviour.to_variant());
}
pub(crate) fn monster(bridge: &mut Obj, info: VarDictionary) {
    if BRIDGE.own(bridge) & 32 != 0 {
        bridge.call("_mirror_monster", &[info.to_variant()]);
    } else {
        mirror(bridge, info);
    }
}
fn drop_monster(bridge: &mut Obj, id: i64) {
    let behaviour = table(bridge, "_monster_mirrors", id);
    erase(bridge, "_monster_mirrors", id);
    let Some(behaviour) = behaviour else { return };
    if let Some(net) = obj(bridge, "net") {
        unregister(&net, id);
    }
    if let Some(mut node) = obj(&behaviour, "body").and_then(|body| body.try_cast::<Node>().ok()) {
        node.queue_free();
    }
}
pub(crate) fn gone(bridge: &mut Obj, id: i64) {
    if BRIDGE.own(bridge) & 64 != 0 {
        bridge.call("_drop_monster_mirror", &[id.to_variant()]);
    } else {
        drop_monster(bridge, id);
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn add_player(this: Gd<Self>, peer_id: i64, session_id: i64, display_name: GString) -> Variant {
        add(
            &mut this.upcast(),
            0,
            peer_id,
            session_id,
            display_name,
            true,
        )
    }
    #[func(gd_self)]
    fn mirror_player(
        this: Gd<Self>,
        net_id: i64,
        peer_id: i64,
        session_id: i64,
        display_name: GString,
    ) -> Variant {
        add(
            &mut this.upcast(),
            net_id,
            peer_id,
            session_id,
            display_name,
            false,
        )
    }
    #[func(gd_self)]
    fn _build_identity(this: Gd<Self>, player: Obj, peer_id: i64) -> Option<Obj> {
        build(&this.upcast(), &player, peer_id)
    }
    #[func(gd_self)]
    fn apply_join(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        apply(&mut this.upcast(), payload)
    }
    #[func(gd_self)]
    fn _drop_session(this: Gd<Self>, session_id: i64) {
        drop_session(&mut this.upcast(), session_id);
    }
    #[func(gd_self)]
    fn remove_peer(this: Gd<Self>, peer_id: i64) {
        remove_peer(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn refresh_player(
        this: Gd<Self>,
        session_id: i64,
        display_name: GString,
        avatar: Option<Obj>,
    ) -> bool {
        let mut bridge = this.upcast::<Object>();
        if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
            return false;
        }
        let Some(mut player) = player(&bridge, session_id) else {
            return false;
        };
        if !display_name.is_empty() {
            player.set("display_name", &display_name.to_variant());
        }
        player.set("avatar", &avatar.to_variant());
        broadcast(&mut bridge, session_id, false);
        true
    }
    #[func(gd_self)]
    fn _watch_horde(this: Gd<Self>) {
        watch(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _on_monster_spawned(this: Gd<Self>, npc: Obj) {
        spawned(&mut this.upcast(), npc);
    }
    #[func(gd_self)]
    fn _on_monster_removed(this: Gd<Self>, npc: Obj, _reason: StringName) {
        forget(&mut this.upcast(), whole(&npc, "instance_id"));
    }
    #[func(gd_self)]
    fn _forget_monster(this: Gd<Self>, instance_id: i64) {
        forget_monster(&mut this.upcast(), instance_id);
    }
    #[func(gd_self)]
    fn _mirror_monster(this: Gd<Self>, info: VarDictionary) {
        mirror(&mut this.upcast(), info);
    }
    #[func(gd_self)]
    fn _drop_monster_mirror(this: Gd<Self>, net_id: i64) {
        drop_monster(&mut this.upcast(), net_id);
    }
}
