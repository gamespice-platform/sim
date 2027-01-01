//! Reliable AirDrift player and map state. The movement settings are copied before
//! a clock sync so the first prediction uses the authoritative tick period.
use super::{
    GSSimAirdriftNet, Obj, broadcast,
    events::{key, text},
    flag, obj, tell, whole,
};
use crate::{
    gs_net::arena_join as join,
    net_bits::stream::{GSSimNetReader, write_text},
    stock::Stock,
};
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
static BRIDGE: Stock = Stock::new(
    "airdrift_net_bridge.gd",
    &[
        "_apply_hello",
        "_apply_join",
        "_adopt_tick_rate",
        "_keep_up_through_slow_frames",
        "_apply_movement",
    ],
);
static WORLD: Stock = Stock::new(
    "airdrift_net_bridge_world.gd",
    &["_track_of", "_admit", "_on_movement_changed"],
);
static WIRE: Stock = Stock::new("airdrift_net_bridge_wire.gd", &["_join_body", "dress"]);
fn json(r: &mut Reader, max: i64) -> Variant {
    let text = text(r, max);
    if r.exhausted || text.is_empty() {
        return Variant::nil();
    }
    let mut parser = Json::new_gd();
    if parser.parse(&text) != godot::global::Error::OK {
        return Variant::nil();
    }
    parser.get_data()
}
fn avatar(bridge: &Obj, r: &mut Reader) -> Option<Obj> {
    let data = json(r, 4096).try_to::<VarDictionary>().ok()?;
    let result = obj(bridge, "_avatar_type")?
        .call("from_dict", vslice![data])
        .try_to::<Obj>()
        .ok()?;
    if !flag(&result, "ok") {
        return None;
    }
    obj(&result, "_value")
}
fn movement(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let Some(mut config) = obj(game, "config") else {
        return;
    };
    for field in config
        .get("MOVEMENT_FIELDS")
        .to::<Array<GString>>()
        .iter_shared()
    {
        let name = StringName::from(&field);
        let value = if config.get(&name).try_to::<bool>().is_ok() {
            (r.read_bits(1) != 0).to_variant()
        } else {
            r.read_float32().to_variant()
        };
        config.set(&name, &value);
    }
    let fingerprint = text(r, 32);
    game.call("apply_movement", &[]);
    if let Some(mut tunables) = obj(game, "tunables") {
        let ours = tunables.call("fingerprint", &[]).stringify();
        if ours != fingerprint {
            if let Some(mut log) = obj(bridge, "_log_type") {
                log.call(
                    "warn",
                    vslice![
                        "g2g.net",
                        "movement fingerprint disagrees with the server",
                        vdict! {"ours"=>&ours,"theirs"=>&fingerprint}
                    ],
                );
            }
        }
    }
}
fn hello(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let rate = r.read_bits(8);
    let id = r.read_varint();
    let _peer = r.read_varint();
    let tick = r.read_bits(32);
    let body = r.read_bytes(1024);
    if r.exhausted {
        return;
    }
    bridge.set("local_player_id", &id.to_variant());
    let hooks = BRIDGE.own(bridge);
    if hooks & 4 != 0 {
        bridge.call("_adopt_tick_rate", vslice![rate]);
    } else {
        join::rate(bridge, rate);
    }
    if hooks & 8 != 0 {
        bridge.call("_keep_up_through_slow_frames", &[]);
    } else {
        join::slow_frames(whole(game, "tick_rate"));
    }
    join::sync(bridge, tick);
    if hooks & 16 != 0 {
        if let Some(mut factory) = obj(bridge, "_reader_type") {
            let reader = factory.call("new", vslice![PackedByteArray::from(body)]);
            bridge.call("_apply_movement", &[reader]);
        }
    } else {
        movement(bridge, game, &mut Reader::new(&body));
    }
    bridge.emit_signal("hello_received", vslice![id]);
}
fn track_number(r: &mut Reader) -> i64 {
    let short = r.read_bits(4);
    if short == 15 { r.read_bits(31) } else { short }
}
fn put_track(w: &mut Writer, track: i64) {
    if !(0..1 << 31).contains(&track) {
        w.write_bits(0, 4);
    } else if track < 15 {
        w.write_bits(track, 4);
    } else {
        w.write_bits(15, 4);
        w.write_bits(track, 31);
    }
}
pub(super) fn track(bridge: &mut Obj, game: &Obj, id: &Variant) -> i64 {
    if WORLD.own(bridge) & 1 != 0 {
        return bridge.call("_track_of", vslice![*id]).to();
    }
    join::player(game, id)
        .and_then(|p| obj(&p, "timer"))
        .map_or(0, |t| whole(&t, "track"))
}
pub(super) fn join_body(bridge: &mut Obj, id: i64) -> PackedByteArray {
    if WIRE.own(bridge) & 1 != 0 {
        return bridge.call("_join_body", vslice![id]).to();
    }
    let Some(behaviour) = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return PackedByteArray::new();
    };
    let (Some(player), Some(identity)) = (obj(&behaviour, "player"), obj(&behaviour, "identity"))
    else {
        return PackedByteArray::new();
    };
    let style = obj(&player, "timer_style")
        .map_or_else(|| StringName::from("normal"), |s| s.get("id").to());
    let peer = bridge
        .get("_peer_of_player")
        .to::<VarDictionary>()
        .get(id)
        .map_or(0, |v| v.to::<i64>());
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(peer);
    w.write_varint(whole(&identity, "net_id"));
    write_text(
        &mut w,
        &player.get("display_name").stringify().to_string(),
        64,
    );
    w.write_bits(join::style_index(bridge, &style), 5);
    put_track(
        &mut w,
        obj(&player, "timer").map_or(0, |t| whole(&t, "track")),
    );
    let document = obj(&player, "rig")
        .and_then(|rig| obj(&rig, "avatar"))
        .map_or_else(String::new, |mut a| {
            Json::stringify(&a.call("to_dict", &[])).to_string()
        });
    write_text(&mut w, &document, 4096);
    PackedByteArray::from(w.bytes)
}
fn join_player(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let peer = r.read_varint();
    let net_id = r.read_varint();
    let name = text(r, 64);
    let style = r.read_bits(5);
    let track = track_number(r);
    let avatar = avatar(bridge, r);
    if r.exhausted {
        return;
    }
    let key = key(id);
    let record = join::record(game, &key);
    if let Some(mut player) = join::player(game, &key) {
        player.set("display_name", &name.to_variant());
        if let Some(avatar) = avatar
            && let Some(mut rig) = obj(&player, "rig")
        {
            rig.call(
                "dress",
                vslice![
                    avatar,
                    game.get("avatar_schema"),
                    game.get("avatar_catalogue")
                ],
            );
        }
    } else {
        let mine = id == whole(bridge, "local_player_id");
        let Ok(mut player) = game
            .call("add_player", vslice![key, name, mine, avatar])
            .try_to::<Obj>()
        else {
            return;
        };
        player.set("sampler", &Variant::nil());
        if id == 900000001 {
            if let Some(mut timers) = obj(game, "timers") {
                timers.call("remove_player", vslice![record]);
            }
            player.set("timer", &Variant::nil());
        }
        if !join::register(bridge, &player, peer, net_id) {
            game.call("remove_player", vslice![key]);
            return;
        }
    }
    let style = join::style(bridge, style);
    game.call("set_player_style", vslice![key, style]);
    if let Some(mut timers) = obj(game, "timers") {
        timers.call("set_player_track", vslice![record, track]);
    }
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn rules(bridge: &mut Obj, r: &mut Reader) {
    let Ok(data) = json(r, 12288).try_to::<VarDictionary>() else {
        return;
    };
    let mut commands = VarArray::new();
    if let Some(rows) = data
        .get("commands")
        .and_then(|v| v.try_to::<VarArray>().ok())
    {
        for row in rows.iter_shared() {
            let Ok(pair) = row.try_to::<VarArray>() else {
                continue;
            };
            if pair.len() >= 2 {
                commands
                    .push(&varray![&pair.at(0).stringify(), &pair.at(1).stringify()].to_variant());
            }
        }
    }
    let enabled = |key: &str| data.get(key).is_none_or(|v| v.booleanize());
    let out = vdict! {"ok"=>true,"flashlight"=>enabled("flashlight"),"thirdperson"=>enabled("thirdperson"),"commands"=>&commands};
    bridge.emit_signal("rules_received", vslice![out]);
}
pub(super) fn event(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) {
    let hooks = BRIDGE.own(bridge);
    let method = match kind {
        0 if hooks & 1 != 0 => Some("_apply_hello"),
        1 if hooks & 2 != 0 => Some("_apply_join"),
        3 if hooks & 16 != 0 => Some("_apply_movement"),
        _ => None,
    };
    if let Some(method) = method {
        if let Some(mut factory) = obj(bridge, "_reader_type") {
            let reader = factory.call("new", vslice![PackedByteArray::from(r.bytes)]);
            bridge.call(method, &[reader]);
        }
        return;
    }
    match kind {
        0 => hello(bridge, game, r),
        1 => join_player(bridge, game, r),
        2 => {
            let id = r.read_varint();
            join::release(bridge, id);
            game.call("remove_player", vslice![key(id)]);
            bridge.emit_signal("roster_changed", vslice![id]);
        }
        3 => movement(bridge, game, r),
        4 => {
            let payload = json(r, 4096).try_to::<VarDictionary>().unwrap_or_default();
            super::transfer::receive(bridge, payload);
        }
        14 => rules(bridge, r),
        15 => {
            let rows = json(r, 32768).try_to::<VarArray>().unwrap_or_default();
            let mut list = VarArray::new();
            for item in rows.iter_shared() {
                if item
                    .try_to::<VarDictionary>()
                    .is_ok_and(|row| row.contains_key("id"))
                {
                    list.push(&item);
                }
            }
            bridge.emit_signal("maps_received", vslice![list]);
        }
        25 => {
            if let Some(mut clip) = obj(bridge, "_clip_type") {
                let decoded = clip.call("unpack", vslice![PackedByteArray::from(r.bytes)]);
                if let Ok(view) = decoded.try_to::<VarDictionary>()
                    && view.get("ok").is_some_and(|v| v.booleanize())
                {
                    bridge.emit_signal(
                        "killview_received",
                        vslice![view.at("clip"), view.at("info")],
                    );
                }
            }
        }
        29 => {
            bridge.emit_signal(
                "zones_chunk_received",
                vslice![PackedByteArray::from(r.bytes)],
            );
        }
        _ => {}
    }
}
pub(super) fn request(
    bridge: &mut Obj,
    game: &mut Obj,
    kind: i64,
    peer: i64,
    id: i64,
    key: &Variant,
    r: &mut Reader,
) {
    match kind {
        2 => {
            let track = r.read_varint();
            if !(0..1 << 31).contains(&track) {
                return;
            }
            let Some(mut timers) = obj(game, "timers") else {
                return;
            };
            if timers
                .call("set_player_track", vslice![join::record(game, key), track])
                .booleanize()
            {
                game.call("spawn_player", vslice![*key]);
                let body = join_body(bridge, id);
                broadcast(bridge, 1, &body);
            }
        }
        3 => {
            if let Some(avatar) = avatar(bridge, r)
                && join::player(game, key).is_some()
            {
                super::scene::dress(bridge, id, &avatar);
            }
        }
        7 => {
            let data = json(r, 256).try_to::<VarDictionary>().unwrap_or_default();
            super::transfer::reply(bridge, peer, data);
        }
        _ => {}
    }
}
fn movement_body(bridge: &Obj, config: &mut Obj) -> Vec<u8> {
    config.call("snap_movement", &[]);
    let mut w = Writer::new();
    for field in config
        .get("MOVEMENT_FIELDS")
        .to::<Array<GString>>()
        .iter_shared()
    {
        let value = config.get(&StringName::from(&field));
        if let Ok(active) = value.try_to::<bool>() {
            w.write_bits(i64::from(active), 1);
        } else {
            w.write_float32(value.to());
        }
    }
    if let Some(mut factory) = obj(bridge, "_movement_type") {
        let tunables = factory.call("tunables_for", vslice![*config]);
        if let Ok(mut tunables) = tunables.try_to::<Obj>() {
            let value = tunables.call("fingerprint", &[]).stringify();
            write_text(&mut w, &value.to_string(), 32);
        }
    }
    w.bytes
}
fn rules_body(bridge: &mut Obj) -> PackedByteArray {
    let mut rules = bridge.call("rules_body", &[]).to::<VarDictionary>();
    let mut commands = rules
        .get("commands")
        .and_then(|c| c.try_to::<VarArray>().ok())
        .unwrap_or_default();
    let mut data = Json::stringify(&rules.to_variant()).to_string();
    while data.len() > 12288 && !commands.is_empty() {
        commands.pop();
        rules.set("commands", &commands);
        data = Json::stringify(&rules.to_variant()).to_string();
    }
    let mut w = Writer::new();
    write_text(&mut w, &data, 12288);
    PackedByteArray::from(w.bytes)
}
pub(super) fn admit(bridge: &mut Obj, peer: i64) {
    if WORLD.own(bridge) & 2 != 0 {
        bridge.call("_admit", vslice![peer]);
        return;
    }
    let Some((id, _)) = join::ready(bridge, peer) else {
        return;
    };
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let Some(clock) = obj(bridge, "net").and_then(|n| obj(&n, "clock")) else {
        return;
    };
    let Some(mut config) = obj(&game, "config") else {
        return;
    };
    let mut packet = Writer::new();
    packet.write_bits(whole(&game, "tick_rate"), 8);
    packet.write_varint(id);
    packet.write_varint(peer);
    packet.write_bits(whole(&clock, "tick"), 32);
    packet.write_bytes(&movement_body(bridge, &mut config));
    let hello = PackedByteArray::from(packet.bytes);
    tell(bridge, peer, 0, &hello);
    let players = bridge.get("_behaviours").to::<VarDictionary>().keys_array();
    for key in players.iter_shared() {
        let body = join_body(bridge, key.to());
        tell(bridge, peer, 1, &body);
    }
    for key in players.iter_shared() {
        super::timers::timer(bridge, key.to(), peer);
    }
    let clock = bridge.get("clock_fn").to::<Callable>();
    if clock.is_valid() {
        let body = super::events::clock(&clock.call(&[]).to::<VarDictionary>());
        tell(bridge, peer, 10, &body);
    }
    tell(bridge, peer, 14, &rules_body(bridge));
    for (method, kind) in [("standing_of", 13), ("stage_reference", 21)] {
        let rows = game
            .call(method, vslice![key(id)])
            .to::<godot::builtin::AnyDictionary>();
        if !rows.is_empty() {
            let body = if kind == 13 {
                super::timers::standing(id, &rows)
            } else {
                super::timers::stage(id, &rows)
            };
            tell(bridge, peer, kind, &body);
        }
    }
    for hunter in bridge
        .get("_hunter_nets")
        .to::<VarDictionary>()
        .values_array()
        .iter_shared()
    {
        let Ok(hunter) = hunter.try_to::<Obj>() else {
            continue;
        };
        let (Some(identity), Some(mut npc)) = (obj(&hunter, "identity"), obj(&hunter, "npc"))
        else {
            continue;
        };
        if !npc.call("is_alive", &[]).booleanize() {
            continue;
        }
        let Some(def) = obj(&npc, "def") else {
            continue;
        };
        let at = npc.call("position", &[]);
        let position = at.to::<Vector3>();
        let mut w = Writer::new();
        w.write_varint(whole(&identity, "net_id"));
        write_text(&mut w, &def.get("id").stringify().to_string(), 64);
        w.write_vec3_range([position.x, position.y, position.z], -65536., 65536., 28);
        tell(bridge, peer, 11, &PackedByteArray::from(w.bytes));
    }
    if let Some(mut weapons) = obj(bridge, "weapon_net") {
        static WEAPONS: Stock = Stock::new("airdrift_weapon_net.gd", &["send_snapshot"]);
        if WEAPONS.own(&weapons) != 0 {
            weapons.call("send_snapshot", vslice![peer, game.get("weapon_layer")]);
        } else {
            super::weapons::snapshot(&weapons, peer, obj(&game, "weapon_layer"));
        }
    }
    super::transfer::peer(bridge, peer, true);
    let ready = bridge.get("peer_ready_fn").to::<Callable>();
    if ready.is_valid() {
        ready.call(vslice![peer]);
    }
}
#[godot_api(secondary)]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        let bridge = this.upcast::<Object>();
        if !obj(&bridge, "net").is_some_and(|n| !flag(&n, "is_server"))
            || crate::net_packets::stock_name(&message).is_none_or(|n| n.stringify() != "g2g.event")
        {
            return;
        }
        let body = message.get("body").to::<PackedByteArray>();
        super::events::receive(
            bridge,
            whole(&message, "kind"),
            &mut Reader::new(body.as_slice()),
        );
    }
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        let mut bridge = this.upcast::<Object>();
        if !obj(&bridge, "net").is_some_and(|n| flag(&n, "is_server"))
            || crate::net_packets::stock_name(&message)
                .is_none_or(|n| n.stringify() != "g2g.request")
        {
            return;
        }
        super::requests::request(&mut bridge, &message);
    }
    #[func(gd_self)]
    fn broadcast_rules(this: Gd<Self>) {
        let mut bridge = this.upcast::<Object>();
        if obj(&bridge, "net").is_some_and(|n| flag(&n, "is_server")) {
            let body = rules_body(&mut bridge);
            broadcast(&bridge, 14, &body);
        }
    }
    #[func(gd_self)]
    fn _on_movement_changed(this: Gd<Self>, mut config: Obj) {
        let bridge = this.upcast::<Object>();
        let body = movement_body(&bridge, &mut config);
        broadcast(&bridge, 3, &PackedByteArray::from(body));
    }
    #[func(gd_self)]
    fn _admit(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_admit");
        admit(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _style_index(this: Gd<Self>, id: StringName) -> i64 {
        let _entered = crate::stock::entered(&this, "_style_index");
        join::style_index(&mut this.upcast(), &id)
    }
    #[func(gd_self)]
    fn _style_id(this: Gd<Self>, index: i64) -> StringName {
        let _entered = crate::stock::entered(&this, "_style_id");
        join::style(&mut this.upcast(), index)
    }
    #[func(gd_self)]
    fn _build_entity(this: Gd<Self>, player: Obj, peer_id: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_build_entity");
        join::build(&mut this.upcast(), &player, peer_id)
    }
    #[func(gd_self)]
    fn _release_entity(this: Gd<Self>, session_id: i64) {
        let _entered = crate::stock::entered(&this, "_release_entity");
        join::release(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _join_body(this: Gd<Self>, session_id: i64) -> PackedByteArray {
        let _entered = crate::stock::entered(&this, "_join_body");
        join_body(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _adopt_tick_rate(this: Gd<Self>, rate: i64) {
        join::rate(&this.upcast(), rate)
    }
    #[func(gd_self)]
    fn _keep_up_through_slow_frames(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        if let Some(game) = obj(&bridge, "game")
            && obj(&bridge, "net").is_some_and(|n| !flag(&n, "is_server"))
        {
            join::slow_frames(whole(&game, "tick_rate"));
        }
    }
    #[func(gd_self)]
    fn _apply_hello(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| hello(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn _apply_join(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| join_player(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn _apply_movement(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| movement(&mut bridge, &mut game, r));
        }
    }
}
