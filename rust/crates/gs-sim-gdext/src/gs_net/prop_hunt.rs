//! Prop Hunt's bridge drives a complete round turn once, before the snapshot.
//! An empty server runs the same turn even with no player behaviour to drive it.
use super::{
    game_io,
    game_link::{Route, send},
    input_path,
};
use crate::game_frame::{num, obj};
use crate::net_bits::stream::GSSimNetReader;
use crate::net_glue::{fail, flag, int, success, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
mod camera;
mod client_frame;
pub(crate) mod events;
pub(crate) mod roster;
mod weapons;
pub(crate) static BRIDGE: Stock = Stock::new(
    "ph_net_bridge.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "receive_voice",
        "server_tick",
        "ensure_game_ticked",
        "client_tick",
        "_broadcast",
        "_tell",
        "_ask",
        "_clock_body",
        "_apply_clock",
    ],
);
static GAME: Stock = Stock::new(
    "ph_game.gd",
    &["tick_once", "alive_on", "sides_are_playable"],
);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPhNet {
    base: Base<Node>,
}

#[cfg(feature = "motor")]
pub(crate) fn predict(player: &Obj, tick: i64, delta: f64) -> bool {
    static PLAYER: Stock = Stock::new(
        "ph_player.gd",
        &["step_controller", "_tick_controller", "aim_scale"],
    );
    if !PLAYER.extends(player) || PLAYER.own(player) & 3 != 0 {
        return false;
    }
    let Some(controller) = obj(player, "controller") else {
        return true;
    };
    let scale = if PLAYER.own(player) & 4 != 0 {
        player.clone().call("aim_scale", &[]).to::<f64>()
    } else {
        crate::roster_step::crew_pace(player)
    };
    let change = obj(&controller, "tunables")
        .filter(|_| scale < 1.)
        .map(|mut settings| {
            let speed = num(&settings, "max_speed");
            settings.set("max_speed", &(speed * scale).to_variant());
            (settings, speed)
        });
    crate::controller_turn::tick(&controller, tick, delta);
    if let Some((mut settings, speed)) = change {
        settings.set("max_speed", &speed.to_variant());
    }
    true
}
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn player_update(behaviour: &Obj, tick: i64, hook: u32) -> bool {
    static PLAYER: Stock = Stock::new(
        "ph_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & (1 << hook) != 0 {
        return false;
    }
    let Some(bridge) = obj(behaviour, "bridge") else {
        return false;
    };
    let Some(wire) = seat(&bridge) else {
        return false;
    };
    if obj(behaviour, "player").is_none() {
        return true;
    }
    let scale = timer_scale(&bridge);
    let wire = wire.bind();
    match hook {
        0 => wire.pull(behaviour.clone(), scale),
        1 => wire.applied(behaviour.clone(), tick, scale, false),
        2 => wire.interpolated(behaviour.clone(), scale),
        _ => return false,
    }
    true
}
fn command(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "PhNetCommand")?.call("new", &[]).try_to().ok()
}
fn voice(bridge: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    if payload.is_empty() {
        return fail(
            &mut result,
            &"invalid".to_variant(),
            "An empty voice frame.",
        );
    }
    let mut bridge = bridge.clone();
    if obj(&bridge, "net").is_some_and(|n| flag(&n, "is_server")) {
        let peer_map = bridge.get("_player_of_peer").to::<AnyDictionary>();
        if peer <= 0 || peer_map.get(peer).is_none_or(|v| int(&v) == 0) {
            return fail(
                &mut result,
                &"forbidden".to_variant(),
                "That peer has nobody in the world.",
            );
        }
        let args = [peer.to_variant(), payload.to_variant()];
        if let Ok(relay) = bridge.get("voice_relay_fn").try_to::<Callable>()
            && relay.is_valid()
        {
            crate::voice_port::route::incoming(&relay, peer, payload.clone());
        } else {
            bridge.emit_signal("voice_requested", &args);
        }
    } else {
        bridge.emit_signal("voice_arrived", &[payload.to_variant()]);
    }
    success(&mut result, Variant::nil())
}
pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    match route {
        Route::Input if BRIDGE.own(bridge) & 16 == 0 => {
            game_io::input(bridge.clone(), peer, payload);
        }
        Route::Voice if BRIDGE.own(bridge) & 32 == 0 => {
            voice(bridge, peer, payload);
        }
        _ => return false,
    }
    true
}
pub(crate) fn tell(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray) {
    if peer <= 0 || body.is_empty() {
        return;
    }
    if BRIDGE.own(bridge) & 1024 != 0 {
        bridge.clone().call(
            "_tell",
            &[peer.to_variant(), kind.to_variant(), body.to_variant()],
        );
        return;
    }
    let (Some(mut net), Some(mut factory)) = (obj(bridge, "net"), obj(bridge, "PhEvent")) else {
        return;
    };
    crate::net_packets::send_body(&mut net, &mut factory, "ph.event", peer, kind, body, 5);
}
fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 512 != 0 {
        bridge
            .clone()
            .call("_broadcast", &[kind.to_variant(), body.to_variant()]);
        return;
    }
    if body.is_empty() || !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return;
    }
    for peer in bridge
        .get("_ready_peers")
        .to::<AnyDictionary>()
        .keys_array()
        .iter_shared()
    {
        tell(bridge, int(&peer), kind, body);
    }
}
pub(crate) fn ask(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 2048 != 0 {
        bridge
            .clone()
            .call("_ask", &[kind.to_variant(), body.to_variant()]);
        return;
    }
    let (Some(mut net), Some(mut factory)) = (
        obj(bridge, "net").filter(|net| !flag(net, "is_server")),
        obj(bridge, "PhRequest"),
    ) else {
        return;
    };
    crate::net_packets::send_body(&mut net, &mut factory, "ph.request", 1, kind, body, 4);
}
pub(crate) fn alive(game: &mut Obj, side: i64) -> i64 {
    if GAME.own(game) & 2 != 0 {
        return int(&game.call("alive_on", &[side.to_variant()]));
    }
    if !flag(game, "authoritative") {
        let remote = whole(
            game,
            if side == 1 {
                "remote_props"
            } else {
                "remote_hunters"
            },
        );
        if remote >= 0 {
            return remote;
        }
    }
    let Ok(all) = game
        .get("_all")
        .try_to::<Gd<crate::prophunt::tick::GSSimPropTick>>()
    else {
        return 0;
    };
    let count = all.bind().left(
        game.get("players").to::<AnyDictionary>(),
        game.get("sides").to::<AnyDictionary>(),
        side,
    );
    count
}
fn clock(bridge: &Obj) -> PackedByteArray {
    let Some(mut game) = obj(bridge, "game") else {
        return PackedByteArray::new();
    };
    let mut w = Writer::new();
    w.write_varint(whole(&game, "round_number"));
    for field in ["phase_elapsed", "seek_elapsed"] {
        w.write_float_range(num(&game, field).clamp(0., 1800.), 0., 1800., 15);
    }
    w.write_bits(whole(&game, "phase").clamp(0, 7), 3);
    for side in [1, 2] {
        w.write_bits(alive(&mut game, side).clamp(0, 255), 8);
    }
    let playable = if GAME.own(&game) & 4 != 0 {
        game.call("sides_are_playable", &[]).booleanize()
    } else if flag(&game, "authoritative") {
        game.get("players").to::<AnyDictionary>().len() >= 2
    } else {
        flag(&game, "remote_playable")
    };
    w.write_bits(i64::from(playable), 1);
    PackedByteArray::from(w.bytes)
}
fn adopt_clock(bridge: &Obj, r: &mut Reader) {
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let round = r.read_varint();
    let elapsed = r.read_float_range(0., 1800., 15);
    let seek = r.read_float_range(0., 1800., 15);
    let phase = r.read_bits(3);
    let props = r.read_bits(8);
    let hunters = r.read_bits(8);
    let playable = r.read_bits(1) != 0;
    if r.exhausted {
        return;
    }
    for (field, value) in [
        ("round_number", round),
        ("phase", phase),
        ("remote_props", props),
        ("remote_hunters", hunters),
    ] {
        game.set(field, &value.to_variant());
    }
    game.set("phase_elapsed", &elapsed.to_variant());
    game.set("seek_elapsed", &seek.to_variant());
    game.set("remote_playable", &playable.to_variant());
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
fn seat(bridge: &Obj) -> Option<Gd<crate::seat::GSSimSeatWire>> {
    obj(bridge, "PhSeatWire")?.get("seat").try_to().ok()
}
fn timer_scale(bridge: &Obj) -> f64 {
    obj(bridge, "Movement").map_or(1., |sync| num(&sync, "timer_scale"))
}

pub(crate) fn ensure(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 128 != 0 {
        return false;
    }
    ensure_turn(bridge.clone(), tick);
    true
}
fn ensure_turn(mut bridge: Obj, tick: i64) {
    if whole(&bridge, "_game_ticked_for") == tick {
        return;
    }
    let Some(mut game) = obj(&bridge, "game") else {
        return;
    };
    bridge.set("_game_ticked_for", &tick.to_variant());
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    let wire = seat(&bridge);
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    if let Some(wire) = wire.as_ref() {
        wire.bind()
            .commands(bridge.get("_behaviours").to::<AnyDictionary>());
    }
    if GAME.own(&game) & 1 != 0 {
        game.call("tick_once", &[tick.to_variant()]);
    } else {
        crate::prophunt::world::tick_once(&mut game, tick);
    }
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    if let Some(wire) = wire {
        let wire = wire.bind();
        wire.pull_bodies(
            crate::any_dict::no_dict(),
            bridge.get("_toy_nets").to::<AnyArray>(),
        );
        wire.pull_all(
            bridge.get("_behaviours").to::<AnyDictionary>(),
            timer_scale(&bridge),
        );
    }
}
pub(crate) fn server_tick(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    server(bridge.clone(), tick);
    true
}
fn server(mut bridge: Obj, tick: i64) {
    bridge.set("_tick", &tick.to_variant());
    bridge.set("_game_ticked_for", &(-1i64).to_variant());
    if let Some(net) = obj(&bridge, "net") {
        bridge.set("_in_server_tick", &true.to_variant());
        crate::net_frame::server_tick(net.clone(), tick);
        bridge.set("_in_server_tick", &false.to_variant());
        let mut removed = bridge.get("_unregistered_in_tick").to::<Array<i64>>();
        if !removed.is_empty()
            && let (Some(registry), Some(mut history)) =
                (obj(&net, "registry"), obj(&net, "history"))
        {
            for id in removed.iter_shared() {
                if registry
                    .get("_by_id")
                    .call("has", &[id.to_variant()])
                    .booleanize()
                {
                    continue;
                }
                #[cfg(feature = "net_history")]
                if let Ok(mut native) = history
                    .get("_native")
                    .try_to::<Gd<crate::net_history::GSSimNetHistory>>()
                {
                    native.bind_mut().forget(id);
                    continue;
                }
                history.call("forget", &[id.to_variant()]);
            }
        }
        removed.clear();
    }
    if !ensure(&bridge, tick) {
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
    }
    if tick % 32 == 0 {
        let body = if BRIDGE.own(&bridge) & 4096 != 0 {
            bridge.call("_clock_body", &[]).to::<PackedByteArray>()
        } else {
            clock(&bridge)
        };
        broadcast(&bridge, 5, &body);
    }
}
pub(crate) fn client(mut bridge: Obj, tick: i64, command_move: Option<Obj>, slot: i64, aim: bool) {
    let (Some(mut net), Some(mut game)) = (
        obj(&bridge, "net").filter(|n| !flag(n, "is_server")),
        obj(&bridge, "game"),
    ) else {
        return;
    };
    let (Some(mut packet), Some(clock)) = (command(&bridge), obj(&net, "clock")) else {
        return;
    };
    bridge.set("_tick", &tick.to_variant());
    let delta = crate::net_clock_frame::tick_duration(&clock);
    packet.set("tick", &tick.to_variant());
    packet.set("delta", &delta.to_variant());
    if let Some(movement) = command_move {
        packet.set("move", &movement.to_variant());
    }
    packet.set("slot", &slot.to_variant());
    packet.set("aim", &aim.to_variant());
    if let Some(mut history) = obj(&net, "_local_inputs") {
        input_path::keep(&mut history, &packet);
    }
    let players = bridge.get("_behaviours").to::<AnyDictionary>();
    if let Some(mut mine) = players
        .get(whole(&bridge, "local_player_id"))
        .and_then(|v| v.try_to::<Obj>().ok())
    {
        mine.set("last_move", &packet.get("move"));
        mine.set("last_slot", &slot.to_variant());
        mine.set("last_aim", &aim.to_variant());
        if let Some(mut player) = obj(&mine, "player") {
            player.set("wanted_slot", &slot.to_variant());
            player.set("aiming", &aim.to_variant());
        }
    }
    if let Some(mut link) = obj(&bridge, "link") {
        let payload = input_path::kept_on(&mut bridge)
            .bind()
            .packet(&net, &packet, 5);
        send(&mut link, Route::Input, 1, payload);
    }
    if whole(&bridge, "_client_ticked_for") == tick {
        return;
    }
    bridge.set("_client_ticked_for", &tick.to_variant());
    crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
    if let Some(mut projectiles) = obj(&game, "projectiles") {
        crate::prophunt::world::projectiles(&mut projectiles, delta);
    }
    let elapsed = num(&game, "phase_elapsed") + delta;
    game.set("phase_elapsed", &elapsed.to_variant());
    if whole(&game, "phase") == 2 {
        let elapsed = num(&game, "seek_elapsed") + delta;
        game.set("seek_elapsed", &elapsed.to_variant());
    }
}
#[godot_api]
impl GSSimPhNet {
    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer: i64, payload: PackedByteArray, delivery: i64) {
        game_io::outgoing(&this.upcast(), peer, payload, delivery);
    }
    #[func(gd_self)]
    fn receive_event(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        game_io::message(&this.upcast(), 1, payload)
    }
    #[func(gd_self)]
    fn receive_request(this: Gd<Self>, peer: i64, payload: PackedByteArray) -> Variant {
        game_io::message(&this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        game_io::snapshot(&this.upcast(), payload)
    }
    #[func(gd_self)]
    fn receive_input(this: Gd<Self>, peer: i64, payload: PackedByteArray) -> Variant {
        game_io::input(this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, peer: i64, payload: PackedByteArray) -> Variant {
        voice(&this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn _new_command(this: Gd<Self>) -> Option<Obj> {
        command(&this.upcast())
    }
    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        broadcast(&this.upcast(), kind, &body);
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer: i64, kind: i64, body: PackedByteArray) {
        tell(&this.upcast(), peer, kind, &body);
    }
    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        ask(&this.upcast(), kind, &body);
    }
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        server(this.upcast(), tick);
    }
    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        ensure_turn(this.upcast(), tick);
    }
    #[func(gd_self)]
    fn client_tick(
        this: Gd<Self>,
        tick: i64,
        command: Option<Obj>,
        #[opt(default = 0)] slot: i64,
        #[opt(default = false)] aim: bool,
    ) {
        client(this.upcast(), tick, command, slot, aim);
    }
    #[func(gd_self)]
    fn _clock_body(this: Gd<Self>) -> PackedByteArray {
        clock(&this.upcast())
    }
    #[func(gd_self)]
    fn _apply_clock(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| adopt_clock(&this.upcast(), r));
    }
}
