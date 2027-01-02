//! Deathrun's reliable roster and course transfer. A late joiner sees the course,
//! its toys, the players and already fired traps in that order.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{CHANNEL, clock, driver, events, m};
use crate::{
    game_frame::{num, obj},
    gs_net::{arena_roster as roster, game_io, spectate},
    net_bits::stream::{GSSimNetReader, write_text},
    net_glue::{flag, whole},
    stock::Stock,
};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
static BRIDGE: Stock = Stock::new(
    "dr_net_bridge.gd",
    &[
        "_admit",
        "_clock_body",
        "_apply_hello",
        "_apply_stage",
        "_apply_join",
        "_read_toys",
        "_register_toys",
        "clear_toys",
        "_build_toy_entity",
    ],
);
fn ask(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    CHANNEL.ask(bridge, kind, body)
}
fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    CHANNEL.broadcast(bridge, kind, body)
}
fn join_body(bridge: &mut Obj, id: i64) -> PackedByteArray {
    roster::join_side(bridge, id)
}
fn joined(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    roster::joined_side(bridge, game, r)
}
fn hello(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let rate = r.read_bits(9);
    let tick = r.read_varint();
    let countdown = r.read_varint() as f64 / 1000.;
    let round = r.read_varint() as f64 / 1000.;
    if r.exhausted {
        return;
    }
    bridge.set("local_player_id", &id.to_variant());
    roster::rate(bridge, rate);
    roster::sync(bridge, tick);
    if let Some(mut cfg) = obj(game, "config") {
        cfg.set("countdown_seconds", &countdown.to_variant());
        cfg.set("round_seconds", &round.to_variant());
    }
    roster::claim(bridge);
    bridge.emit_signal("hello_received", vslice![id]);
}
fn stage(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let bytes = PackedByteArray::from(r.read_bytes(65552));
    if r.exhausted || bytes.is_empty() {
        return;
    }
    let Some(mut codec) = obj(bridge, "DrCourseDoc") else {
        return;
    };
    let Ok(result) = codec.call("decode", vslice![bytes]).try_to::<Obj>() else {
        return;
    };
    if !flag(&result, "ok") {
        return;
    }
    if game
        .call("build_stage", vslice![result.get("value")])
        .try_to::<Obj>()
        .is_ok_and(|built| flag(&built, "ok"))
    {
        bridge.emit_signal("stage_received", vslice![roster::level(game)]);
    }
}
fn world(bridge: &mut Obj) {
    if !server(bridge) {
        return;
    }
    let Some(stage) = obj(bridge, "game").and_then(|g| obj(&g, "stage")) else {
        return;
    };
    let doc = stage.get("doc");
    if !doc.booleanize() {
        return;
    }
    let Some(mut codec) = obj(bridge, "DrCourseDoc") else {
        return;
    };
    let Ok(bytes) = codec
        .call("encode", vslice![doc])
        .try_to::<PackedByteArray>()
    else {
        return;
    };
    let mut w = Writer::new();
    w.write_bytes(bytes.as_slice());
    let body = PackedByteArray::from(w.bytes);
    bridge.set("_stage_body", &body.to_variant());
    broadcast(bridge, 1, &body);
    if BRIDGE.own(bridge) & 64 != 0 {
        bridge.call("_register_toys", &[]);
    } else {
        let toys = roster::register_toys(bridge);
        broadcast(bridge, 16, &toys);
    }
}
pub(crate) fn admit(bridge: &mut Obj, peer: i64) {
    let hooks = BRIDGE.own(bridge);
    if hooks & 1 != 0 {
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
    w.write_varint((num(&cfg, "countdown_seconds") * 1000.).round().max(0.) as i64);
    w.write_varint(
        (game.call("round_limit", &[]).to::<f64>() * 1000.)
            .round()
            .max(0.) as i64,
    );
    CHANNEL.tell(bridge, peer, 0, &PackedByteArray::from(w.bytes));
    for (field, kind) in [("_stage_body", 1), ("_toys_body", 16)] {
        let payload = bridge.get(field).to::<PackedByteArray>();
        if !payload.is_empty() {
            CHANNEL.tell(bridge, peer, kind, &payload);
        }
    }
    if let Some(weapon) = obj(bridge, "weapon_net") {
        events::snapshot(&weapon, peer, obj(&game, "weapon_layer"));
    }
    for id in roster::ids(bridge, "_behaviours") {
        let body = join_body(bridge, id);
        CHANNEL.tell(bridge, peer, 2, &body);
    }
    if let Some(stage) = obj(&game, "stage") {
        let pressed = roster::table(&game, "pressed_by");
        for (index, tick) in stage
            .get("fired")
            .to::<PackedInt32Array>()
            .as_slice()
            .iter()
            .copied()
            .enumerate()
        {
            if tick < 0 {
                continue;
            }
            let index = index as i64;
            let by = pressed
                .get(index)
                .map_or(0, |v| crate::gs_net::game_io::id(&v.stringify()));
            let mut w = Writer::new();
            w.write_varint(index);
            w.write_varint(i64::from(tick));
            w.write_varint(by.max(0));
            CHANNEL.tell(bridge, peer, 14, &PackedByteArray::from(w.bytes));
        }
    }
    let mut phase = Writer::new();
    phase.write_bits(whole(&game, "phase").clamp(0, 7), 3);
    CHANNEL.tell(bridge, peer, 7, &PackedByteArray::from(phase.bytes));
    let body = if hooks & 2 != 0 {
        bridge.call("_clock_body", &[]).to()
    } else {
        clock(bridge)
    };
    CHANNEL.tell(bridge, peer, 5, &body);
}
pub(super) fn receive(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) {
    match kind {
        0 => hello(bridge, game, r),
        1 => stage(bridge, game, r),
        2 => joined(bridge, game, r),
        16 => roster::read_toys(bridge, r),
        _ => {}
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimDrBridge {
    base: Base<Node>,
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
#[godot_api]
impl GSSimDrBridge {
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
    fn ask_ready(this: Gd<Self>) {
        ask(&this.upcast(), 0, &PackedByteArray::from(&[0u8][..]))
    }
    #[func(gd_self)]
    fn ask_say(this: Gd<Self>, channel_id: StringName, text: GString) {
        if !text.to_string().trim().is_empty() {
            let mut w = Writer::new();
            write_text(&mut w, &channel_id.to_string(), 24);
            write_text(&mut w, &text.to_string(), 200);
            ask(&this.upcast(), 1, &PackedByteArray::from(w.bytes));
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
            broadcast(&bridge, 16, &body);
        }
    }
    #[func(gd_self)]
    fn _build_toy_entity(
        this: Gd<Self>,
        toy: Option<Obj>,
        parent: Obj,
        net_id: i64,
    ) -> Option<Obj> {
        roster::toy(&mut this.upcast(), toy, parent, net_id)
    }
    #[func(gd_self)]
    fn clear_toys(this: Gd<Self>) {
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
        roster::toy_count(&this.upcast())
    }
    #[func(gd_self)]
    fn _on_world_rebuilt(this: Gd<Self>) {
        world(&mut this.upcast())
    }
}
#[godot_api(secondary)]
impl GSSimDrBridge {
    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        game_io::outgoing(&this.upcast(), peer_id, payload, delivery);
    }
    #[func(gd_self)]
    fn receive_event(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        game_io::message(&this.upcast(), 1, payload)
    }
    #[func(gd_self)]
    fn receive_request(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        game_io::message(&this.upcast(), peer_id, payload)
    }
    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        game_io::snapshot(&this.upcast(), payload)
    }
    #[func(gd_self)]
    fn receive_input(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        let bridge = this.upcast();
        let Some(net) = driver(&bridge) else {
            return crate::gs_net::moderation::fail("forbidden", "No native match code.", "")
                .to_variant();
        };
        net.bind().receive_input(
            obj(&bridge, "net"),
            roster::table(&bridge, "_player_of_peer"),
            peer_id,
            payload,
            4,
        )
    }
    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        m::voice(&this.upcast(), peer_id, payload)
    }
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, mut message: Obj) {
        events::receive(this.upcast(), &mut message)
    }
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        events::request(this.upcast(), &message)
    }
    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        broadcast(&this.upcast(), kind, &body)
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        CHANNEL.tell(&this.upcast(), peer_id, kind, &body)
    }
    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        ask(&this.upcast(), kind, &body)
    }
    #[func(gd_self)]
    fn _clock_body(this: Gd<Self>) -> PackedByteArray {
        clock(&this.upcast())
    }
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast();
        if let Some(net) = driver(&bridge) {
            net.bind().server_tick(bridge, tick, 32, 5);
        }
    }
    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast();
        if let Some(net) = driver(&bridge) {
            net.bind().ensure_ticked(bridge, tick);
        }
    }
    #[func(gd_self)]
    fn client_tick(
        this: Gd<Self>,
        tick: i64,
        command: Option<Obj>,
        #[opt(default = 0)] slot: i64,
        #[opt(default = false)] use_key: bool,
        #[opt(default = false)] aim: bool,
    ) {
        let mut bridge = this.upcast();
        let Some(net) = driver(&bridge) else { return };
        let Some(command) = command.or_else(|| roster::make(&bridge, "_fps_command")) else {
            return;
        };
        let held = varray![slot, use_key, aim];
        bridge.set("_held", &held.to_variant());
        net.bind().client_tick(
            bridge,
            tick,
            command,
            5,
            held,
            PackedInt64Array::from(&[2, 3][..]),
        );
    }
    #[func(gd_self)]
    fn _apply_stage(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| stage(&mut bridge, &mut game, r));
        }
    }
    #[func(gd_self)]
    fn _read_toys(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader
            .bind_mut()
            .cursor(|r| roster::read_toys(&mut this.upcast(), r));
    }
    #[func(gd_self)]
    fn ask_flashlight(this: Gd<Self>) {
        ask(&this.upcast(), 4, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn ask_drop_weapon(this: Gd<Self>) {
        ask(&this.upcast(), 5, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn ask_roam(this: Gd<Self>) {
        ask(&this.upcast(), 3, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn ask_spectate(this: Gd<Self>, direction: i64) {
        ask(&this.upcast(), 2, &spectate::ask(direction, false));
    }
    #[func(gd_self)]
    fn announce_armed(this: Gd<Self>, player_id: StringName, weapon_id: StringName) {
        events::armed(&this.upcast(), 9, player_id, weapon_id);
    }
    #[func(gd_self)]
    fn notice(this: Gd<Self>, peer_id: i64, text: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        CHANNEL.tell(&this.upcast(), peer_id, 10, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        let bridge = this.upcast();
        CHANNEL.tell(
            &bridge,
            peer_id,
            11,
            &crate::gs_net::chat::write(&bridge, &wire),
        );
    }
}
