//! Avatar actions and loadout delivery. Action requests are checked against the server's
//! loadout, and replayed only while the actor remains at the position where the loop began.
use super::layers::send;
use crate::game_frame::{GSSimGameFrameNode, obj};
use crate::net_glue::{add, at, flag, int, len, prop, whole};
use crate::stock::Stock;
use godot::classes::Time;
use godot::prelude::*;
type Obj = Gd<Object>;
static RELAY: Stock = Stock::new(
    "gs_game_avatar_action_relay.gd",
    &[
        "_on_message",
        "_on_ask",
        "drop_moved",
        "_position_of",
        "allow",
        "tell_playing",
    ],
);
static LOADOUT: Stock = Stock::new(
    "gs_game_avatar_loadouts.gd",
    &[
        "_refresh_all",
        "refresh",
        "answer",
        "tell_peer",
        "_send",
        "_send_model",
    ],
);
static CLIENT: Stock = Stock::new(
    "gs_game_avatar_action_client.gd",
    &[
        "_on_message",
        "_on_peer",
        "_on_model",
        "_on_loadout",
        "_ask",
        "_wear_again",
        "_live_net",
        "_play",
        "_play_waiting",
        "wear",
        "wear_model",
    ],
);

fn get(node: &Obj, name: &str, peer: i64) -> Variant {
    node.get(name).call("get", &[peer.to_variant()])
}
fn has(node: &Obj, name: &str, peer: i64) -> bool {
    node.get(name)
        .call("has", &[peer.to_variant()])
        .booleanize()
}
fn set(node: &Obj, name: &str, peer: i64, value: &Variant) {
    node.get(name)
        .call("set", &[peer.to_variant(), value.clone()]);
}
fn erase(node: &Obj, name: &str, peer: i64) -> bool {
    node.get(name)
        .call("erase", &[peer.to_variant()])
        .booleanize()
}
fn keys(node: &Obj, name: &str) -> Vec<i64> {
    let values = node.get(name).call("keys", &[]);
    (0..len(&values)).map(|i| int(&at(&values, i))).collect()
}
fn now(node: &Obj) -> i64 {
    int(&node.get("now_fn").call("call", &[]))
}
fn number(node: &Obj, key: &str) -> f64 {
    node.get(key).try_to_relaxed::<f64>().unwrap_or_default()
}
fn make(node: &Obj, key: &str) -> Option<Obj> {
    obj(node, key)?.call("new", &[]).try_to().ok()
}
fn supports(net: &Obj, peer: i64, name: &str) -> bool {
    let Some(mut messages) = obj(net, "messages") else {
        return false;
    };
    static PEER: Stock = Stock::new("gs_net_message_registry.gd", &["peer_has"]);
    if PEER.own(&messages) != 0 {
        return messages
            .call(
                "peer_has",
                &[peer.to_variant(), StringName::from(name).to_variant()],
            )
            .booleanize();
    }
    let row = get(&messages, "_peers", peer);
    row.is_nil()
        || prop(&row, "names")
            .call("has", &[name.to_variant()])
            .booleanize()
}
fn entry(node: &Obj, peer: i64, id: &GString) -> VarDictionary {
    let list = get(node, "_loadouts", peer);
    if !list.is_nil() {
        for i in 0..len(&list) {
            let row = at(&list, i);
            if prop(&row, "id") == id.to_variant() {
                return row.to();
            }
        }
    }
    VarDictionary::new()
}
fn equipped(node: &Obj, peer: i64) -> Variant {
    let list = get(node, "_loadouts", peer);
    if list.is_nil() {
        return Variant::nil();
    }
    let mut out = VarArray::new();
    for i in 0..len(&list) {
        out.push(&prop(&at(&list, i), "id"));
    }
    out.to_variant()
}
fn allow(relay: &Obj, peer: i64, id: &GString) -> bool {
    let equipped_fn = relay.get("equipped_fn");
    let mut ids = if equipped_fn.call("is_valid", &[]).booleanize() {
        equipped_fn.call("call", &[peer.to_variant()])
    } else {
        Variant::nil()
    };
    if ids.is_nil()
        && let Some(loadouts) = obj(relay, "loadouts")
    {
        ids = equipped(&loadouts, peer);
    }
    if ids.try_to::<AnyArray>().is_err() {
        ids = relay.get("_starter_ids");
    }
    if !ids.call("has", &[id.to_variant()]).booleanize() {
        return false;
    }
    let tick = now(relay);
    if has(relay, "_last", peer)
        && tick - int(&get(relay, "_last", peer))
            < (number(relay, "min_interval_sec") * 1000.) as i64
    {
        return false;
    }
    let veto = relay.get("veto_fn");
    if veto.call("is_valid", &[]).booleanize()
        && veto
            .call("call", &[peer.to_variant(), id.to_variant()])
            .booleanize()
    {
        return false;
    }
    let last = relay.get("_last");
    if len(&last) > 256 {
        last.call("clear", &[]);
    }
    set(relay, "_last", peer, &tick.to_variant());
    true
}
fn position(relay: &Obj, peer: i64) -> Variant {
    let custom = relay.get("position_fn");
    if custom.call("is_valid", &[]).booleanize() {
        return custom.call("call", &[peer.to_variant()]);
    }
    let Some(mut registry) = obj(relay, "_net").and_then(|net| obj(&net, "registry")) else {
        return Variant::nil();
    };
    let list = crate::gs_net::registry::owned_by(&mut registry, peer);
    if len(&list) == 0 {
        return Variant::nil();
    }
    let Ok(mut identity) = at(&list, 0).try_to::<Obj>() else {
        return Variant::nil();
    };
    static POSITION: Stock = Stock::new("gs_net_identity.gd", &["world_position"]);
    if POSITION.own(&identity) != 0 {
        return identity.call("world_position", &[]);
    }
    if flag(&identity, "_position_frozen") {
        return identity.get("_frozen_position");
    }
    let [x, y, z] = crate::net_core::position::entity_position(&identity);
    Vector3::new(x, y, z).to_variant()
}
fn at_peer(relay: &mut Obj, peer: i64) -> Variant {
    if RELAY.own(relay) & 8 != 0 {
        relay.call("_position_of", &[peer.to_variant()])
    } else {
        position(relay, peer)
    }
}
fn drop_loops(relay: &mut Obj) {
    let tolerance = number(relay, "move_tolerance") as f32;
    for peer in keys(relay, "_playing") {
        let held = get(relay, "_playing", peer);
        let where_now = at_peer(relay, peer);
        if where_now.try_to::<Vector3>().is_err()
            || where_now.to::<Vector3>().distance_to(at(&held, 1).to()) > tolerance
        {
            erase(relay, "_playing", peer);
        }
    }
}
pub(crate) fn drop_moved(relay: &mut Obj) {
    if !RELAY.extends(relay) || RELAY.own(relay) & 4 != 0 {
        relay.call("drop_moved", &[]);
    } else {
        drop_loops(relay);
    }
}
fn playing(relay: &mut Obj, peer: i64) {
    drop_moved(relay);
    let Some(mut net) = obj(relay, "_net") else {
        return;
    };
    if !supports(&net, peer, "game.avatar_action") {
        return;
    }
    for actor in keys(relay, "_playing") {
        if actor != peer
            && let Ok(message) = at(&get(relay, "_playing", actor), 0).try_to::<Obj>()
        {
            send(&mut net, message, peer);
        }
    }
}
fn note(relay: &mut Obj, message: &Obj) {
    let actor = whole(message, "actor");
    erase(relay, "_playing", actor);
    if flag(message, "loop") {
        let at = at_peer(relay, actor);
        if at.try_to::<Vector3>().is_ok() {
            set(
                relay,
                "_playing",
                actor,
                &varray![message, &at].to_variant(),
            );
        }
    }
}
fn tell(node: &mut Obj, actor: i64, peer: i64, userid: i64) {
    if LOADOUT.own(node) & 8 != 0 {
        node.call("tell_peer", vslice![actor, peer, userid]);
        return;
    }
    tell_stock(node, actor, peer, userid);
}
fn tell_stock(node: &mut Obj, actor: i64, peer: i64, userid: i64) {
    let Some(mut out) = make(node, "_peer_type") else {
        return;
    };
    let userid = if userid < 0 {
        let uid = int(&node.call("_userid_of", &[actor.to_variant()]));
        if uid <= 0 {
            return;
        }
        uid
    } else {
        userid
    };
    out.set("userid", &userid.to_variant());
    publish(node, actor, peer, out, "game.avatar_peer");
}
fn publish(node: &Obj, actor: i64, peer: i64, mut out: Obj, name: &str) {
    let Some(mut net) = obj(node, "net") else {
        return;
    };
    out.set("actor", &actor.to_variant());
    let targets = if peer > 0 {
        vec![peer]
    } else {
        keys(node, "_peers")
    };
    for id in targets {
        if supports(&net, id, name) {
            send(&mut net, out.clone(), id);
        }
    }
}
fn model(node: &Obj, actor: i64, peer: i64) {
    let Some(mut out) = make(node, "_model_type") else {
        return;
    };
    let id = get(node, "_models", actor)
        .try_to_relaxed::<GString>()
        .unwrap_or_default();
    out.set("id", &id.to_variant());
    publish(node, actor, peer, out, "game.avatar_model");
}
fn loadout(node: &Obj, actor: i64, entries: Variant, peer: i64) {
    let Some(mut out) = make(node, "_loadout_type") else {
        return;
    };
    out.set("entries", &entries);
    let worn = get(node, "_wearing", actor)
        .try_to::<PackedStringArray>()
        .unwrap_or_default();
    out.set("wearables", &worn.to_variant());
    publish(node, actor, peer, out, "game.avatar_loadout");
}
fn replay(node: &mut Obj, peer: i64, joining: bool) {
    for actor in keys(node, "_peers") {
        if actor != peer || !joining {
            tell(node, actor, peer, -1);
        }
    }
    if joining {
        tell(node, peer, 0, -1);
    }
    for actor in keys(node, "_loadouts") {
        if actor != peer || !joining {
            loadout(node, actor, get(node, "_loadouts", actor), peer);
        }
    }
    for actor in keys(node, "_models") {
        if actor != peer || !joining {
            model(node, actor, peer);
        }
    }
    if let Some(mut relay) = obj(node, "relay")
        && relay.has_method("tell_playing")
    {
        if !RELAY.extends(&relay) || RELAY.own(&relay) & 32 != 0 {
            relay.call("tell_playing", &[peer.to_variant()]);
        } else {
            playing(&mut relay, peer);
        }
    }
}
fn answer(node: &mut Obj, peer: i64) -> bool {
    if !has(node, "_peers", peer) {
        return false;
    }
    let tick = now(node);
    if has(node, "_asked_at", peer) && tick - int(&get(node, "_asked_at", peer)) < 2000 {
        return false;
    }
    set(node, "_asked_at", peer, &tick.to_variant());
    replay(node, peer, false);
    true
}
fn action(relay: &mut Obj, request: &Obj) {
    let peer = whole(request, "sender_peer_id");
    let id = request.get("id").to::<GString>();
    if peer <= 0 {
        return;
    }
    let allowed = if RELAY.own(relay) & 16 != 0 {
        relay.call("allow", vslice![peer, id]).booleanize()
    } else {
        allow(relay, peer, &id)
    };
    if !allowed {
        return;
    }
    let (Some(mut out), Some(mut net)) = (make(relay, "_action_type"), obj(relay, "_net")) else {
        return;
    };
    let mut loadouts = obj(relay, "loadouts");
    let mut looping = flag(request, "loop");
    if let Some(node) = loadouts.as_ref() {
        let known = entry(node, peer, &id);
        if !known.is_empty() {
            looping = known.get("loop").is_some_and(|l| l.booleanize());
        } else if node
            .get("_starter_kinds")
            .call("has", &[id.to_variant()])
            .booleanize()
        {
            looping = node
                .get("_starter_loops")
                .call("has", &[id.to_variant()])
                .booleanize();
        }
    }
    let tick = obj(&net, "clock").map_or(0, |clock| whole(&clock, "tick"));
    out.set("actor", &peer.to_variant());
    out.set("id", &id.to_variant());
    out.set("loop", &looping.to_variant());
    out.set("start_tick", &tick.to_variant());
    note(relay, &out);
    if let Some(node) = loadouts.as_mut() {
        tell(node, peer, 0, -1);
    }
    send(&mut net, out, 0);
}
fn request(relay: &Obj, message: &Obj) {
    let peer = whole(message, "sender_peer_id");
    if peer > 0
        && let Some(mut node) = obj(relay, "loadouts")
    {
        if LOADOUT.own(&node) & 4 != 0 {
            node.call("answer", &[peer.to_variant()]);
        } else {
            answer(&mut node, peer);
        }
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimAvatarRelay {}
#[godot_api]
impl GSSimAvatarRelay {
    #[func(gd_self)]
    fn allow(this: Gd<Self>, peer_id: i64, id: GString) -> bool {
        allow(&this.upcast(), peer_id, &id)
    }
    #[func(gd_self)]
    fn forget(this: Gd<Self>, peer_id: i64) {
        let relay = this.upcast();
        erase(&relay, "_playing", peer_id);
        erase(&relay, "_last", peer_id);
    }
    #[func(gd_self)]
    fn _position_of(this: Gd<Self>, peer_id: i64) -> Variant {
        position(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _note_playing(this: Gd<Self>, out: Obj) {
        note(&mut this.upcast(), &out);
    }
    #[func(gd_self)]
    fn drop_moved(this: Gd<Self>) {
        drop_loops(&mut this.upcast());
    }
    #[func(gd_self)]
    fn tell_playing(this: Gd<Self>, to_peer: i64) {
        playing(&mut this.upcast(), to_peer);
    }
    #[func(gd_self)]
    fn _on_message(this: Gd<Self>, message: Obj) {
        action(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _on_ask(this: Gd<Self>, message: Obj) {
        request(&this.upcast(), &message);
    }
}
fn pump(node: &mut Obj) {
    let queue = node.get("_queue");
    while whole(node, "_in_flight") < whole(node, "max_concurrent") && len(&queue) > 0 {
        let peer = int(&queue.call("pop_front", &[]));
        add(node, "_in_flight", 1);
        let read = int(&get(node, "_gen", peer));
        node.call_deferred("_read", vslice![peer, read]);
    }
}
fn refresh(node: &mut Obj, peer: i64, joining: bool) -> bool {
    let queue = node.get("_queue");
    if !has(node, "_peers", peer) || queue.call("has", &[peer.to_variant()]).booleanize() {
        return false;
    }
    let tick = now(node);
    if !joining
        && has(node, "_read_at", peer)
        && tick - int(&get(node, "_read_at", peer))
            < (number(node, "refresh_min_sec") * 1000.) as i64
    {
        return false;
    }
    if len(&queue) >= 128 {
        return false;
    }
    set(node, "_read_at", peer, &tick.to_variant());
    queue.call("append", &[peer.to_variant()]);
    pump(node);
    true
}
pub(crate) fn refresh_all(node: &mut Obj) {
    if !LOADOUT.extends(node) || LOADOUT.own(node) & 1 != 0 {
        node.call("_refresh_all", &[]);
        return;
    }
    for peer in keys(node, "_peers") {
        if LOADOUT.own(node) & 2 != 0 {
            node.call("refresh", &[peer.to_variant()]);
        } else {
            refresh(node, peer, false);
        }
    }
}
fn join(node: &mut Obj, peer: i64) {
    set(node, "_peers", peer, &true.to_variant());
    set(
        node,
        "_gen",
        peer,
        &(int(&get(node, "_gen", peer)) + 1).to_variant(),
    );
    replay(node, peer, true);
    refresh(node, peer, true);
}
fn leave(node: &mut Obj, peer: i64) {
    for name in ["_peers", "_asked_at", "_read_at", "_queue", "_wearing"] {
        erase(node, name, peer);
    }
    set(
        node,
        "_gen",
        peer,
        &(int(&get(node, "_gen", peer)) + 1).to_variant(),
    );
    if let Some(mut relay) = obj(node, "relay")
        && relay.has_method("forget")
    {
        relay.call("forget", &[peer.to_variant()]);
    }
    if erase(node, "_loadouts", peer) {
        loadout(node, peer, VarArray::new().to_variant(), 0);
    }
    if erase(node, "_models", peer) {
        model(node, peer, 0);
    }
    tell(node, peer, 0, 0);
}
#[godot_api(secondary)]
impl GSSimGameFrameNode {
    #[func(gd_self)]
    fn _refresh_all(this: Gd<Self>) {
        let mut node = this.upcast();
        for peer in keys(&node, "_peers") {
            refresh(&mut node, peer, false);
        }
    }
    #[func(gd_self)]
    fn refresh(this: Gd<Self>, peer_id: i64, #[opt(default = false)] joining: bool) -> bool {
        refresh(&mut this.upcast(), peer_id, joining)
    }
    #[func(gd_self)]
    fn _pump(this: Gd<Self>) {
        pump(&mut this.upcast());
    }
    #[func(gd_self)]
    fn add_peer(this: Gd<Self>, peer_id: i64) {
        join(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn remove_peer(this: Gd<Self>, peer_id: i64) {
        leave(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn answer(this: Gd<Self>, peer_id: i64) -> bool {
        answer(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn tell_peer(
        this: Gd<Self>,
        actor: i64,
        #[opt(default = 0)] to_peer: i64,
        #[opt(default=-1)] userid: i64,
    ) {
        tell_stock(&mut this.upcast(), actor, to_peer, userid);
    }
    #[func(gd_self)]
    fn _send_model(this: Gd<Self>, actor: i64, to_peer: i64) {
        model(&this.upcast(), actor, to_peer);
    }
    #[func(gd_self)]
    fn _send(this: Gd<Self>, actor: i64, entries: AnyArray, to_peer: i64) {
        loadout(&this.upcast(), actor, entries.to_variant(), to_peer);
    }
    #[func(gd_self)]
    fn ids_for(this: Gd<Self>, peer_id: i64) -> Variant {
        equipped(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn entry_for(this: Gd<Self>, peer_id: i64, id: GString) -> VarDictionary {
        entry(&this.upcast(), peer_id, &id)
    }
}
mod client;
pub(crate) use client::{ask, live_net, retry};
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let (Some(mut owner), Some(method), Ok(message)) = (
        handler.object(),
        handler.method_name(),
        message.try_to::<Obj>(),
    ) else {
        return false;
    };
    if RELAY.extends(&owner) {
        match method.to_string().as_str() {
            "_on_message" if RELAY.own(&owner) & 1 == 0 => action(&mut owner, &message),
            "_on_ask" if RELAY.own(&owner) & 2 == 0 => request(&owner, &message),
            _ => return false,
        }
        return true;
    }
    CLIENT.extends(&owner) && client::dispatch(&mut owner, &method, &message)
}
