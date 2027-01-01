//! Reliable game rosters. An identity is always registered after its behaviour;
//! departure removes both before the game can emit a second LEAVE.
use super::{arena_join as join, moderation, peers, registry};
use crate::{
    game_frame::obj,
    net_bits::stream::write_text,
    net_glue::{flag, whole},
    stock::Stock,
};
use godot::{
    builtin::AnyArray,
    classes::{Json, Node3D},
    prelude::*,
};
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
static NET: Stock = Stock::new("gs_net_manager.gd", &["remove_peer", "peers"]);
static REG: Stock = Stock::new("gs_net_registry.gd", &["unregister"]);
static PH: Stock = Stock::new(
    "ph_net_bridge.gd",
    &[
        "_build_entity",
        "_release_entity",
        "_unregister",
        "_join_body",
        "_admit",
        "_mirror_owner",
        "_claim_local_player",
    ],
);
static HS: Stock = Stock::new(
    "hs_net_bridge_state.gd",
    &[
        "_build_entity",
        "_release_entity",
        "_unregister",
        "_join_body",
        "_admit",
        "_mirror_owner",
        "_claim_local_player",
    ],
);
static MM: Stock = Stock::new(
    "mm_net_bridge_entities.gd",
    &[
        "_build_entity",
        "_release_entity",
        "_unregister",
        "_join_body",
        "_admit",
        "_mirror_owner",
        "_claim_local_player",
    ],
);
static DR: Stock = Stock::new(
    "dr_net_bridge.gd",
    &[
        "_build_entity",
        "_release_entity",
        "_unregister",
        "_join_body",
        "_admit",
        "_mirror_owner",
        "_claim_local_player",
    ],
);
pub(crate) fn stock(bridge: &Obj) -> &'static Stock {
    if PH.extends(bridge) {
        &PH
    } else if HS.extends(bridge) {
        &HS
    } else if MM.extends(bridge) {
        &MM
    } else {
        &DR
    }
}
pub(crate) fn table(bridge: &Obj, name: &str) -> VarDictionary {
    bridge.get(name).to()
}
pub(crate) fn key(id: i64) -> StringName {
    StringName::from(format!("u{id}").as_str())
}
pub(crate) fn player(game: &Obj, id: i64) -> Option<Obj> {
    join::player(game, &key(id).to_variant())
}
pub(crate) fn peer(bridge: &Obj, id: i64) -> i64 {
    table(bridge, "_peer_of_player")
        .get(id)
        .map_or(0, |v| v.to())
}
pub(crate) fn session(bridge: &Obj, peer: i64) -> i64 {
    table(bridge, "_player_of_peer")
        .get(peer)
        .map_or(0, |v| v.to())
}
pub(crate) fn ids(bridge: &Obj, name: &str) -> Vec<i64> {
    table(bridge, name)
        .keys_array()
        .iter_shared()
        .map(|key| key.to::<i64>())
        .collect()
}
pub(crate) fn make(bridge: &Obj, key: &str) -> Option<Obj> {
    obj(bridge, key)?.call("new", &[]).try_to().ok()
}
pub(crate) fn attach(bridge: &mut Obj, player: &Obj, peer: i64) -> Option<Obj> {
    let stock = stock(bridge);
    if stock.own(bridge) & 1 != 0 {
        return bridge
            .call("_build_entity", vslice![*player, peer])
            .try_to()
            .ok();
    }
    let mut body = player.clone().try_cast::<Node>().ok()?;
    let script = match stock.file() {
        "ph_net_bridge.gd" => "PhPlayerNet",
        "hs_net_bridge_state.gd" => "HsPlayerNet",
        "mm_net_bridge_entities.gd" => "MmPlayerNet",
        _ => "DrPlayerNet",
    };
    let mut behaviour = make(bridge, script)?;
    let mut identity = make(bridge, "_identity_type")?;
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("player", &player.to_variant());
    behaviour.set("bridge", &bridge.to_variant());
    body.add_child(&behaviour.clone().try_cast::<Node>().ok()?);
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &peer.to_variant());
    identity.set("authority", &2i64.to_variant());
    let hidden = matches!(stock.file(), "ph_net_bridge.gd" | "hs_net_bridge_state.gd");
    identity.set("always_relevant", &(!hidden).to_variant());
    if hidden {
        identity.set("interest_linger_sec", &0f64.to_variant());
    }
    body.add_child(&identity.clone().try_cast::<Node>().ok()?);
    let id = super::game_io::id(&player.get("player_id").stringify());
    table(bridge, "_behaviours").set(id, &behaviour);
    if matches!(stock.file(), "ph_net_bridge.gd" | "dr_net_bridge.gd") {
        let cb = Callable::from_object_method(bridge, "_weapon_used_by").bind(vslice![id]);
        behaviour.connect("weapon_used", &cb);
    }
    Some(identity)
}
pub(crate) fn unregister(bridge: &mut Obj, id: i64) {
    if stock(bridge).own(bridge) & 4 != 0 {
        bridge.call("_unregister", vslice![id]);
        return;
    }
    if let Some(mut reg) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) {
        if REG.own(&reg) != 0 {
            reg.call("unregister", vslice![id]);
        } else {
            registry::unregister(&mut reg, id);
        }
        if flag(bridge, "_in_server_tick") {
            bridge
                .get("_unregistered_in_tick")
                .call("append", vslice![id]);
        }
    }
}
pub(crate) fn release(bridge: &mut Obj, id: i64) {
    if stock(bridge).own(bridge) & 2 != 0 {
        bridge.call("_release_entity", vslice![id]);
        return;
    }
    let Some(behaviour) = table(bridge, "_behaviours")
        .remove(id)
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(Gd::is_instance_valid)
    else {
        return;
    };
    if let Some(identity) = obj(&behaviour, "identity") {
        unregister(bridge, whole(&identity, "net_id"));
    }
}
pub(crate) fn remove(bridge: &mut Obj, id: i64) -> bool {
    if !table(bridge, "_behaviours").contains_key(id) {
        return false;
    }
    let peer = peer(bridge, id);
    let was_ready = table(bridge, "_ready_peers").contains_key(peer);
    table(bridge, "_player_of_peer").remove(peer);
    table(bridge, "_peer_of_player").remove(id);
    table(bridge, "_ready_peers").remove(peer);
    release(bridge, id);
    if let Some(mut game) = obj(bridge, "game") {
        game.call("remove_player", vslice![key(id)]);
    }
    if peer > 0
        && let Some(mut net) = obj(bridge, "net")
    {
        let hooks = NET.own(&net);
        let known = if hooks & 2 != 0 {
            net.call("peers", &[])
        } else {
            net.get("_peers")
        };
        if was_ready && known.call("has", vslice![peer]).booleanize() {
            if hooks & 1 != 0 {
                net.call("remove_peer", vslice![peer]);
            } else {
                peers::remove(&net, peer);
            }
        }
        if let Some(mut interest) = obj(&net, "interest") {
            interest.call("forget_peer", vslice![peer]);
        }
    }
    true
}
pub(crate) fn add(bridge: &mut Obj, peer: i64, id: i64, name: GString) -> Option<Obj> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return moderation::fail("forbidden", "Only the server adds players.", "");
    }
    let mut game = obj(bridge, "game")?;
    if peer > 0 {
        table(bridge, "_player_of_peer").set(peer, id);
        table(bridge, "_peer_of_player").set(id, peer);
    }
    let player = game.call("add_player", vslice![key(id), name]);
    if player.is_nil() {
        table(bridge, "_player_of_peer").remove(peer);
        table(bridge, "_peer_of_player").remove(id);
        return moderation::fail("state", "The game refused the player.", "");
    }
    if peer > 0 && table(bridge, "_ready_unseated").remove(peer).is_some() {
        if stock(bridge).file() == "ph_net_bridge.gd" {
            #[cfg(all(feature = "seek", feature = "brain"))]
            super::prop_hunt::roster::admit(bridge, peer);
        } else if stock(bridge).file() == "hs_net_bridge_state.gd" {
            #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
            crate::hide_seek_port::net::roster::admit(bridge, peer);
        } else if MM.extends(bridge) {
            #[cfg(all(feature = "brain", feature = "doors", feature = "crowd"))]
            crate::murder::net::roster::admit(bridge, peer);
        } else if DR.extends(bridge) {
            #[cfg(all(
                feature = "deathrun",
                feature = "motor",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            crate::deathrun_port::net::roster::admit(bridge, peer);
        } else {
            bridge.call("_admit", vslice![peer]);
        }
    }
    moderation::success(player)
}
pub(crate) fn bot(bridge: &mut Obj, name: GString, team: i64) -> Option<Obj> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return None;
    }
    let mut game = obj(bridge, "game")?;
    let id = whole(bridge, "_next_bot_session");
    bridge.set("_next_bot_session", &(id + 1).to_variant());
    let mut player = game
        .call("add_player", vslice![key(id), name, team])
        .try_to::<Obj>()
        .ok()?;
    player.set("is_bot", &true.to_variant());
    Some(player)
}
pub(crate) fn added(bridge: &mut Obj, name: &StringName) -> Option<i64> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return None;
    }
    let id = super::game_io::id(&GString::from(name));
    if key(id) != *name || table(bridge, "_behaviours").contains_key(id) {
        return None;
    }
    let game = obj(bridge, "game")?;
    let mut player = player(&game, id)?;
    let identity = attach(bridge, &player, peer(bridge, id))?;
    let registered = join::register_body(bridge, identity, 0)?
        .try_to::<Obj>()
        .ok()?;
    if !flag(&registered, "ok") {
        return None;
    }
    if obj(&player, "avatar").is_none()
        && let Ok(cb) = bridge.get("avatar_fn").try_to::<Callable>()
        && cb.is_valid()
    {
        let value = cb.call(vslice![id]);
        static AVATAR: Stock = Stock::new("gs_avatar.gd", &[]);
        if value
            .try_to::<Obj>()
            .is_ok_and(|avatar| AVATAR.extends(&avatar))
        {
            player.set("avatar", &value);
        }
    }
    Some(id)
}
pub(crate) fn refresh(bridge: &mut Obj, id: i64, name: GString, avatar: Option<Obj>) -> bool {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"))
        || !table(bridge, "_behaviours").contains_key(id)
    {
        return false;
    }
    let Some(mut player) = obj(bridge, "game").and_then(|game| player(&game, id)) else {
        return false;
    };
    if !name.is_empty() {
        player.set("display_name", &name.to_variant());
    }
    player.set("avatar", &avatar.to_variant());
    true
}
pub(crate) fn owner(bridge: &mut Obj, id: i64) -> i64 {
    if stock(bridge).own(bridge) & 32 != 0 {
        return bridge.call("_mirror_owner", vslice![id]).to();
    }
    if id == 0 || whole(bridge, "local_player_id") != id {
        return 0;
    }
    obj(bridge, "net").map_or(0, |net| whole(&net, "local_peer_id").max(0))
}
pub(crate) fn claim(bridge: &mut Obj) {
    if stock(bridge).own(bridge) & 64 != 0 {
        bridge.call("_claim_local_player", &[]);
        return;
    }
    let owner = owner(bridge, whole(bridge, "local_player_id"));
    join::claim(bridge, owner);
}
pub(crate) fn avatar(bridge: &Obj, text: &GString) -> Option<Obj> {
    if text.is_empty() {
        return None;
    }
    let data = Json::parse_string(text).try_to::<VarDictionary>().ok()?;
    let mut factory = obj(bridge, "_avatar_type")?;
    let result = factory
        .call("from_dict", vslice![data])
        .try_to::<Obj>()
        .ok()?;
    if !flag(&result, "ok") {
        return None;
    }
    obj(&result, "_value")
}
pub(crate) fn write_avatar(w: &mut Writer, player: &Obj) {
    let data = obj(player, "avatar").map_or_else(String::new, |mut avatar| {
        Json::stringify(&avatar.call("to_dict", &[])).to_string()
    });
    write_text(w, &data, 1024);
}
pub(crate) fn join_body(bridge: &mut Obj, id: i64, side: i64) -> PackedByteArray {
    if stock(bridge).own(bridge) & 8 != 0 {
        return bridge.call("_join_body", vslice![id]).to();
    }
    let Some(behaviour) = table(bridge, "_behaviours")
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return PackedByteArray::new();
    };
    let (Some(identity), Some(player)) = (obj(&behaviour, "identity"), obj(&behaviour, "player"))
    else {
        return PackedByteArray::new();
    };
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(whole(&identity, "net_id"));
    write_text(
        &mut w,
        &player.get("display_name").stringify().to_string(),
        64,
    );
    w.write_varint(side.max(0));
    write_avatar(&mut w, &player);
    PackedByteArray::from(w.bytes)
}
pub(crate) fn joined(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) -> Option<(i64, Obj, i64)> {
    let id = r.read_varint();
    let net_id = r.read_varint();
    let name = PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8();
    let side = r.read_varint();
    let text = PackedByteArray::from(r.read_bytes(1024)).get_string_from_utf8();
    if r.exhausted {
        return None;
    }
    let mut player = if let Some(mut player) = player(game, id) {
        player.set("display_name", &name.to_variant());
        player
    } else {
        let mut player = game
            .call("add_player", vslice![key(id), name, side])
            .try_to::<Obj>()
            .ok()?;
        player.set("sampler", &Variant::nil());
        player.set("samples_input", &false.to_variant());
        let owner = owner(bridge, id);
        let identity = attach(bridge, &player, owner)?;
        let result = join::register_body(bridge, identity, net_id)?
            .try_to::<Obj>()
            .ok()?;
        if !flag(&result, "ok") {
            return None;
        }
        player
    };
    player.set("avatar", &avatar(bridge, &text).to_variant());
    Some((id, player, side))
}
pub(crate) fn ready(bridge: &mut Obj, peer: i64) -> Option<i64> {
    let (id, _) = join::ready(bridge, peer)?;
    if PH.extends(bridge) || DR.extends(bridge) {
        notify_profile(bridge, peer);
    }
    Some(id)
}
pub(crate) fn rate(bridge: &Obj, rate: i64) {
    join::rate(bridge, rate)
}
pub(crate) fn sync(bridge: &Obj, tick: i64) {
    join::sync(bridge, tick)
}
pub(crate) fn level(game: &Obj) -> StringName {
    static DR_GAME: Stock = Stock::new("dr_game.gd", &[]);
    let world = if DR_GAME.extends(game) {
        "stage"
    } else {
        "map"
    };
    obj(game, world).map_or_else(StringName::default, |mut map| map.call("id", &[]).to())
}
pub(crate) fn unlink(node: Obj) {
    if let Ok(mut node) = node.try_cast::<Node>()
        && let Some(mut parent) = node.get_parent()
    {
        parent.remove_child(&node);
        node.queue_free();
    }
}
pub(crate) fn toys(bridge: &Obj) -> AnyArray {
    bridge.get("_toy_nets").to()
}
pub(crate) fn toy(bridge: &mut Obj, toy: Option<Obj>, parent: Obj, id: i64) -> Option<Obj> {
    let mut parent = parent.try_cast::<Node>().ok()?;
    let mut behaviour = make(bridge, "_toy_type")?;
    let mut identity = make(bridge, "_identity_type")?;
    let mut holder = None;
    if toy
        .as_ref()
        .is_none_or(|toy| toy.instance_id() != parent.instance_id())
    {
        let mut node = Node3D::new_alloc();
        node.set_name(&format!("Toy{}", toys(bridge).len()));
        parent.add_child(&node);
        holder = Some(node.upcast::<Node>());
    }
    let at = holder.as_mut().unwrap_or(&mut parent);
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("toy", &toy.to_variant());
    at.add_child(&behaviour.clone().try_cast::<Node>().ok()?);
    let server = obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"));
    let deathrun = DR.extends(bridge);
    if server && !deathrun {
        crate::body_mirror::pull_one(&mut behaviour);
    }
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &0i64.to_variant());
    identity.set("authority", &0i64.to_variant());
    let always = MM.extends(bridge);
    if !deathrun {
        identity.set("always_relevant", &always.to_variant());
    }
    if !always && !deathrun {
        identity.set("interest_linger_sec", &0f64.to_variant());
    }
    at.add_child(&identity.clone().try_cast::<Node>().ok()?);
    if !join::register_body(bridge, identity.clone(), id)
        .is_some_and(|r| r.try_to::<Obj>().is_ok_and(|result| flag(&result, "ok")))
    {
        unlink(behaviour);
        unlink(identity);
        if let Some(holder) = holder {
            unlink(holder.upcast());
        }
        return None;
    }
    if server && deathrun {
        static TOY: Stock = Stock::new("dr_toy_net.gd", &["_net_simulate", "pull"]);
        if TOY.own(&behaviour) & 2 != 0 {
            behaviour.call("pull", &[]);
        } else {
            crate::body_mirror::pull_one(&mut behaviour);
        }
        if TOY.own(&behaviour) & 1 == 0 {
            bridge.get("_toy_pull").call("append", vslice![behaviour]);
        }
    }
    bridge.get("_toy_nets").call("append", vslice![behaviour]);
    Some(behaviour)
}
pub(crate) fn release_toys(bridge: &mut Obj) {
    for v in toys(bridge).iter_shared() {
        let Ok(behaviour) = v.try_to::<Obj>() else {
            continue;
        };
        if !behaviour.is_instance_valid() {
            continue;
        }
        let parent = behaviour
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|n| n.get_parent());
        if let Some(identity) = obj(&behaviour, "identity") {
            let id = whole(&identity, "net_id");
            if obj(bridge, "net")
                .and_then(|net| obj(&net, "registry"))
                .is_some_and(|reg| table(&reg, "_by_id").contains_key(id))
            {
                unregister(bridge, id);
            }
            unlink(identity);
        }
        unlink(behaviour);
        if let Some(parent) = parent
            && parent
                .get_parent()
                .is_some_and(|p| p.to_variant() == bridge.get("_toy_holder"))
        {
            unlink(parent.upcast());
        }
    }
    bridge.get("_toy_nets").call("clear", &[]);
    if DR.extends(bridge) {
        bridge.get("_toy_pull").call("clear", &[]);
    }
}
pub(crate) fn unpair(bridge: &Obj) {
    for row in toys(bridge).iter_shared() {
        if let Ok(mut behaviour) = row.try_to::<Obj>()
            && behaviour.is_instance_valid()
        {
            behaviour.set("toy", &Variant::nil());
        }
    }
}
pub(crate) fn pair(bridge: &Obj) {
    if obj(bridge, "net").is_none_or(|net| flag(&net, "is_server")) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let group = obj(&game, if DR.extends(bridge) { "stage" } else { "map" })
        .and_then(|map| obj(&map, "toys"))
        .filter(|_| {
            (!DR.extends(bridge) && bridge.get("_toys_map").to::<StringName>().is_empty())
                || level(&game).to_variant() == bridge.get("_toys_map")
        });
    for (index, row) in toys(bridge).iter_shared().enumerate() {
        let Ok(mut behaviour) = row.try_to::<Obj>() else {
            continue;
        };
        let value = group.as_ref().map_or_else(Variant::nil, |box_| {
            box_.clone().call("toy", vslice![index as i64])
        });
        behaviour.set("toy", &value);
    }
}
pub(crate) fn apply_toys(bridge: &mut Obj, level: StringName, ids: PackedInt64Array) {
    if obj(bridge, "net").is_none_or(|net| flag(&net, "is_server")) {
        return;
    }
    release_toys(bridge);
    let holder = obj(bridge, "_toy_holder").unwrap_or_else(|| {
        let mut holder = Node3D::new_alloc();
        holder.set_name("ToyMirrors");
        if let Ok(mut parent) = bridge.clone().try_cast::<Node>() {
            parent.add_child(&holder);
        }
        bridge.set("_toy_holder", &holder.to_variant());
        holder.upcast()
    });
    bridge.set("_toys_map", &level.to_variant());
    for &id in ids.as_slice() {
        toy(bridge, None, holder.clone(), id);
    }
    pair(bridge);
}
/// Murder Mystery and Hide-n-Seek send the level after the ids, and a reader takes a message without one.
fn level_last(bridge: &Obj) -> bool {
    MM.extends(bridge) || HS.extends(bridge)
}
pub(crate) fn read_toys(bridge: &mut Obj, r: &mut Reader) {
    let last = level_last(bridge);
    let text = |r: &mut Reader| {
        StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8())
    };
    let mut level = StringName::default();
    if !last {
        level = text(r);
    }
    let n = r.read_varint();
    if !(0..=256).contains(&n) {
        return;
    }
    let mut ids = PackedInt64Array::new();
    for _ in 0..n {
        ids.push(r.read_varint());
    }
    if last && !r.exhausted && r.end - r.bit_pos >= 8 {
        level = text(r);
    }
    if !r.exhausted {
        apply_toys(bridge, level, ids);
    }
}
pub(crate) fn register_toys(bridge: &mut Obj) -> PackedByteArray {
    let Some(game) = obj(bridge, "game") else {
        return PackedByteArray::new();
    };
    release_toys(bridge);
    let mut ids = Vec::new();
    if let Some(group) = obj(&game, if DR.extends(bridge) { "stage" } else { "map" })
        .and_then(|map| obj(&map, "toys"))
    {
        for row in group.get("toys").to::<AnyArray>().iter_shared() {
            let Ok(body) = row.try_to::<Obj>() else { break };
            let Some(behaviour) = toy(bridge, Some(body.clone()), body, 0) else {
                break;
            };
            if let Some(identity) = obj(&behaviour, "identity") {
                ids.push(whole(&identity, "net_id"));
            }
        }
    }
    let mut w = Writer::new();
    let last = level_last(bridge);
    if !last {
        write_text(&mut w, &level(&game).to_string(), 64);
    }
    w.write_varint(ids.len() as i64);
    for id in ids {
        w.write_varint(id.max(0));
    }
    if last {
        write_text(&mut w, &level(&game).to_string(), 64);
    }
    let bytes = PackedByteArray::from(w.bytes);
    bridge.set("_toys_body", &bytes.to_variant());
    bytes
}
/// A map that is dropped says so: a client a format behind gets no map and a line, not a map with holes.
fn map_warn(text: &str, more: &VarDictionary) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        log.call("warn", vslice!["net", text, *more]);
    }
}
pub(crate) fn map_packets(bridge: &Obj, part: i64) -> Option<VarArray> {
    let map = obj(bridge, "game").and_then(|g| obj(&g, "map"))?;
    let doc = map.get("doc");
    if !doc.booleanize() {
        return None;
    }
    let mut codec = obj(bridge, "_map_doc_type")?;
    let encoded = codec
        .call("encode", vslice![doc])
        .try_to::<PackedByteArray>()
        .ok()?;
    let mut messages = VarArray::new();
    let chunks = encoded.len().div_ceil(60000);
    if chunks <= 1 {
        let mut w = Writer::new();
        w.write_bytes(encoded.as_slice());
        messages.push(&varray![1i64, &PackedByteArray::from(w.bytes)].to_variant());
    } else {
        for (index, chunk) in encoded.as_slice().chunks(60000).enumerate() {
            let mut w = Writer::new();
            w.write_varint(index as i64);
            w.write_varint(chunks as i64);
            w.write_varint(encoded.len() as i64);
            w.write_bytes(chunk);
            messages.push(&varray![part, &PackedByteArray::from(w.bytes)].to_variant());
        }
    }
    Some(messages)
}

pub(crate) fn notify_profile(bridge: &Obj, peer: i64) {
    if let Some(mut profile) = obj(bridge, "profile_link") {
        profile.call("peer_joined", vslice![peer]);
    }
}
#[cfg(any(
    feature = "deathrun",
    all(feature = "brain", feature = "doors", feature = "crowd")
))]
pub(crate) fn door_snapshot(
    bridge: &Obj,
    game: &Obj,
    channel: &super::match_link::Channel,
    peer: i64,
    kind: i64,
) {
    let Some(mut doors) = obj(game, "map").and_then(|map| obj(&map, "doors")) else {
        return;
    };
    let rows = doors.get("doors").to::<AnyArray>();
    for (index, row) in rows.iter_shared().enumerate() {
        let Ok(row) = row.try_to::<VarDictionary>() else {
            continue;
        };
        let since = row.at("since").to::<i64>();
        if since < 0 {
            continue;
        }
        let index = index as i64;
        let mut w = Writer::new();
        w.write_varint(index);
        w.write_bits(
            i64::from(crate::round_use::is_open(&mut doors, index, &row)),
            1,
        );
        w.write_bits(i64::from(row.at("flip").booleanize()), 1);
        w.write_varint(since);
        channel.tell(bridge, peer, kind, &PackedByteArray::from(w.bytes));
    }
}
pub(crate) fn map_stream(bridge: &mut Obj, game: &mut Obj, r: &mut Reader, parts: bool) {
    if !parts {
        let bytes = PackedByteArray::from(r.read_bytes(65552));
        if !r.exhausted && !bytes.is_empty() {
            bridge.set("_map_next", &0i64.to_variant());
            build_map(bridge, game, bytes);
        }
        return;
    }
    let index = r.read_varint();
    let count = r.read_varint();
    let total = r.read_varint();
    let bytes = PackedByteArray::from(r.read_bytes(65552));
    if r.exhausted || index < 0 || index >= count || total <= 0 || bytes.is_empty() {
        return;
    }
    if index == 0 {
        bridge.set("_map_next", &0i64.to_variant());
        bridge.set("_map_count", &count.to_variant());
        bridge.set("_map_total", &total.to_variant());
        bridge.set("_map_joined", &PackedByteArray::new().to_variant());
    }
    if index != whole(bridge, "_map_next")
        || count != whole(bridge, "_map_count")
        || total != whole(bridge, "_map_total")
    {
        let expected = whole(bridge, "_map_next");
        bridge.set("_map_next", &(-1i64).to_variant());
        map_warn(
            "a map piece arrived out of order; the map is dropped",
            &vdict! {"index"=>index,"expected"=>expected,"count"=>count},
        );
        return;
    }
    let mut joined = bridge.get("_map_joined").to::<PackedByteArray>();
    joined.extend_array(&bytes);
    bridge.set("_map_next", &(index + 1).to_variant());
    if index + 1 < count {
        bridge.set("_map_joined", &joined.to_variant());
        return;
    }
    bridge.set("_map_next", &0i64.to_variant());
    if joined.len() as i64 != total {
        bridge.set("_map_joined", &joined.to_variant());
        map_warn(
            "a map's pieces do not add up; the map is dropped",
            &vdict! {"bytes"=>joined.len() as i64,"expected"=>total},
        );
        return;
    }
    bridge.set("_map_joined", &PackedByteArray::new().to_variant());
    build_map(bridge, game, joined);
}
pub(crate) fn build_map(bridge: &mut Obj, game: &mut Obj, bytes: PackedByteArray) {
    let Some(mut codec) = obj(bridge, "_map_doc_type") else {
        return;
    };
    let Ok(decoded) = codec.call("decode", vslice![bytes]).try_to::<Obj>() else {
        return;
    };
    if !flag(&decoded, "ok") {
        let error = obj(&decoded, "error");
        let told = |name: &str| error.as_ref().map(|e| e.get(name)).unwrap_or_default();
        map_warn(
            "the server sent a map this build cannot build",
            &vdict! {"why"=>&told("message"),"detail"=>&told("detail")},
        );
        return;
    }
    if game
        .call("build_map", vslice![decoded.get("value")])
        .try_to::<Obj>()
        .is_ok_and(|result| flag(&result, "ok"))
    {
        bridge.emit_signal("map_received", vslice![level(game)]);
    }
}
#[cfg(any(
    feature = "deathrun",
    all(feature = "brain", feature = "doors", feature = "crowd")
))]
pub(crate) fn send_map(bridge: &Obj, peer: i64, channel: &super::match_link::Channel) {
    for row in bridge.get("_map_messages").to::<VarArray>().iter_shared() {
        let message = row.to::<VarArray>();
        channel.tell(bridge, peer, message.at(0).to(), &message.at(1).to());
    }
}
pub(crate) fn toy_count(bridge: &Obj) -> i64 {
    let server = obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"));
    toys(bridge)
        .iter_shared()
        .filter_map(|value| value.try_to::<Obj>().ok())
        .filter(|body| body.is_instance_valid() && (server || obj(body, "toy").is_some()))
        .count() as i64
}
pub(crate) fn join_side(bridge: &mut Obj, id: i64) -> PackedByteArray {
    let side = obj(bridge, "game")
        .and_then(|game| table(&game, "sides").get(&key(id)))
        .map_or(0, |v| v.to());
    join_body(bridge, id, side)
}
pub(crate) fn joined_side(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    if let Some((id, mut player, side)) = joined(bridge, game, r) {
        table(game, "sides").set(&key(id), side);
        player.set("team", &side.to_variant());
        bridge.emit_signal("roster_changed", vslice![id]);
    }
}
pub(crate) fn round(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let number = r.read_varint();
    let began = r.read_bits(1) != 0;
    let winner = r.read_varint();
    let why = PackedByteArray::from(r.read_bytes(256)).get_string_from_utf8();
    if r.exhausted {
        return;
    }
    game.set("round_number", &number.to_variant());
    if began {
        for key in ["phase_elapsed", "seek_elapsed"] {
            game.set(key, &0f64.to_variant());
        }
        if let Some(mut doors) = obj(game, "map").and_then(|map| obj(&map, "doors")) {
            reset_doors(&mut doors);
        }
    }
    bridge.emit_signal("round_changed", vslice![number, began, winner, why]);
}

#[cfg(feature = "doors")]
fn set_door(doors: &Obj, index: i64, row: &VarDictionary) {
    if let Ok(mut state) = doors
        .get("_state")
        .try_to::<Gd<crate::door_state::GSSimDoorState>>()
    {
        state.bind_mut().set_state(
            index,
            row.at("open").booleanize(),
            row.at("flip").booleanize(),
            row.at("since").to(),
            row.at("ticks").to(),
        );
    }
}
pub(crate) fn reset_doors(doors: &mut Obj) {
    static HS: Stock = Stock::new("hs_doors.gd", &["reset", "_state_sync"]);
    static MM: Stock = Stock::new("mm_doors.gd", &["reset", "_state_sync"]);
    #[cfg(feature = "doors")]
    if HS.extends(doors) && HS.own(doors) == 0 || MM.extends(doors) && MM.own(doors) == 0 {
        for (index, row) in doors
            .get("doors")
            .to::<AnyArray>()
            .iter_shared()
            .enumerate()
        {
            let mut row = row.to::<VarDictionary>();
            row.set("open", &row.at("spec").to::<VarDictionary>().at("open"));
            row.set("since", -1i64);
            row.set("flip", false);
            set_door(doors, index as i64, &row);
        }
        return;
    }
    doors.call("reset", &[]);
}
#[cfg(feature = "doors")]
pub(crate) fn apply_door(game: &mut Obj, index: i64, open: bool, flip: bool, tick: i64) -> bool {
    let Some(mut doors) = obj(game, "map").and_then(|map| obj(&map, "doors")) else {
        return false;
    };
    let rows = doors.get("doors").to::<AnyArray>();
    if index < 0 || index >= rows.len() as i64 {
        return false;
    }
    static HS: Stock = Stock::new("hs_game_play.gd", &["apply_door"]);
    static MM: Stock = Stock::new("mm_game_use.gd", &["apply_door"]);
    if !(HS.extends(game) && HS.own(game) == 0 || MM.extends(game) && MM.own(game) == 0) {
        game.call("apply_door", vslice![index, open, flip, tick]);
        return true;
    }
    static HSD: Stock = Stock::new("hs_doors.gd", &["apply", "_state_sync"]);
    static MMD: Stock = Stock::new("mm_doors.gd", &["apply", "_state_sync"]);
    if !(HSD.extends(&doors) && HSD.own(&doors) == 0 || MMD.extends(&doors) && MMD.own(&doors) == 0)
    {
        doors.call("apply", vslice![index, open, flip, tick]);
        return true;
    }
    let mut row = rows.at(index as usize).to::<VarDictionary>();
    row.set("open", open);
    row.set("flip", flip);
    row.set("since", tick);
    set_door(&doors, index, &row);
    true
}
