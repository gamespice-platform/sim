//! Playlot's authority and prediction turns on the shared native packet link.
use super::{
    game_io,
    game_link::{Route, send},
    input_path,
};
use crate::game_frame::obj;
use crate::net_glue::{fail, flag, success, whole};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
type Obj = Gd<Object>;
pub(crate) static BRIDGE: Stock = Stock::new(
    "playlot_net_bridge_base.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "receive_voice",
        "server_tick",
        "ensure_game_ticked",
        "_pull_props",
        "client_tick",
        "_tell",
        "_broadcast",
        "_ask",
    ],
);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotNet {
    base: Base<Node>,
}

pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    let own = BRIDGE.own(bridge);
    match route {
        Route::Input if own & 16 == 0 => input(bridge.clone(), peer, payload),
        Route::Voice if own & 32 == 0 => voice(bridge.clone(), peer, payload),
        _ => return false,
    };
    true
}

fn input(mut bridge: Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(&bridge, "_io_result") else {
        return Variant::nil();
    };
    let Some(mut net) = obj(&bridge, "net").filter(|net| flag(net, "is_server")) else {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "Only the server takes input.",
        );
    };
    if !bridge
        .get("_player_of_peer")
        .call("has", &[peer.to_variant()])
        .booleanize()
    {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "That peer has no player.",
        );
    }
    if payload.len() <= 4 {
        return fail(
            &mut result,
            &"parse".to_variant(),
            "Input packet is too short.",
        );
    }
    input_path::take_ack(&mut net, peer, &payload, 4);
    let make = Callable::from_object_method(&bridge, "_new_command");
    let inputs = input_path::kept_on(&mut bridge)
        .bind()
        .read(&payload.subarray(4..), &make);
    if inputs.is_empty() {
        return fail(
            &mut result,
            &"parse".to_variant(),
            "Input packet carries no command.",
        );
    }
    let Some(buffer) = input_path::buffer_of(&mut net, &peer.to_variant()) else {
        return fail(
            &mut result,
            &"parse".to_variant(),
            "No input buffer for that peer.",
        );
    };
    input_path::queue(&buffer, &inputs, &result)
}

fn voice(mut bridge: Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(&bridge, "_io_result") else {
        return Variant::nil();
    };
    if payload.is_empty() {
        return fail(
            &mut result,
            &"invalid".to_variant(),
            "An empty voice frame.",
        );
    }
    if obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        let player = bridge
            .get("_player_of_peer")
            .call("get", &[peer.to_variant()]);
        if peer <= 0 || crate::net_glue::int(&player) == 0 {
            return fail(
                &mut result,
                &"forbidden".to_variant(),
                "That peer has nobody in the world.",
            );
        }
        bridge.emit_signal(
            "voice_requested",
            &[peer.to_variant(), payload.to_variant()],
        );
    } else {
        bridge.emit_signal("voice_arrived", &[payload.to_variant()]);
    }
    success(&mut result, &Variant::nil())
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn player_listens(behaviour: &Obj) -> bool {
    static PLAYER: Stock = Stock::new("playlot_player_net.gd", &[]);
    PLAYER.extends(behaviour)
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn player_update(behaviour: &Obj, tick: i64, hook: u32) -> bool {
    static PLAYER: Stock = Stock::new(
        "playlot_player_net.gd",
        &[
            "pull",
            "_net_state_applied",
            "_net_interpolated",
            "held_changed",
        ],
    );
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & (1 << hook) != 0 {
        return false;
    }
    let Ok(wire) = behaviour
        .get("_wire")
        .try_to::<Gd<crate::playlot_port::seat::GSSimPlaylotSeatWire>>()
    else {
        return false;
    };
    let scale = obj(behaviour, "_seat_scale")
        .map_or(1.0, |sync| crate::game_frame::num(&sync, "timer_scale"));
    let wire = wire.bind();
    match hook {
        0 => wire.pull(behaviour.clone(), scale),
        1 => wire.applied(behaviour.clone(), tick, scale),
        2 => wire.interpolated(behaviour.clone(), scale),
        _ => wire.held(behaviour.clone()),
    }
    true
}

fn pull(bridge: &Obj) {
    if BRIDGE.own(bridge) & 256 != 0 {
        bridge.clone().call("_pull_props", &[]);
        return;
    }
    for field in ["_prop_nets", "_toy_nets"] {
        let nets = bridge.get(field);
        let rows = if nets.get_type() == VariantType::DICTIONARY {
            nets.call("values", &[])
        } else {
            nets
        };
        if let Ok(rows) = rows.try_to::<AnyArray>() {
            for value in rows.iter_shared() {
                if let Ok(mut behaviour) = value.try_to::<Obj>() {
                    crate::body_mirror::pull_one(&mut behaviour);
                }
            }
        }
    }
}

fn watch(bridge: &Obj, game: &Obj) {
    let Some(mut weapon) = obj(bridge, "weapon_net") else {
        return;
    };
    let layer = obj(game, "weapon_layer");
    let drops = layer.as_ref().and_then(|layer| obj(layer, "drops"));
    if weapon.get("_watched") == drops.to_variant() {
        return;
    }
    weapon.set("_watched", &drops.to_variant());
    let (Some(mut layer), Some(mut drops)) = (layer, drops) else {
        return;
    };
    for (signal, method) in [
        ("dropped", "_on_dropped"),
        ("settled", "_on_settled"),
        ("removed", "_on_removed"),
    ] {
        drops.connect(signal, &Callable::from_object_method(&weapon, method));
    }
    for (signal, method) in [("thrown", "_on_thrown"), ("picked", "_on_picked")] {
        layer.connect(signal, &Callable::from_object_method(&weapon, method));
    }
}

#[path = "playlot/events.rs"]
mod events;
#[path = "playlot/inventory.rs"]
mod inventory;
#[path = "playlot/props.rs"]
mod props;
#[path = "playlot/requests.rs"]
mod requests;
#[path = "playlot/weapons.rs"]
mod weapons;

fn inventory(bridge: &Obj, server: bool) {
    let Some(inventory) = obj(bridge, "inventory_net") else {
        return;
    };
    if server {
        inventory::flush(inventory)
    } else {
        inventory::poll(inventory)
    }
}

fn message(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray, request: bool) {
    let Some(mut net) = obj(bridge, "net").filter(|net| flag(net, "is_server") != request) else {
        return;
    };
    let (name, script) = if request {
        ("pg.request", "PlaylotRequest")
    } else {
        ("pg.event", "PlaylotEvent")
    };
    if let Some(mut factory) = obj(bridge, script) {
        crate::net_packets::send_body(&mut net, &mut factory, name, peer, kind, body, 5);
    }
}

fn tell(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray) {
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
    message(bridge, peer, kind, body, false);
}

fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if body.is_empty() {
        return;
    }
    if BRIDGE.own(bridge) & 2048 != 0 {
        bridge
            .clone()
            .call("_broadcast", &[kind.to_variant(), body.to_variant()]);
        return;
    }
    let Ok(peers) = bridge.get("_ready_peers").try_to::<AnyDictionary>() else {
        return;
    };
    for peer in peers.keys_array().iter_shared() {
        let id = crate::net_glue::int(&peer);
        if id > 0 {
            message(bridge, id, kind, body, false);
        }
    }
}

fn ask(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 4096 != 0 {
        bridge
            .clone()
            .call("_ask", &[kind.to_variant(), body.to_variant()]);
    } else {
        message(bridge, 1, kind, body, true)
    }
}

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static EVENTS: Stock = Stock::new("playlot_net_bridge.gd", &["_on_event", "_on_request"]);
    let Some(bridge) = handler.object() else {
        return false;
    };
    if !EVENTS.extends(&bridge) {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    let Some(name) = crate::net_packets::stock_name(&message) else {
        return false;
    };
    let request = name.stringify() == "pg.request";
    if !request && name.stringify() != "pg.event" {
        return false;
    }
    let method = if request { "_on_request" } else { "_on_event" };
    if handler.method_name().is_none_or(|actual| actual != method)
        || EVENTS.own(&bridge) & if request { 2 } else { 1 } != 0
    {
        return false;
    }
    if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server") == request) {
        return true;
    }
    let kind = whole(&message, "kind");
    let Ok(body) = message.get("body").try_to::<PackedByteArray>() else {
        return false;
    };
    let mut reader = gs_sim_snapshot::Reader::new(body.as_slice());
    if kind == if request { 14 } else { 18 } {
        if let Some(inventory) = obj(&bridge, "inventory_net") {
            if request {
                let peer = whole(&message, "sender_peer_id");
                let session = crate::net_glue::int(
                    &bridge
                        .get("_player_of_peer")
                        .call("get", &[peer.to_variant()]),
                );
                inventory::asked(inventory, peer, session, &mut reader);
            } else {
                inventory::heard(inventory, &mut reader);
            }
        }
        return true;
    }
    if request {
        requests::receive(bridge, whole(&message, "sender_peer_id"), kind, &mut reader);
        return true;
    }
    events::receive(bridge, kind, &mut reader)
}

pub(crate) fn server_tick(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    run(bridge.clone(), tick);
    true
}

fn run(mut bridge: Obj, tick: i64) {
    bridge.set("_tick", &tick.to_variant());
    bridge.set("_game_ticked_for", &(-1i64).to_variant());
    if let Some(game) = obj(&bridge, "game") {
        watch(&bridge, &game);
    }
    if !bridge.get("_behaviours").booleanize() {
        pull(&bridge);
    }
    if let Some(net) = obj(&bridge, "net") {
        crate::net_frame::server_tick(net, tick);
    }
    if !ensure_game_ticked(&bridge, tick) {
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
    }
}

pub(crate) fn ensure_game_ticked(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 128 != 0 {
        return false;
    }
    ensure(bridge.clone(), tick);
    true
}

pub(crate) fn record(game: &Obj, tick: i64) {
    let Some(mut hull) = obj(game, "hull_view") else {
        return;
    };
    #[cfg(feature = "hull_view")]
    if let Some(mut view) = obj(&hull, "view") {
        if !flag(&view, "is_server")
            || !obj(game, "body_rules").is_some_and(|rules| flag(&rules, "solid"))
        {
            return;
        }
        let Some(config) = obj(&hull, "_bridge")
            .and_then(|bridge| obj(&bridge, "net"))
            .and_then(|net| obj(&net, "config"))
        else {
            return;
        };
        let capacity = (crate::game_frame::num(&config, "max_rewind_sec")
            * whole(game, "tick_rate") as f64)
            .ceil() as i64
            + 4;
        view.set("capacity", &capacity.to_variant());
        let native = view
            .get("_native")
            .try_to::<Gd<crate::hull_view::GSSimHullView>>()
            .ok()
            .or_else(|| view.call("native_view", &[]).try_to().ok());
        if let Some(native) = native
            && let Ok(players) = game.get("players").try_to::<AnyDictionary>()
        {
            let positions = crate::playlot_port::players::GSSimPlaylotPlayers::new_gd()
                .bind()
                .positions(players);
            let snap = view
                .get("snap_fn")
                .try_to()
                .unwrap_or_else(|_| Callable::invalid());
            crate::hull_view::GSSimHullView::record(
                native,
                tick,
                positions.upcast_any_dictionary(),
                capacity,
                snap,
            );
            return;
        }
    }
    if !hull.is_class("GSSimPlaylotHullView") {
        hull.call("record", &[tick.to_variant()]);
    }
}

fn ensure(mut bridge: Obj, tick: i64) {
    if whole(&bridge, "_game_ticked_for") == tick {
        return;
    }
    let Some(mut game) = obj(&bridge, "game") else {
        return;
    };
    bridge.set("_game_ticked_for", &tick.to_variant());
    let Ok(behaviours) = bridge.get("_behaviours").try_to::<AnyDictionary>() else {
        return;
    };
    let hands = obj(&bridge, "_hands");
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "volumes",
        feature = "net_pull_batch"
    ))]
    let hands = hands.and_then(|hands| {
        hands
            .try_cast::<crate::playlot_port::hands::GSSimPlaylotHands>()
            .ok()
    });
    if let Some(hands) = hands.as_ref() {
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present",
            feature = "volumes",
            feature = "net_pull_batch"
        ))]
        hands.bind().command(behaviours.clone());
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present",
            feature = "volumes",
            feature = "net_pull_batch"
        )))]
        hands.clone().call("command", &[behaviours.to_variant()]);
    }
    crate::playlot_port::game::tick_once(game.clone(), tick);
    record(&game, tick);
    if let Some(hands) = hands {
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present",
            feature = "volumes",
            feature = "net_pull_batch"
        ))]
        hands.bind().run(bridge.clone(), behaviours.clone(), game);
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present",
            feature = "volumes",
            feature = "net_pull_batch"
        )))]
        hands.clone().call(
            "run",
            &[
                bridge.to_variant(),
                behaviours.to_variant(),
                game.to_variant(),
            ],
        );
    }
    if !behaviours.is_empty() {
        pull(&bridge);
    }
    inventory(&bridge, true);
}

pub(crate) fn fill(packet: &mut Obj, net: &Obj, tick: i64) {
    let (Some(clock), Some(mut interp)) = (obj(net, "clock"), obj(net, "interpolator")) else {
        return;
    };
    if !crate::net_clock_frame::synced(&clock) {
        return;
    }
    let alpha = crate::net_clock_frame::render_alpha(&clock, -1.0, -1.0).clamp(-1.0, 2.0);
    let slip = crate::net_clock_frame::receive_slip(&clock, -1.0, -1.0);
    #[cfg(feature = "interp")]
    let delay = super::buffer_calls::stock_interpolator(&interp, 1)
        .map(|native| native.bind().delay_ticks());
    #[cfg(not(feature = "interp"))]
    let delay: Option<f64> = None;
    let delay =
        delay.unwrap_or_else(|| interp.call("delay_ticks", &[]).try_to().unwrap_or_default());
    let drawn = crate::net_clock_frame::received(&clock) as f64 + alpha + slip - delay;
    let lag = (((tick as f64 - drawn) * 4.0).round() as i64).clamp(0, 4095);
    let render = tick as f64 - lag as f64 * 0.25;
    #[cfg(feature = "interp")]
    let pair = super::buffer_calls::stock_interpolator(&interp, 2)
        .map(|native| native.bind().bracket_at(render));
    #[cfg(not(feature = "interp"))]
    let pair: Option<Vector2i> = None;
    let pair = pair.unwrap_or_else(|| {
        interp
            .call("bracket_at", &[render.to_variant()])
            .try_to()
            .unwrap_or(Vector2i::new(-1, -1))
    });
    packet.set("view_lag_q", &lag.to_variant());
    let back = tick - i64::from(pair.x);
    let span = i64::from(pair.y) - i64::from(pair.x);
    if pair.x >= 0 && back < 1024 && span < 64 {
        packet.set("view_back", &back.to_variant());
        packet.set("view_span", &span.to_variant());
    }
}

fn command(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "PlaylotNetCommand")?
        .call("new", &[])
        .try_to()
        .ok()
}

pub(crate) fn client_tick(mut bridge: Obj, tick: i64, move_: Variant, aim: bool) {
    let (Some(mut net), Some(mut game)) = (
        obj(&bridge, "net").filter(|net| !flag(net, "is_server")),
        obj(&bridge, "game"),
    ) else {
        return;
    };
    bridge.set("_tick", &tick.to_variant());
    let (Some(mut packet), Some(clock)) = (command(&bridge), obj(&net, "clock")) else {
        return;
    };
    packet.set("tick", &tick.to_variant());
    packet.set(
        "delta",
        &crate::net_clock_frame::tick_duration(&clock).to_variant(),
    );
    if !move_.is_nil() {
        packet.set("move", &move_);
    }
    packet.set("aim", &aim.to_variant());
    if obj(&game, "hull_view").is_some()
        && obj(&game, "body_rules")
            .is_some_and(|rules| flag(&rules, "solid") && flag(&rules, "unlag"))
    {
        fill(&mut packet, &net, tick);
    }
    if let Some(mut history) = obj(&net, "_local_inputs") {
        input_path::keep(&mut history, &packet);
    }
    let mine = bridge
        .get("_behaviours")
        .call("get", &[bridge.get("local_player_id")]);
    if let Ok(mut mine) = mine.try_to::<Obj>() {
        for (source, dest) in [
            ("move", "last_move"),
            ("aim", "last_aim"),
            ("view_lag_q", "last_view_q"),
            ("view_back", "last_view_back"),
            ("view_span", "last_view_span"),
            ("tick", "last_view_tick"),
        ] {
            mine.set(dest, &packet.get(source));
        }
    }
    if let Some(mut link) = obj(&bridge, "link") {
        let payload = input_path::kept_on(&mut bridge)
            .bind()
            .packet(&net, &packet, 5);
        send(&mut link, Route::Input, 1, payload);
    }
    inventory(&bridge, false);
    if whole(&bridge, "_client_ticked_for") != tick {
        bridge.set("_client_ticked_for", &tick.to_variant());
        crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
        crate::playlot_port::game::timers(game, tick);
    }
}

#[godot_api]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        if peer_id > 0 && !body.is_empty() {
            message(&this.upcast(), peer_id, kind, &body, false);
        }
    }

    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        broadcast(&this.upcast(), kind, &body);
    }

    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        message(&this.upcast(), 1, kind, &body, true);
    }

    #[func(gd_self)]
    fn _inventory_tell(this: Gd<Self>, peer_id: i64, body: PackedByteArray) {
        tell(&this.upcast(), peer_id, 18, &body);
    }

    #[func(gd_self)]
    fn _inventory_ask(this: Gd<Self>, body: PackedByteArray) {
        ask(&this.upcast(), 14, &body);
    }

    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        game_io::outgoing(&this.upcast(), peer_id, payload, delivery)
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
        input(this.upcast(), peer_id, payload)
    }
    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        voice(this.upcast(), peer_id, payload)
    }
    #[func(gd_self)]
    fn _new_command(this: Gd<Self>) -> Option<Obj> {
        command(&this.upcast())
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64, command: Variant, #[opt(default = false)] aim: bool) {
        client_tick(this.upcast(), tick, command, aim)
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
    fn _pull_props(this: Gd<Self>) {
        pull(&this.upcast())
    }
}
