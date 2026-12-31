//! Spawn and despawn are reliable so the snapshot reader knows the layout before
//! its first state. A late JOIN fills in the display name of a placeholder.
use super::{GSSimHungryNet, Obj, broadcast, flag, lookup, monster, obj, tell, whole};
use crate::{
    gs_net::{peers, registry},
    net_bits::stream::{GSSimNetReader, write_text},
    stock::Stock,
};
use godot::classes::{Node, Node2D};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
static SERVER: Stock = Stock::new(
    "hungry_net_bridge_server.gd",
    &[
        "_on_request",
        "_admit",
        "_send_hello",
        "_send_roster",
        "_send_full_field",
        "send_carry",
    ],
);
static CLIENT: Stock = Stock::new(
    "hungry_net_bridge_client.gd",
    &[
        "_apply_hello",
        "_apply_join",
        "_apply_spawn",
        "_apply_despawn",
        "_mirror_match_entity",
        "_build_piece_entity",
        "_ensure_monster",
    ],
);
static BRIDGE: Stock = Stock::new(
    "hungry_net_bridge.gd",
    &["_release_piece_entity", "peer_for_player"],
);
static NET: Stock = Stock::new("gs_net_manager.gd", &["peers", "add_peer"]);
static REGISTRY: Stock = Stock::new("gs_net_registry.gd", &["register", "unregister", "has"]);
fn read_text(reader: &mut Reader, max: i64) -> GString {
    PackedByteArray::from(reader.read_bytes(max)).get_string_from_utf8()
}
fn make(owner: &Obj, field: &str) -> Option<Obj> {
    obj(owner, field)?.call("new", &[]).try_to().ok()
}
fn reader(body: &[u8]) -> Gd<GSSimNetReader> {
    let mut reader = GSSimNetReader::new_gd();
    reader.bind_mut()._bytes = PackedByteArray::from(body);
    reader
}
fn as_reader(bridge: &Obj, body: &[u8]) -> Variant {
    obj(bridge, "Reader").map_or_else(
        || reader(body).to_variant(),
        |mut script| script.call("new", vslice![PackedByteArray::from(body)]),
    )
}
fn registration(bridge: &Obj, identity: Obj, id: i64) -> Option<Variant> {
    let net = obj(bridge, "net")?;
    let mut reg = obj(&net, "registry")?;
    let tick = whole(&obj(&net, "clock")?, "tick");
    let config = net.get("config");
    if REGISTRY.own(&reg) & 1 != 0 {
        return Some(reg.call("register", vslice![identity, id, tick, config]));
    }
    Some(registry::register(
        &mut reg,
        Some(identity),
        id,
        tick,
        &config,
    ))
}
fn entity(bridge: &mut Obj, piece: Option<&Obj>, peer: i64) -> Option<Obj> {
    let mut entities = obj(bridge, "_entities")?.try_cast::<Node>().ok()?;
    let mut root = Node2D::new_alloc();
    let mut identity = make(bridge, "_identity_type")?;
    let mut net = make(
        bridge,
        if piece.is_some() {
            "HungryPieceNet"
        } else {
            "HungryMatchNet"
        },
    )?;
    let id = piece.map_or(0, |p| whole(p, "id"));
    if let Some(piece) = piece {
        root.set_name(&format!("Piece{id}"));
        root.set_position(obj(piece, "state")?.get("position").to());
        net.set("piece", &piece.to_variant());
    } else {
        root.set_name("Match");
        net.set("world", &bridge.get("world"));
    }
    entities.add_child(&root);
    net.set("name", &"Net".to_variant());
    net.set("bridge", &bridge.to_variant());
    root.add_child(&net.clone().try_cast::<Node>().ok()?);
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &peer.to_variant());
    if let Some(piece) = piece {
        identity.set("authority", &2i64.to_variant());
        let mut tags = PackedStringArray::new();
        tags.push("piece");
        identity.set("interest_tags", &tags.to_variant());
        root.add_child(&identity.clone().try_cast::<Node>().ok()?);
        piece.clone().set("net", &net.to_variant());
        bridge.get("_behaviours").to::<VarDictionary>().set(id, net);
    } else {
        identity.set("always_relevant", &true.to_variant());
        root.add_child(&identity.clone().try_cast::<Node>().ok()?);
        bridge.set("_match_identity", &identity.to_variant());
        bridge.set("_match_behaviour", &net.to_variant());
    }
    Some(identity)
}
fn build(bridge: &mut Obj, piece: &Obj, peer: i64) -> Option<Obj> {
    if CLIENT.own(bridge) & 32 != 0 {
        return bridge
            .call("_build_piece_entity", vslice![piece, peer])
            .try_to()
            .ok();
    }
    entity(bridge, Some(piece), peer)
}
fn match_entity(bridge: &mut Obj, id: i64) -> Option<Variant> {
    if CLIENT.own(bridge) & 16 != 0 {
        return Some(bridge.call("_mirror_match_entity", vslice![id]));
    }
    if let Some(identity) = obj(bridge, "_match_identity") {
        return crate::gs_net::moderation::success(identity.to_variant()).map(|v| v.to_variant());
    }
    let identity = entity(bridge, None, 1)?;
    registration(bridge, identity, id)
}
fn remove(bridge: &mut Obj, net_id: i64, behaviour: Option<Obj>) {
    if let Some(mut reg) = obj(bridge, "net").and_then(|n| obj(&n, "registry")) {
        if REGISTRY.own(&reg) & 2 != 0 {
            reg.call("unregister", vslice![net_id]);
        } else {
            registry::unregister(&mut reg, net_id);
        }
    }
    if let Some(mut node) = behaviour
        .and_then(|b| obj(&b, "identity"))
        .and_then(|i| obj(&i, "entity"))
        .and_then(|o| o.try_cast::<Node>().ok())
    {
        node.queue_free();
    }
}
fn release(bridge: &mut Obj, piece: i64, announce: bool) -> i64 {
    if BRIDGE.own(bridge) & 1 != 0 {
        return bridge
            .call("_release_piece_entity", vslice![piece, announce])
            .to();
    }
    let behaviour = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .get(piece)
        .and_then(|v| v.try_to::<Obj>().ok());
    let Some(identity) = behaviour.as_ref().and_then(|b| obj(b, "identity")) else {
        return 0;
    };
    let id = whole(&identity, "net_id");
    bridge.get("_piece_of_net").to::<VarDictionary>().remove(id);
    if announce {
        let mut w = Writer::new();
        w.write_varint(id);
        broadcast(bridge, 4, &PackedByteArray::from(w.bytes));
    }
    remove(bridge, id, behaviour);
    id
}
fn spawn_body(identity: &Obj, piece: Option<&Obj>) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(whole(identity, "net_id"));
    w.write_varint(whole(identity, "owner_peer_id"));
    w.write_varint(piece.map_or(0, |p| whole(p, "owner_id")));
    w.write_varint(piece.map_or(0, |p| whole(p, "id")));
    let state = piece.and_then(|p| obj(p, "state"));
    let at = state
        .as_ref()
        .map_or(Vector2::ZERO, |s| s.get("position").to());
    for v in [at.x, at.y] {
        w.write_float_range(v as f64, -8192., 8192., 20);
    }
    let mass = state.map_or(0., |s| s.get("mass").to::<f64>());
    w.write_bits((mass.round() as i64).clamp(0, (1 << 20) - 1), 20);
    PackedByteArray::from(w.bytes)
}
fn spawn(bridge: &mut Obj, world: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let peer = r.read_varint();
    let owner = r.read_varint();
    let piece = r.read_varint();
    let at = Vector2::new(
        r.read_float_range(-8192., 8192., 20) as f32,
        r.read_float_range(-8192., 8192., 20) as f32,
    );
    let mass = r.read_bits(20) as f64;
    if r.exhausted {
        return;
    }
    let Some(mut reg) = obj(bridge, "net").and_then(|n| obj(&n, "registry")) else {
        return;
    };
    let known = if REGISTRY.own(&reg) & 4 != 0 {
        reg.call("has", vslice![id]).booleanize()
    } else {
        reg.get("_by_id").to::<VarDictionary>().contains_key(id)
    };
    if known {
        return;
    }
    if piece == 0 {
        match_entity(bridge, id);
        return;
    }
    let monster = if CLIENT.own(bridge) & 64 != 0 {
        bridge
            .call("_ensure_monster", vslice![owner, ""])
            .try_to::<Obj>()
            .ok()
    } else {
        monster(world, owner).or_else(|| {
            if owner <= 0 {
                return None;
            }
            let added = world
                .call("add_player", vslice![owner, format!("Player {owner}")])
                .try_to::<Obj>()
                .ok()?;
            if !flag(&added, "ok") {
                return None;
            }
            obj(&added, "_value")
        })
    };
    let Some(monster) = monster else {
        return;
    };
    let Ok(body) = world
        .call("attach_piece", vslice![monster, at, mass, piece])
        .try_to::<Obj>()
    else {
        return;
    };
    let Some(identity) = build(bridge, &body, peer) else {
        return;
    };
    if !registration(bridge, identity, id)
        .is_some_and(|reply| reply.try_to::<Obj>().is_ok_and(|v| flag(&v, "ok")))
    {
        world.call("forget_piece", vslice![piece]);
        return;
    }
    bridge
        .get("_piece_of_net")
        .to::<VarDictionary>()
        .set(id, piece);
}
fn despawn(bridge: &mut Obj, world: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    if r.exhausted {
        return;
    }
    let Some(piece) = bridge.get("_piece_of_net").to::<VarDictionary>().remove(id) else {
        return;
    };
    let behaviour = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .remove(&piece)
        .and_then(|v| v.try_to::<Obj>().ok());
    remove(bridge, id, behaviour);
    world.call("forget_piece", vslice![piece]);
}
fn hello(bridge: &mut Obj, world: &mut Obj, r: &mut Reader) {
    let seed = r.read_varint();
    let rate = r.read_bits(8);
    let player = r.read_varint();
    let _peer = r.read_varint();
    let tick = r.read_bits(32);
    let size = Vector2::new(r.read_float32() as f32, r.read_float32() as f32);
    let url = read_text(r, 256);
    let layout = StringName::from(&read_text(r, 32));
    let Some(mut predicted) = make(bridge, "_predicted_type") else {
        return;
    };
    for key in ["rush_multiplier", "frost_multiplier"] {
        predicted.set(key, &r.read_float32().to_variant());
    }
    for key in ["split_cooldown_ticks", "eject_cooldown_ticks"] {
        predicted.set(key, &r.read_bits(16).to_variant());
    }
    for key in ["max_speed", "merge_delay_sec"] {
        predicted.set(key, &r.read_float32().to_variant());
    }
    if r.exhausted {
        return;
    }
    bridge.set("local_player_id", &player.to_variant());
    bridge.set("avatar_pack_url", &url.to_variant());
    world.set("tick_rate", &rate.to_variant());
    world.call("set_tick", vslice![tick]);
    world.call("adopt_world_size", vslice![size]);
    world.call("adopt_layout", vslice![layout]);
    world.call("adopt_field_seed", vslice![seed]);
    world.call("adopt_predicted", vslice![predicted]);
    bridge.emit_signal("hello_received", vslice![player]);
}
pub(super) fn event(bridge: &mut Obj, world: &Obj, kind: i64, r: &mut Reader) {
    let (mask, method) = match kind {
        0 => (1, "_apply_hello"),
        1 => (2, "_apply_join"),
        3 => (4, "_apply_spawn"),
        _ => (8, "_apply_despawn"),
    };
    if kind == 1 || CLIENT.own(bridge) & mask != 0 {
        let typed = as_reader(bridge, r.bytes);
        bridge.call(method, &[typed]);
        return;
    }
    let mut world = world.clone();
    match kind {
        0 => hello(bridge, &mut world, r),
        3 => spawn(bridge, &mut world, r),
        4 => despawn(bridge, &mut world, r),
        _ => {}
    }
}
fn send_hello(bridge: &Obj, peer: i64, player: i64) {
    let Some(world) = obj(bridge, "world") else {
        return;
    };
    let Some(field) = obj(&world, "field") else {
        return;
    };
    let Some(predicted) = obj(&world, "predicted") else {
        return;
    };
    let Some(clock) = obj(bridge, "net").and_then(|n| obj(&n, "clock")) else {
        return;
    };
    let mut w = Writer::new();
    w.write_varint(whole(&field, "_seed"));
    w.write_bits(whole(&world, "tick_rate"), 8);
    w.write_varint(player);
    w.write_varint(peer);
    w.write_bits(whole(&clock, "tick"), 32);
    let size = world.get("world_size").to::<Vector2>();
    for v in [size.x, size.y] {
        w.write_float32(v as f64);
    }
    write_text(
        &mut w,
        &bridge.get("avatar_pack_url").stringify().to_string(),
        256,
    );
    let layout =
        obj(&world, "layout").map_or_else(String::new, |l| l.get("id").stringify().to_string());
    write_text(&mut w, &layout, 32);
    for key in ["rush_multiplier", "frost_multiplier"] {
        w.write_float32(predicted.get(key).to());
    }
    for key in ["split_cooldown_ticks", "eject_cooldown_ticks"] {
        w.write_bits(whole(&predicted, key).clamp(0, 65535), 16);
    }
    for key in ["max_speed", "merge_delay_sec"] {
        w.write_float32(predicted.get(key).to());
    }
    tell(bridge, peer, 0, &PackedByteArray::from(w.bytes));
    if let Some(identity) = obj(bridge, "_match_identity") {
        tell(bridge, peer, 3, &spawn_body(&identity, None));
    }
}
fn roster(bridge: &mut Obj, peer: i64) {
    let Some(world) = obj(bridge, "world") else {
        return;
    };
    for monster in super::monsters(&world).iter_shared() {
        let body = bridge
            .call("_join_body", vslice![monster])
            .to::<PackedByteArray>();
        tell(bridge, peer, 1, &body);
    }
    let behaviours = bridge.get("_behaviours").to::<VarDictionary>();
    let pieces = world.get("_pieces").to::<VarDictionary>();
    let mut ids = pieces
        .keys_array()
        .iter_shared()
        .map(|v| v.to::<i64>())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    for id in ids {
        let piece = pieces.at(id);
        let Ok(piece) = piece.try_to::<Obj>() else {
            continue;
        };
        let Some(identity) = behaviours
            .get(whole(&piece, "id"))
            .and_then(|v| v.try_to::<Obj>().ok())
            .and_then(|b| obj(&b, "identity"))
        else {
            continue;
        };
        tell(bridge, peer, 3, &spawn_body(&identity, Some(&piece)));
    }
}
fn full_field(bridge: &Obj, peer: i64) {
    let Some(field) = obj(bridge, "world").and_then(|world| obj(&world, "field")) else {
        return;
    };
    let mut seed = Writer::new();
    seed.write_varint(whole(&field, "_seed"));
    tell(bridge, peer, 6, &PackedByteArray::from(seed.bytes));
    let mut ids = Vec::new();
    for (key, base) in [("food", 1), ("fruit", 2), ("items", 3)] {
        if let Some(scatter) = obj(&field, key) {
            ids.extend(
                scatter
                    .get("_alive")
                    .to::<VarDictionary>()
                    .keys_array()
                    .iter_shared()
                    .map(|v| base * 1_000_000 + v.to::<i64>()),
            );
        }
    }
    ids.extend(
        field
            .get("_planted")
            .to::<VarDictionary>()
            .keys_array()
            .iter_shared()
            .map(|v| 4_000_000 + v.to::<i64>()),
    );
    ids.sort_unstable();
    if !ids.is_empty() {
        super::send_field(bridge, &field, &ids, &[], Some(peer));
    }
}
fn admit(bridge: &mut Obj, peer: i64, id: i64) {
    if peer <= 0 {
        return;
    }
    let hooks = SERVER.own(bridge);
    if hooks & 2 != 0 {
        bridge.call("_admit", vslice![peer, id]);
        return;
    }
    let Some(mut net) = obj(bridge, "net") else {
        return;
    };
    let mut ready = bridge.get("_ready_peers").to::<VarDictionary>();
    let first = !ready.contains_key(peer);
    ready.set(peer, true);
    let known = if NET.own(&net) & 1 != 0 {
        net.call("peers", &[])
    } else {
        net.get("_peers")
    };
    if !known.call("has", vslice![peer]).booleanize() {
        if NET.own(&net) & 2 != 0 {
            net.call("add_peer", vslice![peer]);
        } else {
            peers::add_peer(&mut net, peer);
        }
    }
    if let Some(mut profile) = obj(bridge, "profile_link") {
        profile.call("peer_joined", vslice![peer]);
    }
    if hooks & 4 != 0 {
        bridge.call("_send_hello", vslice![peer, id]);
    } else {
        send_hello(bridge, peer, id);
    }
    if hooks & 8 != 0 {
        bridge.call("_send_roster", vslice![peer]);
    } else {
        roster(bridge, peer);
    }
    if hooks & 16 != 0 {
        bridge.call("_send_full_field", vslice![peer]);
    } else {
        full_field(bridge, peer);
    }
    if hooks & 32 != 0 {
        bridge.call("send_carry", vslice![id]);
    } else {
        super::events::carry(bridge, id);
    }
    if first {
        bridge.emit_signal("peer_admitted", vslice![peer, id]);
    }
}
fn request(bridge: &mut Obj, message: &Obj) {
    if !obj(bridge, "net").is_some_and(|n| flag(&n, "is_server")) {
        return;
    }
    let peer = whole(message, "sender_peer_id");
    let kind = whole(message, "kind");
    let seats = bridge.get("_player_of_peer").to::<VarDictionary>();
    if !seats.contains_key(peer) {
        if kind == 0 && peer > 0 {
            bridge
                .get("_ready_unseated")
                .to::<VarDictionary>()
                .set(peer, true);
        }
        return;
    }
    let id = seats.at(peer).to::<i64>();
    let body = message.get("body").to::<PackedByteArray>();
    let mut r = Reader::new(body.as_slice());
    match kind {
        0 => admit(bridge, peer, id),
        1 | 2 => {
            let typed = as_reader(bridge, body.as_slice());
            bridge.call(
                if kind == 1 {
                    "_apply_avatar"
                } else {
                    "_apply_loadout"
                },
                vslice![id, typed],
            );
        }
        3 => {
            let channel = StringName::from(&read_text(&mut r, 24));
            let text = read_text(&mut r, 160);
            if !r.exhausted {
                bridge.emit_signal("say_requested", vslice![peer, channel, text]);
            }
        }
        4 => {
            bridge.emit_signal("vote_requested", vslice![peer, read_text(&mut r, 40)]);
        }
        _ => {}
    }
}
pub(super) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    if handler.method_name().is_none_or(|n| n != "_on_request") {
        return false;
    }
    let Some(mut bridge) = handler.object() else {
        return false;
    };
    if !SERVER.extends(&bridge) || SERVER.own(&bridge) & 1 != 0 {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    if crate::net_packets::stock_name(&message)
        .is_none_or(|name| name.stringify() != "hungry.request")
    {
        return false;
    }
    request(&mut bridge, &message);
    true
}
#[godot_api(secondary)]
impl GSSimHungryNet {
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        request(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _admit(this: Gd<Self>, peer_id: i64, player_id: i64) {
        admit(&mut this.upcast(), peer_id, player_id);
    }
    #[func(gd_self)]
    fn _send_hello(this: Gd<Self>, peer_id: i64, player_id: i64) {
        send_hello(&this.upcast(), peer_id, player_id);
    }
    #[func(gd_self)]
    fn _send_full_field(this: Gd<Self>, peer_id: i64) {
        full_field(&this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _send_roster(this: Gd<Self>, peer_id: i64) {
        roster(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _build_piece_entity(this: Gd<Self>, piece: Obj, peer_id: i64) -> Option<Obj> {
        build(&mut this.upcast(), &piece, peer_id)
    }
    #[func(gd_self)]
    fn _mirror_match_entity(this: Gd<Self>, net_id: i64) -> Variant {
        match_entity(&mut this.upcast(), net_id).unwrap_or_default()
    }
    #[func(gd_self)]
    fn _release_piece_entity(this: Gd<Self>, piece_id: i64, announce: bool) -> i64 {
        release(&mut this.upcast(), piece_id, announce)
    }
    #[func(gd_self)]
    fn _on_piece_created(this: Gd<Self>, piece: Obj) {
        let mut bridge = this.upcast::<Object>();
        let owner = whole(&piece, "owner_id");
        let peer = if BRIDGE.own(&bridge) & 2 != 0 {
            bridge.call("peer_for_player", vslice![owner]).to()
        } else {
            lookup(&bridge, "_peer_of_player", owner)
        };
        let Some(identity) = build(&mut bridge, &piece, peer) else {
            return;
        };
        let Some(result) = registration(&bridge, identity.clone(), 0) else {
            return;
        };
        if !result.try_to::<Obj>().is_ok_and(|reply| flag(&reply, "ok")) {
            return;
        }
        bridge
            .get("_piece_of_net")
            .to::<VarDictionary>()
            .set(whole(&identity, "net_id"), whole(&piece, "id"));
        broadcast(&bridge, 3, &spawn_body(&identity, Some(&piece)));
    }
    #[func(gd_self)]
    fn _on_piece_destroyed(this: Gd<Self>, piece: Obj) {
        let mut bridge = this.upcast::<Object>();
        let id = whole(&piece, "id");
        release(&mut bridge, id, true);
        bridge.get("_behaviours").to::<VarDictionary>().remove(id);
    }
    #[func(gd_self)]
    fn _apply_hello(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut world) = obj(&bridge, "world") {
            reader
                .bind_mut()
                .cursor(|r| hello(&mut bridge, &mut world, r));
        }
    }
    #[func(gd_self)]
    fn _apply_spawn(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut world) = obj(&bridge, "world") {
            reader
                .bind_mut()
                .cursor(|r| spawn(&mut bridge, &mut world, r));
        }
    }
    #[func(gd_self)]
    fn _apply_despawn(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut world) = obj(&bridge, "world") {
            reader
                .bind_mut()
                .cursor(|r| despawn(&mut bridge, &mut world, r));
        }
    }
}
