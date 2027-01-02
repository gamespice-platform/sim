//! Murder Mystery's role data stays private. Public JOIN carries only a
//! bystander side, even for a reconnect after the draw.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{CHANNEL, GSSimMmBridge, Obj, clock, events};
use crate::{
    game_frame::{num, obj},
    gs_net::arena_roster as roster,
    net_bits::stream::{GSSimNetReader, write_text},
    net_glue::{flag, whole},
    stock::Stock,
};
use godot::{classes::CharacterBody3D, prelude::*};
use gs_sim_snapshot::{Reader, Writer};
static BRIDGE: Stock = Stock::new(
    "mm_net_bridge.gd",
    &[
        "_admit",
        "_send_map",
        "_clock_body",
        "_tell_role",
        "_adopt_side",
    ],
);
fn ask(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    CHANNEL.ask(bridge, kind, body)
}
fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    CHANNEL.broadcast(bridge, kind, body)
}
fn join_body(bridge: &mut Obj, id: i64) -> PackedByteArray {
    let side = obj(bridge, "game")
        .and_then(|game| roster::table(&game, "sides").get(&roster::key(id)))
        .map_or(0, |v| v.to::<i64>());
    roster::join_body(bridge, id, i64::from(side > 0))
}
fn joined(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    if let Some((id, _, side)) = roster::joined(bridge, game, r) {
        if BRIDGE.own(bridge) & 16 != 0 {
            bridge.call("_adopt_side", vslice![roster::key(id), side]);
        } else {
            events::side(bridge, game, id, side);
        }
        bridge.emit_signal("roster_changed", vslice![id]);
    }
}
fn hello(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let id = r.read_varint();
    let rate = r.read_bits(9);
    let tick = r.read_varint();
    let grace = r.read_float_range(0., 300., 14);
    let round = r.read_float_range(0., 1800., 15);
    let gun = r.read_float_range(0., 30., 10);
    let melee = r.read_float_range(0., 10., 10);
    if r.exhausted {
        return;
    }
    bridge.set("local_player_id", &id.to_variant());
    roster::rate(bridge, rate);
    roster::sync(bridge, tick);
    if let Some(mut cfg) = obj(game, "config") {
        for (name, value) in [
            ("grace_seconds", grace),
            ("round_seconds", round),
            ("gun_cooldown", gun),
            ("melee_cooldown", melee),
        ] {
            cfg.set(name, &value.to_variant());
        }
    }
    roster::claim(bridge);
    bridge.emit_signal("hello_received", vslice![id]);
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
    roster::notify_profile(bridge, peer);
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_bits(whole(&game, "tick_rate"), 9);
    w.write_varint(whole(&clock_node, "tick"));
    w.write_float_range(game.call("grace_limit", &[]).to(), 0., 300., 14);
    w.write_float_range(game.call("round_limit", &[]).to(), 0., 1800., 15);
    w.write_float_range(num(&cfg, "gun_cooldown"), 0., 30., 10);
    w.write_float_range(game.call("melee_cooldown", &[]).to(), 0., 10., 10);
    CHANNEL.tell(bridge, peer, 0, &PackedByteArray::from(w.bytes));
    if hooks & 2 != 0 {
        bridge.call("_send_map", vslice![peer]);
    } else {
        roster::send_map(bridge, peer, &CHANNEL);
    }
    let toys = bridge.get("_toys_body").to::<PackedByteArray>();
    if !toys.is_empty() {
        CHANNEL.tell(bridge, peer, 15, &toys);
    }
    for id in roster::ids(bridge, "_behaviours") {
        let body = join_body(bridge, id);
        CHANNEL.tell(bridge, peer, 2, &body);
    }
    let mut phase = Writer::new();
    phase.write_bits(whole(&game, "phase").clamp(0, 7), 3);
    CHANNEL.tell(bridge, peer, 7, &PackedByteArray::from(phase.bytes));
    let body = if hooks & 4 != 0 {
        bridge.call("_clock_body", &[]).to()
    } else {
        clock(bridge)
    };
    CHANNEL.tell(bridge, peer, 5, &body);
    if hooks & 8 != 0 {
        bridge.call("_tell_role", vslice![id]);
    } else {
        events::tell_role(bridge, id);
    }
    for (id, row) in roster::table(&game, "gun_drops").iter_shared() {
        let mut gun = Writer::new();
        gun.write_varint(id.to::<i64>().max(0));
        gun.write_bits(1, 1);
        events::write_point(&mut gun, row.to::<VarDictionary>().at("at").to());
        CHANNEL.tell(bridge, peer, 16, &PackedByteArray::from(gun.bytes));
    }
    roster::door_snapshot(bridge, &game, &CHANNEL, peer, 14);
}
pub(super) fn receive(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) -> bool {
    match kind {
        0 => hello(bridge, game, r),
        1 | 17 => roster::map_stream(bridge, game, r, kind == 17),
        2 => joined(bridge, game, r),
        3 => left(bridge, game, r),
        15 => roster::read_toys(bridge, r),
        _ => return false,
    }
    true
}
pub(super) fn retune(player: &mut Obj) {
    static PLAYER: Stock = Stock::new("mm_player.gd", &["retune", "_speed_scale"]);
    if !PLAYER.extends(player) || PLAYER.own(player) & 1 != 0 {
        player.call("retune", &[]);
        return;
    }
    let Some(mut controller) = obj(player, "controller") else {
        return;
    };
    let Some(old) = obj(&controller, "tunables") else {
        return;
    };
    let Some(mut factory) = obj(player, "_tunables_type") else {
        return;
    };
    let Ok(mut t) = factory
        .call("with_profile", vslice!["legacy"])
        .try_to::<Obj>()
    else {
        return;
    };
    let config = obj(player, "config");
    let get = |name: &str, default: f64| config.as_ref().map_or(default, |cfg| num(cfg, name));
    let speed = if PLAYER.own(player) & 2 != 0 {
        player.call("_speed_scale", &[]).to()
    } else if whole(player, "team") == 2 {
        get("murderer_speed_scale", 1.)
    } else {
        1.
    };
    let sprint = get("sprint_scale", 1.35);
    for (name, value) in [
        ("max_speed", get("run_speed", 6.) * speed),
        ("gravity", get("gravity", 20.)),
        ("jump_height", get("jump_height", 1.15)),
        ("sprint_speed_scale", sprint.max(1.)),
        ("walk_speed_scale", 0.45),
        ("crouch_speed_scale", 0.45),
        ("accelerate", 10.),
        ("friction", 6.),
        ("stop_speed", 2.5),
        ("air_accelerate", get("air_accelerate", 20.)),
        ("max_air_wish_speed", 1.2),
        ("coyote_time", 0.1),
        ("jump_buffer_time", 0.12),
        ("max_slope_angle", 46.),
        ("radius", 0.35),
        ("stand_height", 1.8),
        ("crouch_height", 0.95),
        ("step_height", 0.4),
    ] {
        t.set(name, &value.to_variant());
    }
    for (name, value) in [
        ("can_sprint", sprint > 1.001),
        ("can_walk", true),
        ("can_crouch", true),
        (
            "auto_hop",
            config.is_some_and(|cfg| flag(&cfg, "auto_bunny_hop")),
        ),
    ] {
        t.set(name, &value.to_variant());
    }
    let mask = old.get("collision_mask");
    t.set("collision_mask", &mask);
    controller.set("tunables", &t.to_variant());
    controller.call("set_collision_mask", vslice![mask]);
    if let Some(mut sampler) = obj(player, "sampler") {
        sampler.set("tunables", &t.to_variant());
    }
}
#[derive(GodotClass)]
#[class(base=CharacterBody3D,init)]
pub struct GSSimMmPlayer {
    base: Base<CharacterBody3D>,
}
#[godot_api]
impl GSSimMmPlayer {
    #[func(gd_self)]
    fn retune(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "retune");
        retune(&mut this.upcast())
    }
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
impl GSSimMmBridge {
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
    fn _apply_map(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| roster::map_stream(&mut bridge, &mut game, r, false));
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
            broadcast(&bridge, 15, &body);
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
    fn _apply_toys(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader
            .bind_mut()
            .cursor(|r| roster::read_toys(&mut this.upcast(), r));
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
        let mut bridge = this.upcast();
        if !server(&bridge) {
            return;
        }
        let Some(messages) = roster::map_packets(&bridge, 17) else {
            return;
        };
        bridge.set("_map_messages", &messages.to_variant());
        for value in messages.iter_shared() {
            let message = value.to::<VarArray>();
            broadcast(&bridge, message.at(0).to(), &message.at(1).to());
        }
        let body = roster::register_toys(&mut bridge);
        broadcast(&bridge, 15, &body);
    }
}

#[godot_api(secondary)]
impl GSSimMmBridge {
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        let body = message.get("body").to::<PackedByteArray>();
        super::events::event(
            &mut this.upcast(),
            whole(&message, "kind"),
            &mut Reader::new(body.as_slice()),
        );
    }
    #[func(gd_self)]
    fn _adopt_side(this: Gd<Self>, id: StringName, side: i64) {
        let bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            events::side(
                &bridge,
                &game,
                crate::gs_net::game_io::id(&GString::from(&id)),
                side,
            );
        }
    }
    #[func(gd_self)]
    fn _apply_map_part(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            reader
                .bind_mut()
                .cursor(|r| roster::map_stream(&mut bridge, &mut game, r, true));
        }
    }
    #[func(gd_self)]
    fn _build_map_bytes(this: Gd<Self>, encoded: PackedByteArray) {
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            roster::build_map(&mut bridge, &mut game, encoded);
        }
    }
    #[func(gd_self)]
    fn _send_map(this: Gd<Self>, peer_id: i64) {
        roster::send_map(&this.upcast(), peer_id, &CHANNEL)
    }
    #[func(gd_self)]
    fn toy_entities(this: Gd<Self>) -> i64 {
        roster::toys(&this.upcast()).len() as i64
    }
    #[func(gd_self)]
    fn ask_flashlight(this: Gd<Self>) {
        ask(&this.upcast(), 4, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn _apply_leave(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 3, r);
        });
    }
    #[func(gd_self)]
    fn _apply_team(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 4, r);
        });
    }
    #[func(gd_self)]
    fn _apply_round(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 6, r);
        });
    }
    #[func(gd_self)]
    fn _apply_phase(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 7, r);
        });
    }
    #[func(gd_self)]
    fn _apply_death(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 8, r);
        });
    }
    #[func(gd_self)]
    fn _apply_door(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 14, r);
        });
    }
    #[func(gd_self)]
    fn _apply_role(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 12, r);
        });
    }
    #[func(gd_self)]
    fn _apply_gun(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| {
            events::event(&mut this.upcast(), 16, r);
        });
    }
}
