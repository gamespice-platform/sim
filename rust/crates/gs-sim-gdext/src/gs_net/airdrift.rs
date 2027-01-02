//! AirDrift sends a neutral move during a map transfer, keeps the prior view
//! angles, and excludes the transfer from both prediction and the input history.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    game_io,
    game_link::{Route, send},
    input_path,
};
use crate::game_frame::obj;
use crate::net_glue::{fail, flag, success, whole};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;

pub(crate) static BRIDGE: Stock = Stock::new(
    "airdrift_net_bridge_state.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "receive_voice",
        "receive_voice_frame",
        "server_tick",
        "ensure_game_ticked",
        "client_tick",
        "_broadcast",
        "_tell",
        "_ask",
        "in_transit",
        "feed_client_timers",
        "timers_after_predicted_move",
    ],
);

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAirdriftNet {
    base: Base<Node>,
}

fn voice(bridge: &Obj, peer: i64, payload: PackedByteArray, relay: bool) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    let field = if relay {
        "voice_relay_fn"
    } else {
        "voice_in_fn"
    };
    let callback = bridge
        .get(field)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid);
    let Some(callback) = callback else {
        return fail(
            &mut result,
            &"state".to_variant(),
            if relay {
                "This end does not relay voice."
            } else {
                "Nothing here plays voice."
            },
        );
    };
    if relay {
        crate::voice_port::route::incoming(&callback, peer, payload.clone());
    } else {
        crate::voice_port::route::listen(&callback, payload.clone());
    }
    success(&mut result, &(payload.len() as i64).to_variant())
}

pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    let own = BRIDGE.own(bridge);
    match route {
        Route::Input if own & 16 == 0 => game_io::input(bridge.clone(), peer, payload),
        Route::Voice if own & 32 == 0 => voice(bridge, peer, payload, false),
        Route::VoiceFrame if own & 64 == 0 => voice(bridge, peer, payload, true),
        _ => return false,
    };
    true
}

fn message(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray, request: bool) {
    let Some(mut net) = obj(bridge, "net").filter(|net| flag(net, "is_server") != request) else {
        return;
    };
    let (name, script, width) = if request {
        ("g2g.request", "AirdriftRequest", 4)
    } else {
        ("g2g.event", "AirdriftEvent", 5)
    };
    if let Some(mut factory) = obj(bridge, script) {
        crate::net_packets::send_body(&mut net, &mut factory, name, peer, kind, body, width);
    }
}

fn tell(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray) {
    if peer <= 0 {
        return;
    }
    if BRIDGE.own(bridge) & 2048 != 0 {
        bridge.clone().call(
            "_tell",
            &[peer.to_variant(), kind.to_variant(), body.to_variant()],
        );
    } else {
        message(bridge, peer, kind, body, false)
    }
}

fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 1024 != 0 {
        bridge
            .clone()
            .call("_broadcast", &[kind.to_variant(), body.to_variant()]);
        return;
    }
    let Ok(peers) = bridge.get("_ready_peers").try_to::<AnyDictionary>() else {
        return;
    };
    for peer in peers.keys_array().iter_shared() {
        message(bridge, crate::net_glue::int(&peer), kind, body, false);
    }
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn player_listens(behaviour: &Obj) -> bool {
    static PLAYER: Stock = Stock::new("airdrift_player_net.gd", &[]);
    PLAYER.extends(behaviour)
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn player_update(behaviour: &Obj, tick: i64, hook: u32) -> bool {
    static PLAYER: Stock = Stock::new(
        "airdrift_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & (1 << hook) != 0 {
        return false;
    }
    let Ok(wire) = behaviour
        .get("_seat_native")
        .try_to::<Gd<crate::seat::GSSimSeatWire>>()
    else {
        return false;
    };
    let scale = obj(behaviour, "_seat_scale")
        .map_or(1.0, |sync| crate::game_frame::num(&sync, "timer_scale"));
    let wire = wire.bind();
    match hook {
        0 => wire.pull(behaviour.clone(), scale),
        1 => wire.applied(behaviour.clone(), tick, scale, false),
        _ => wire.interpolated(behaviour.clone(), scale),
    }
    true
}

pub(super) fn replay_teleport(player: &mut Obj, tick: i64) {
    static PLAYER: Stock = Stock::new("airdrift_player.gd", &["replay_teleport"]);
    if PLAYER.own(player) != 0 || !PLAYER.extends(player) {
        player.call("replay_teleport", &[tick.to_variant()]);
        return;
    }
    let entry = player.get("teleport_log").call("get", &[tick.to_variant()]);
    let Ok(entry) = entry.try_to::<AnyArray>() else {
        return;
    };
    if entry.len() < 2 {
        return;
    }
    let Some(mut state) =
        obj(player, "controller").and_then(|controller| obj(&controller, "state"))
    else {
        return;
    };
    state.set("position", &entry.at(0));
    state.set("velocity", &Vector3::ZERO.to_variant());
    if let Ok(yaw) = entry.at(1).try_to_relaxed::<f64>()
        && yaw.is_finite()
    {
        state.set("yaw", &yaw.to_variant());
    }
}

fn watch(mut bridge: Obj, game: &Obj) {
    let hunters = obj(game, "hunters").and_then(|hunters| obj(&hunters, "spawner"));
    if bridge.get("_watched_spawner") != hunters.to_variant() {
        watch::hunters(&mut bridge, hunters);
    }
    let spectate = obj(game, "spectate").and_then(|spectate| obj(&spectate, "manager"));
    if bridge.get("_watched_spectate") != spectate.to_variant() {
        watch::spectate(&mut bridge, spectate);
    }
    if let Some(mut layer) = obj(&bridge, "weapon_net") {
        let weapon = obj(game, "weapon_layer");
        let drops = weapon.as_ref().and_then(|weapon| obj(weapon, "drops"));
        if layer.get("_watched") != drops.to_variant() {
            layer.call("watch", &[weapon.to_variant()]);
        }
    }
}

pub(crate) fn server_tick(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 128 != 0 {
        return false;
    }
    run(bridge.clone(), tick);
    true
}

fn run(mut bridge: Obj, tick: i64) {
    bridge.set("_tick", &tick.to_variant());
    bridge.set("_game_ticked_for", &(-1i64).to_variant());
    let Some(game) = obj(&bridge, "game") else {
        return;
    };
    watch(bridge.clone(), &game);
    if let Some(net) = obj(&bridge, "net") {
        crate::net_frame::server_tick(net, tick);
    }
    if !ensure_game_ticked(&bridge, tick) {
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
    }
    #[cfg(feature = "killview")]
    if obj(&game, "combat").is_some()
        && let Some(killview) = obj(&bridge, "killview")
    {
        for clip in killview::turn(killview, tick).iter_shared() {
            let id = clip
                .call("get", &["player".to_variant()])
                .stringify()
                .to_string();
            let Ok(session) = id.strip_prefix('u').unwrap_or(&id).parse::<i64>() else {
                continue;
            };
            let peer = crate::net_glue::int(
                &bridge
                    .get("_peer_of_player")
                    .call("get", &[session.to_variant()]),
            );
            if let Ok(body) = clip
                .call("get", &["body".to_variant()])
                .try_to::<PackedByteArray>()
            {
                tell(&bridge, peer, 25, &body);
            }
        }
    }
}

pub(crate) fn ensure_game_ticked(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 256 != 0 {
        return false;
    }
    ensure(bridge.clone(), tick);
    true
}

fn ensure(mut bridge: Obj, tick: i64) {
    if whole(&bridge, "_game_ticked_for") == tick {
        return;
    }
    let Some(game) = obj(&bridge, "game") else {
        return;
    };
    bridge.set("_game_ticked_for", &tick.to_variant());
    let wire = obj(&bridge, "SeatWire");
    if let Some(wire) = wire.as_ref() {
        #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
        if let Ok(seat) = wire.get("seat").try_to::<Gd<crate::seat::GSSimSeatWire>>()
            && let Ok(behaviours) = bridge.get("_behaviours").try_to::<AnyDictionary>()
        {
            seat.bind().commands(behaviours);
        }
    }
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "volumes",
        feature = "zones",
        feature = "arms"
    ))]
    crate::airdrift_port::game::tick_once(game.clone(), tick);
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "volumes",
        feature = "zones",
        feature = "arms"
    )))]
    game.call("tick_once", &[tick.to_variant()]);
    if let Some(config) = obj(&bridge, "net").and_then(|net| obj(&net, "config"))
        && let Some(wire) = wire
        && let Ok(feet) = wire
            .get("feet")
            .try_to::<Gd<crate::airdrift_port::feet::GSSimAirdriftFeet>>()
    {
        feet.bind()
            .record(game, config, StringName::from("u900000001"), tick);
    }
    if let Ok(hunters) = bridge.get("_hunter_nets").try_to::<AnyDictionary>() {
        for (_, hunter) in hunters.iter_shared() {
            if let Ok(mut hunter) = hunter.try_to::<Obj>() {
                crate::body_mirror::pull_one(&mut hunter);
            }
        }
    }
}

pub(crate) fn in_transit(bridge: &Obj) -> bool {
    if BRIDGE.own(bridge) & 8192 != 0 {
        return bridge.clone().call("in_transit", &[]).booleanize();
    }
    if !obj(bridge, "net").is_some_and(|net| !flag(&net, "is_server")) {
        return false;
    }
    let Some(maps) = obj(bridge, "game").and_then(|game| obj(&game, "maps")) else {
        return false;
    };
    let Some(current) = obj(&maps, "current") else {
        return true;
    };
    let server = bridge.get("_server_map");
    !server.stringify().is_empty() && current.get("id") != server
}

pub(crate) fn timers_after_predicted_move(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 32768 != 0 {
        return false;
    }
    if whole(bridge, "_fresh_tick") == tick {
        timers(bridge.clone(), tick);
    }
    true
}

fn timers(mut bridge: Obj, tick: i64) {
    if BRIDGE.own(&bridge) & 16384 != 0 {
        bridge.call("feed_client_timers", &[tick.to_variant()]);
        return;
    }
    if whole(&bridge, "_timers_fed_for") == tick {
        return;
    }
    let Some(game) = obj(&bridge, "game") else {
        return;
    };
    bridge.set("_timers_fed_for", &tick.to_variant());
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "volumes",
        feature = "zones",
        feature = "arms"
    ))]
    crate::airdrift_port::game::timers(game, tick);
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "volumes",
        feature = "zones",
        feature = "arms"
    )))]
    game.call("tick_timers_only", &[tick.to_variant()]);
}

fn command(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "AirdriftNetCommand")?
        .call("new", &[])
        .try_to()
        .ok()
}

pub(crate) fn client_tick(mut bridge: Obj, tick: i64, movement: Variant) {
    let (Some(mut net), Some(game)) = (
        obj(&bridge, "net").filter(|net| !flag(net, "is_server")),
        obj(&bridge, "game"),
    ) else {
        return;
    };
    let (Some(mut packet), Some(clock)) = (command(&bridge), obj(&net, "clock")) else {
        return;
    };
    bridge.set("_tick", &tick.to_variant());
    let transit = in_transit(&bridge);
    let mut movement = movement
        .try_to::<Obj>()
        .ok()
        .or_else(|| obj(&packet, "move"));
    if transit && let Some(original) = movement.take() {
        let mut copy = crate::command_copy::of(&original);
        if let Ok(mut held) = copy.try_to::<Obj>() {
            held.set("move", &Vector2::ZERO.to_variant());
            held.set("buttons", &0i64.to_variant());
            copy = held.to_variant();
        }
        packet.set("move", &copy);
    } else if let Some(movement) = movement {
        packet.set("move", &movement.to_variant());
    }
    packet.set("tick", &tick.to_variant());
    packet.set(
        "delta",
        &crate::net_clock_frame::tick_duration(&clock).to_variant(),
    );
    packet.set(
        "attack",
        &(flag(&bridge, "attack_wanted") && !transit).to_variant(),
    );
    if obj(&game, "hull_view").is_some()
        && obj(&game, "body_rules")
            .is_some_and(|rules| flag(&rules, "solid") && flag(&rules, "unlag"))
    {
        game_io::fill(&mut packet, &net, tick);
    }
    if !transit {
        if let Some(mut history) = obj(&net, "_local_inputs") {
            input_path::keep(&mut history, &packet);
        }
        let mine = bridge
            .get("_behaviours")
            .call("get", &[bridge.get("local_player_id")]);
        if let Ok(mut mine) = mine.try_to::<Obj>() {
            for (source, dest) in [
                ("move", "last_move"),
                ("attack", "last_attack"),
                ("view_lag_q", "last_view_q"),
                ("view_back", "last_view_back"),
                ("view_span", "last_view_span"),
                ("tick", "last_view_tick"),
            ] {
                mine.set(dest, &packet.get(source));
            }
        }
    }
    if let Some(mut link) = obj(&bridge, "link") {
        let payload = input_path::kept_on(&mut bridge)
            .bind()
            .packet(&net, &packet, 5);
        send(&mut link, Route::Input, 1, payload);
    }
    if whole(&bridge, "_client_ticked_for") != tick {
        bridge.set("_client_ticked_for", &tick.to_variant());
        if !transit {
            bridge.set("_fresh_tick", &tick.to_variant());
            crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
        }
        timers(bridge, tick);
    }
}

#[godot_api]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn fill_view(this: Gd<Self>, mut command: Obj, tick: i64) {
        crate::fc_command::clear_view(&mut command);
        if let Some(net) = obj(&this.upcast(), "net") {
            game_io::fill(&mut command, &net, tick);
        }
    }

    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        game_io::outgoing(&this.upcast(), peer_id, payload, delivery)
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        if peer_id > 0 {
            message(&this.upcast(), peer_id, kind, &body, false)
        }
    }
    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "_broadcast");
        broadcast(&this.upcast(), kind, &body)
    }
    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        message(&this.upcast(), 1, kind, &body, true)
    }
    #[func(gd_self)]
    fn _new_command(this: Gd<Self>) -> Option<Obj> {
        command(&this.upcast())
    }
    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        game_io::snapshot(&this.upcast(), payload)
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
    fn receive_input(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        game_io::input(this.upcast(), peer_id, payload)
    }
    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        voice(&this.upcast(), 1, payload, false)
    }
    #[func(gd_self)]
    fn receive_voice_frame(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        voice(&this.upcast(), peer_id, payload, true)
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64, command: Variant) {
        client_tick(this.upcast(), tick, command)
    }
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        run(this.upcast(), tick)
    }
    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        ensure(this.upcast(), tick)
    }
    #[func(gd_self)]
    fn in_transit(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "in_transit");
        in_transit(&this.upcast())
    }
    #[func(gd_self)]
    fn feed_client_timers(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "feed_client_timers");
        timers(this.upcast(), tick)
    }
    #[func(gd_self)]
    fn timers_after_predicted_move(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if whole(&bridge, "_fresh_tick") == tick {
            timers(bridge, tick)
        }
    }
}

#[path = "airdrift/events.rs"]
pub(crate) mod events;
mod joins;
mod scene;
mod timers;
pub(crate) mod transfer;
#[path = "airdrift/weapons.rs"]
mod weapons;

#[cfg(feature = "killview")]
#[path = "airdrift/killview.rs"]
pub(crate) mod killview;

#[path = "airdrift/requests.rs"]
pub(crate) mod requests;
pub(crate) fn use_key(bridge: &Obj, down: bool) {
    requests::index(bridge, 12, i64::from(down));
}

#[path = "airdrift/watch.rs"]
mod watch;
