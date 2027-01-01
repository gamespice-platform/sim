//! Admission sends the map before its objects and withholds disguises while hunters are blindfolded.
use super::{GSSimPhNet, Obj, ask, broadcast, clock, events::session, flag, num, obj, tell, whole};
use crate::prophunt::world::requests;
use crate::{
    gs_net::{arena_roster as roster, game_io, spectate},
    net_bits::stream::{GSSimNetReader, write_text},
    stock::Stock,
};
use godot::{classes::Json, prelude::*};
use gs_sim_snapshot::{Reader, Writer};
static BRIDGE: Stock = Stock::new(
    "ph_net_bridge.gd",
    &[
        "_admit",
        "_spectate_step",
        "_disguise_body",
        "_tell_every_disguise",
        "_is_hunter_peer",
        "_apply_hello",
        "_apply_join",
        "_apply_map",
        "_apply_toys",
        "_apply_round",
    ],
);
fn side(game: &Obj, id: i64) -> i64 {
    roster::table(game, "sides")
        .get(&roster::key(id))
        .map_or(0, |v| v.to())
}
fn join_body(bridge: &mut Obj, id: i64) -> PackedByteArray {
    let side = obj(bridge, "game").map_or(0, |game| side(&game, id));
    roster::join_body(bridge, id, side)
}
fn joined(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    if let Some((id, mut player, side)) = roster::joined(bridge, game, r) {
        roster::table(game, "sides").set(&roster::key(id), side);
        player.set("team", &side.to_variant());
        bridge.emit_signal("roster_changed", vslice![id]);
    }
}
fn hunter(bridge: &mut Obj, peer: i64) -> bool {
    if BRIDGE.own(bridge) & 16 != 0 {
        return bridge.call("_is_hunter_peer", vslice![peer]).booleanize();
    }
    obj(bridge, "game").is_some_and(|game| side(&game, roster::session(bridge, peer)) == 2)
}
fn disguise(bridge: &mut Obj, id: i64) -> PackedByteArray {
    if BRIDGE.own(bridge) & 4 != 0 {
        return bridge.call("_disguise_body", vslice![roster::key(id)]).to();
    }
    let Some(player) = obj(bridge, "game").and_then(|g| roster::player(&g, id)) else {
        return PackedByteArray::new();
    };
    let hidden = requests::disguised(&player);
    let wire = if hidden {
        obj(&player, "disguise").map_or_else(Variant::nil, |d| requests::wire(&d).to_variant())
    } else {
        Variant::nil()
    };
    let text = if wire.booleanize() {
        Json::stringify(&wire).to_string()
    } else {
        String::new()
    };
    let mut w = Writer::new();
    w.write_varint(id);
    write_text(&mut w, &text, 256);
    w.write_bits(i64::from(!hidden && obj(&player, "set_aside").is_some()), 1);
    PackedByteArray::from(w.bytes)
}
fn disguises(bridge: &mut Obj, peer: i64) {
    if BRIDGE.own(bridge) & 8 != 0 {
        bridge.call("_tell_every_disguise", vslice![peer]);
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    for id in roster::ids(bridge, "_behaviours") {
        if let Some(player) = roster::player(&game, id)
            && (requests::disguised(&player) || obj(&player, "set_aside").is_some())
        {
            let body = disguise(bridge, id);
            tell(bridge, peer, 13, &body);
        }
    }
}
fn phase_body(phase: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(phase.clamp(0, 7), 3);
    PackedByteArray::from(w.bytes)
}
fn announce_round(bridge: &Obj, number: i64, began: bool, winner: i64, why: &str) {
    let mut w = Writer::new();
    w.write_varint(number);
    w.write_bits(i64::from(began), 1);
    w.write_varint(winner.max(0));
    write_text(&mut w, why, 256);
    broadcast(bridge, 6, &PackedByteArray::from(w.bytes));
}
fn round(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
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
        if let Some(mut map) = obj(game, "map") {
            map.call("restore_all", &[]);
        }
    }
    bridge.emit_signal("round_changed", vslice![number, began, winner, why]);
}
fn hello(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let rate = r.read_bits(9);
    let tick = r.read_varint();
    let hide = r.read_float_range(0., 300., 14);
    let round = r.read_float_range(0., 1800., 15);
    let beacon = r.read_float_range(0., 10., 10);
    let taunt = r.read_float_range(0., 400., 12);
    let mut movement = PackedFloat32Array::new();
    for _ in 0..9 {
        movement.push(r.read_float32() as f32);
    }
    let hop = r.read_bits(1) != 0;
    if r.exhausted {
        return;
    }
    bridge.set("local_player_id", &id.to_variant());
    roster::rate(bridge, rate);
    roster::sync(bridge, tick);
    if let Some(mut cfg) = obj(game, "config") {
        for (name, value) in [
            ("hide_seconds", hide),
            ("round_seconds", round),
            ("beacon_period", beacon),
            ("taunt_range", taunt),
        ] {
            cfg.set(name, &value.to_variant());
        }
    }
    game.call("adopt_movement", vslice![movement, hop]);
    roster::claim(bridge);
    bridge.emit_signal("hello_received", vslice![id]);
}
pub(crate) fn admit(bridge: &mut Obj, peer: i64) {
    if BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("_admit", vslice![peer]);
        return;
    }
    let (Some(mut game), Some(clock_node)) = (
        obj(bridge, "game"),
        obj(bridge, "net").and_then(|n| obj(&n, "clock")),
    ) else {
        return;
    };
    let (Some(cfg), Some(id)) = (obj(&game, "config"), roster::ready(bridge, peer)) else {
        return;
    };
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_bits(whole(&game, "tick_rate"), 9);
    w.write_varint(whole(&clock_node, "tick"));
    w.write_float_range(crate::prophunt::world::clock::hide(&game), 0., 300., 14);
    w.write_float_range(crate::prophunt::world::clock::round(&game), 0., 1800., 15);
    w.write_float_range(num(&cfg, "beacon_period"), 0., 10., 10);
    w.write_float_range(num(&cfg, "taunt_range"), 0., 400., 12);
    for key in [
        "run_speed",
        "walk_speed_scale",
        "jump_height",
        "gravity",
        "air_accelerate",
        "accelerate",
        "friction",
        "stop_speed",
        "crouch_speed_scale",
    ] {
        w.write_float32(num(&cfg, key));
    }
    w.write_bits(i64::from(flag(&cfg, "auto_bunny_hop")), 1);
    tell(bridge, peer, 0, &PackedByteArray::from(w.bytes));
    let messages = bridge.get("_map_messages").to::<VarArray>();
    if !messages.is_empty() {
        for row in messages.iter_shared() {
            let row = row.to::<VarArray>();
            tell(bridge, peer, row.at(0).to(), &row.at(1).to());
        }
        let toys = bridge.get("_toys_body").to::<PackedByteArray>();
        if !toys.is_empty() {
            tell(bridge, peer, 18, &toys);
        }
        if let Some(weapon) = obj(bridge, "weapon_net") {
            super::weapons::snapshot(&weapon, peer, obj(&game, "weapon_layer"));
        }
        if let Some(mut map) = obj(&game, "map") {
            for index in map
                .call("broken_indices", &[])
                .to::<PackedInt32Array>()
                .as_slice()
            {
                let mut w = Writer::new();
                w.write_bits(i64::from(*index).clamp(0, 65535), 16);
                for _ in 0..3 {
                    w.write_float_range(0., -1., 1., 8);
                }
                w.write_bits(1, 1);
                tell(bridge, peer, 16, &PackedByteArray::from(w.bytes));
            }
        }
    }
    for id in roster::ids(bridge, "_behaviours") {
        let body = join_body(bridge, id);
        tell(bridge, peer, 2, &body);
    }
    let phase = whole(&game, "phase");
    if phase != 1 || !hunter(bridge, peer) {
        disguises(bridge, peer);
    }
    tell(bridge, peer, 7, &phase_body(phase));
    tell(bridge, peer, 5, &clock(bridge));
}
pub(super) fn request(bridge: &mut Obj, message: &Obj) {
    if !server(bridge) {
        return;
    }
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let peer = whole(message, "sender_peer_id");
    let id = roster::key(roster::session(bridge, peer));
    let bytes = message.get("body").to::<PackedByteArray>();
    let mut r = Reader::new(bytes.as_slice());
    match whole(message, "kind") {
        0 => admit(bridge, peer),
        1 => game_io::say(bridge, peer, &mut r),
        2 => {
            let raw = r.read_bits(2);
            if r.exhausted {
                return;
            }
            let direction = raw.min(2) - 1;
            if BRIDGE.own(bridge) & 2 != 0 {
                bridge.call("_spectate_step", vslice![peer, direction, raw == 3]);
            } else if let Some(body) = spectate::step(bridge, peer, direction, raw == 3) {
                tell(bridge, peer, 10, &body);
            }
        }
        3 | 4 => requests::queue(&mut game, &id, whole(message, "kind") == 4),
        7 => {
            requests::light(&mut game, &id);
        }
        5 => {
            let how = r.read_bits(4);
            if !r.exhausted {
                requests::turn(&mut game, &id, how);
            }
        }
        6 => {
            let taunt =
                StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
            if !r.exhausted {
                requests::taunt(&mut game, &id, &taunt);
            }
        }
        8 => {
            if let Some(mut layer) = obj(&game, "weapon_layer") {
                #[cfg(feature = "weapon")]
                crate::weapon_ticks::arena::throw(&mut layer, &id);
                #[cfg(not(feature = "weapon"))]
                layer.call("throw_for", vslice![id]);
            }
        }
        _ => {}
    }
}
pub(super) fn receive(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) -> bool {
    match kind {
        0 => hello(bridge, game, r),
        1 | 24 => roster::map_stream(bridge, game, r, kind == 24),
        2 => joined(bridge, game, r),
        3 => left(bridge, game, r),
        6 => round(bridge, game, r),
        13 => {
            let id = r.read_varint();
            let text = PackedByteArray::from(r.read_bytes(256)).get_string_from_utf8();
            let revealed = r.read_bits(1) != 0;
            if r.exhausted {
                return true;
            }
            let wire = if text.is_empty() {
                VarDictionary::new()
            } else {
                Json::parse_string(&text)
                    .try_to::<VarDictionary>()
                    .unwrap_or_default()
            };
            let player = roster::player(game, id);
            requests::apply(game, &roster::key(id), wire);
            if let Some(mut player) = player {
                let disguise = if revealed {
                    roster::make(bridge, "_disguise_type")
                } else {
                    None
                };
                player.set("set_aside", &disguise.to_variant());
            }
            bridge.emit_signal("disguise_received", vslice![id, revealed]);
        }
        18 => roster::read_toys(bridge, r),
        _ => return false,
    }
    true
}
fn server(bridge: &Obj) -> bool {
    obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"))
}
fn announce(bridge: &mut Obj, id: i64) {
    let body = join_body(bridge, id);
    broadcast(bridge, 2, &body);
    bridge.emit_signal("roster_changed", vslice![id]);
}
fn departed(bridge: &Obj, id: i64) {
    let mut w = Writer::new();
    w.write_varint(id);
    broadcast(bridge, 3, &PackedByteArray::from(w.bytes));
    bridge.clone().emit_signal("roster_changed", vslice![id]);
}
fn remove(bridge: &mut Obj, id: i64) {
    if roster::remove(bridge, id) {
        departed(bridge, id);
    }
}
fn left(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    if r.exhausted {
        return;
    }
    roster::release(bridge, id);
    game.call("remove_player", vslice![roster::key(id)]);
    bridge.emit_signal("roster_changed", vslice![id]);
}
#[godot_api(secondary)]
impl GSSimPhNet {
    #[func(gd_self)]
    fn peer_for_player(this: Gd<Self>, session_id: i64) -> i64 {
        roster::peer(&this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn player_for_peer(this: Gd<Self>, peer_id: i64) -> i64 {
        roster::session(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn add_player(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        display_name: GString,
    ) -> Option<Obj> {
        roster::add(&mut this.upcast(), peer_id, session_id, display_name)
    }
    #[func(gd_self)]
    fn remove_peer(this: Gd<Self>, peer_id: i64) {
        let mut bridge = this.upcast();
        roster::table(&bridge, "_ready_unseated").remove(peer_id);
        let id = roster::session(&bridge, peer_id);
        if id > 0 {
            remove(&mut bridge, id);
        }
    }
    #[func(gd_self)]
    fn remove_player(this: Gd<Self>, session_id: i64) {
        remove(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _on_player_added(this: Gd<Self>, id: StringName) {
        let mut bridge = this.upcast();
        if let Some(id) = roster::added(&mut bridge, &id) {
            announce(&mut bridge, id);
        }
    }
    #[func(gd_self)]
    fn _on_player_removed(this: Gd<Self>, id: StringName) {
        let mut bridge = this.upcast();
        let id = crate::gs_net::game_io::id(&GString::from(&id));
        if roster::table(&bridge, "_behaviours").contains_key(id) {
            roster::release(&mut bridge, id);
            departed(&bridge, id);
        }
    }
    #[func(gd_self)]
    fn _build_entity(this: Gd<Self>, player: Obj, peer_id: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_build_entity");
        roster::attach(&mut this.upcast(), &player, peer_id)
    }
    #[func(gd_self)]
    fn _unregister(this: Gd<Self>, net_id: i64) {
        let _entered = crate::stock::entered(&this, "_unregister");
        roster::unregister(&mut this.upcast(), net_id)
    }
    #[func(gd_self)]
    fn _release_entity(this: Gd<Self>, session_id: i64) {
        let _entered = crate::stock::entered(&this, "_release_entity");
        roster::release(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _admit(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_admit");
        admit(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _join_body(this: Gd<Self>, session_id: i64) -> PackedByteArray {
        let _entered = crate::stock::entered(&this, "_join_body");
        join_body(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _mirror_owner(this: Gd<Self>, session_id: i64) -> i64 {
        let _entered = crate::stock::entered(&this, "_mirror_owner");
        roster::owner(&mut this.upcast(), session_id)
    }
    #[func(gd_self)]
    fn _claim_local_player(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_claim_local_player");
        roster::claim(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _adopt_tick_rate(this: Gd<Self>, rate: i64) {
        roster::rate(&this.upcast(), rate)
    }
    #[func(gd_self)]
    fn _apply_join(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| joined(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn _apply_hello(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| hello(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn _apply_map(this: Gd<Self>, mut reader: Gd<GSSimNetReader>, in_parts: bool) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| roster::map_stream(&mut bridge, &mut game, r, in_parts));
        }
    }
    #[func(gd_self)]
    fn ask_ready(this: Gd<Self>) {
        super::ask(&this.upcast(), 0, &PackedByteArray::from(&[0u8][..]))
    }
    #[func(gd_self)]
    fn ask_say(this: Gd<Self>, channel_id: StringName, text: GString) {
        if !text.to_string().trim().is_empty() {
            let mut w = Writer::new();
            write_text(&mut w, &channel_id.to_string(), 24);
            write_text(&mut w, &text.to_string(), 200);
            super::ask(&this.upcast(), 1, &PackedByteArray::from(w.bytes));
        }
    }
    #[func(gd_self)]
    fn send_voice(this: Gd<Self>, payload: PackedByteArray) {
        let bridge = this.upcast();
        if obj(&bridge, "net").is_some_and(|net| !flag(&net, "is_server"))
            && let Some(mut link) = obj(&bridge, "link")
        {
            crate::gs_net::game_link::send(
                &mut link,
                crate::gs_net::game_link::Route::Voice,
                1,
                payload,
            );
        }
    }
    #[func(gd_self)]
    fn _weapon_used_by(this: Gd<Self>, times: i64, kind: i64, session_id: i64) {
        this.upcast::<Object>()
            .emit_signal("weapon_used_by", vslice![session_id, times, kind]);
    }
    #[func(gd_self)]
    fn add_bot(
        this: Gd<Self>,
        display_name: GString,
        #[opt(default = 0)] team: i64,
    ) -> Option<Obj> {
        roster::bot(&mut this.upcast(), display_name, team)
    }
    #[func(gd_self)]
    fn refresh_player(
        this: Gd<Self>,
        session_id: i64,
        display_name: GString,
        avatar: Option<Obj>,
    ) -> bool {
        let mut bridge = this.upcast();
        if !roster::refresh(&mut bridge, session_id, display_name, avatar) {
            return false;
        }
        announce(&mut bridge, session_id);
        true
    }
    #[func(gd_self)]
    fn _register_toys(this: Gd<Self>) {
        let mut bridge = this.upcast();
        if server(&bridge) {
            let body = roster::register_toys(&mut bridge);
            broadcast(&bridge, 18, &body);
        }
    }
    #[func(gd_self)]
    fn _toy_entity(this: Gd<Self>, toy: Option<Obj>, parent: Obj, net_id: i64) -> Option<Obj> {
        roster::toy(&mut this.upcast(), toy, parent, net_id)
    }
    #[func(gd_self)]
    fn _release_toys(this: Gd<Self>) {
        roster::release_toys(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _apply_toys(this: Gd<Self>, told: VarDictionary) {
        roster::apply_toys(
            &mut this.upcast(),
            told.at("map_id").to(),
            told.at("ids").to(),
        )
    }
    #[func(gd_self)]
    fn _pair_pending_toys(this: Gd<Self>) {
        roster::pair(&this.upcast())
    }
    #[func(gd_self)]
    fn _unpair_toys(this: Gd<Self>) {
        roster::unpair(&this.upcast())
    }
    #[func(gd_self)]
    fn toy_count(this: Gd<Self>) -> i64 {
        roster::toys(&this.upcast()).len() as i64
    }
    #[func(gd_self)]
    fn _on_world_rebuilt(this: Gd<Self>) {
        let mut bridge = this.upcast();
        if !server(&bridge) {
            return;
        }
        let Some(messages) = roster::map_packets(&bridge, 24) else {
            return;
        };
        bridge.set("_map_messages", &messages.to_variant());
        for value in messages.iter_shared() {
            let message = value.to::<VarArray>();
            broadcast(&bridge, message.at(0).to(), &message.at(1).to());
        }
        let body = roster::register_toys(&mut bridge);
        broadcast(&bridge, 18, &body);
    }
}

#[godot_api(secondary)]
impl GSSimPhNet {
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        request(&mut this.upcast(), &message)
    }
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        super::events::event(&mut this.upcast(), &message)
    }
    #[func(gd_self)]
    fn _on_round_began(this: Gd<Self>, number: i64, _layout_id: StringName) {
        announce_round(&this.upcast(), number, true, 0, "")
    }
    #[func(gd_self)]
    fn _on_round_over(this: Gd<Self>, number: i64, winner: i64, why: GString) {
        announce_round(&this.upcast(), number, false, winner, &why.to_string())
    }
    #[func(gd_self)]
    fn _on_phase_changed(this: Gd<Self>, phase: i64) {
        let mut bridge = this.upcast();
        broadcast(&bridge, 7, &phase_body(phase));
        if phase == 2 {
            for peer in roster::ids(&bridge, "_ready_peers") {
                if hunter(&mut bridge, peer) {
                    disguises(&mut bridge, peer);
                }
            }
        }
    }
    #[func(gd_self)]
    fn _on_disguise_changed(this: Gd<Self>, id: StringName) {
        let mut bridge = this.upcast();
        let body = disguise(&mut bridge, session(&id));
        let hide = obj(&bridge, "game").is_some_and(|game| whole(&game, "phase") == 1);
        for peer in roster::ids(&bridge, "_ready_peers") {
            if !hide || !hunter(&mut bridge, peer) {
                tell(&bridge, peer, 13, &body);
            }
        }
    }
    #[func(gd_self)]
    fn _is_hunter_peer(this: Gd<Self>, peer_id: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_is_hunter_peer");
        hunter(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _disguise_body(this: Gd<Self>, id: StringName) -> PackedByteArray {
        let _entered = crate::stock::entered(&this, "_disguise_body");
        disguise(&mut this.upcast(), session(&id))
    }
    #[func(gd_self)]
    fn _tell_every_disguise(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_tell_every_disguise");
        disguises(&mut this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _apply_round(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| round(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn ask_turn(this: Gd<Self>, how: i64) {
        let mut w = Writer::new();
        w.write_bits(how.clamp(0, 15), 4);
        ask(&this.upcast(), 5, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn ask_taunt(this: Gd<Self>, #[opt(default=&StringName::default())] taunt_id: StringName) {
        let mut w = Writer::new();
        write_text(&mut w, &taunt_id.to_string(), 64);
        ask(&this.upcast(), 6, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn ask_disguise(this: Gd<Self>) {
        ask(&this.upcast(), 3, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn ask_reveal(this: Gd<Self>) {
        ask(&this.upcast(), 4, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn ask_flashlight(this: Gd<Self>) {
        ask(&this.upcast(), 7, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn ask_drop_weapon(this: Gd<Self>) {
        ask(&this.upcast(), 8, &PackedByteArray::from(&[0u8][..]));
    }
}
