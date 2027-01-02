//! The original four RPCs stay on their channel. A peer is taken from
//! the transport, and the client's own prediction starts at its wire value.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::Obj;
use crate::gs_net::{game_io, game_link::Route, input_path, server_roster};
use crate::{game_frame::obj, net_clock_frame as clock, stock::Stock};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
pub(crate) static BRIDGE: Stock = Stock::new(
    "tpl_bridge.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "_on_event",
        "server_tick",
        "client_tick",
        "_on_request",
        "_tell",
    ],
);
static LINK: Stock = Stock::new(
    "tpl_link.gd",
    &[
        "send_snapshot",
        "send_event",
        "send_input",
        "send_request",
        "_live",
    ],
);
fn write(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 512 != 0 {
        bridge.clone().call(
            "_tell",
            &[peer.to_variant(), kind.to_variant(), body.to_variant()],
        );
        return;
    }
    if let (Some(mut net), Some(mut event)) = (obj(bridge, "net"), obj(bridge, "TplEvent")) {
        crate::net_packets::send_body(&mut net, &mut event, "tpl.event", peer, kind, body, 4);
    }
}
pub(crate) fn server(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    bridge.clone().set("_tick", &tick.to_variant());
    if let Some(net) = obj(bridge, "net") {
        crate::net_frame::server_tick(net, tick);
    }
    true
}
fn command(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "TplCommand")?.call("new", &[]).try_to().ok()
}
fn input(mut bridge: Obj, peer: i64, payload: PackedByteArray) {
    let Some(mut net) = obj(&bridge, "net") else {
        return;
    };
    if payload.len() <= 4
        || !net.get("is_server").booleanize()
        || !net
            .get("_peers")
            .try_to::<Array<i64>>()
            .is_ok_and(|peers| peers.contains(peer))
    {
        return;
    }
    input_path::take_ack(&mut net, peer, &payload, 4);
    let make = Callable::from_object_method(&bridge, "_new_command");
    let inputs = input_path::kept_on(&mut bridge)
        .bind()
        .read(&payload.subarray(4..), &make);
    if !inputs.is_empty()
        && let Some(mut buffer) = input_path::buffer_of(&mut net, &peer.to_variant())
    {
        server_roster::offer_all(&mut buffer, &inputs);
    }
}
pub(super) fn client(mut bridge: Obj, tick: i64, intent: Vector2) {
    let (Some(mut net), Some(mut packet)) = (obj(&bridge, "net"), command(&bridge)) else {
        return;
    };
    let Some(clock) = obj(&net, "clock") else {
        return;
    };
    packet.set("tick", &tick.to_variant());
    packet.set("delta", &clock::tick_duration(&clock).to_variant());
    packet.set("move", &intent.to_variant());
    input_path::round_trip(&mut packet);
    if let Some(mut history) = obj(&net, "_local_inputs") {
        input_path::keep(&mut history, &packet);
    }
    if let Some(mut link) = obj(&bridge, "link") {
        let payload = input_path::kept_on(&mut bridge)
            .bind()
            .packet(&net, &packet, 5);
        if !send(&mut link, Route::Input, 1, &payload) {
            link.call("send_input", &[payload.to_variant()]);
        }
    }
    if let Some(game) = obj(&bridge, "game")
        && let Some(mut player) = game
            .get("players")
            .to::<AnyDictionary>()
            .get(&bridge.get("local_id"))
            .and_then(|v| v.try_to::<Obj>().ok())
    {
        player.set("intent", &packet.get("move"));
    }
    crate::net_frame::predict_tick(&mut net, tick, &Variant::nil());
}
fn live(link: &Obj) -> bool {
    if LINK.own(link) & 16 != 0 {
        return link.clone().call("_live", &[]).booleanize();
    }
    link.clone().try_cast::<Node>().is_ok_and(|node| {
        node.is_inside_tree()
            && node
                .get_multiplayer()
                .is_some_and(|peer| peer.has_multiplayer_peer())
    })
}
pub(crate) fn send(link: &mut Obj, route: Route, peer: i64, payload: &PackedByteArray) -> bool {
    if !LINK.extends(link) {
        return false;
    }
    let (method, mask, peer) = match route {
        Route::Snapshot => ("_rpc_snapshot", 1, peer),
        Route::Event => ("_rpc_event", 2, peer),
        Route::Input => ("_rpc_input", 4, 1),
        Route::Request => ("_rpc_request", 8, 1),
        _ => return false,
    };
    if LINK.own(link) & mask != 0 {
        return false;
    }
    if live(link) {
        link.call(
            "rpc_id",
            &[
                peer.to_variant(),
                StringName::from(method).to_variant(),
                payload.to_variant(),
            ],
        );
    }
    true
}
fn ready(bridge: &mut Obj, peer: i64) {
    if peer <= 0 {
        return;
    }
    bridge
        .get("_ready_peers")
        .call("set", &[peer.to_variant(), true.to_variant()]);
    if bridge
        .get("_player_of_peer")
        .to::<AnyDictionary>()
        .contains_key(peer)
    {
        bridge.call("_admit", &[peer.to_variant()]);
    }
}
fn point(reader: &mut Reader) -> Vector2 {
    Vector2::new(
        reader.read_float_range(0., 1280., 16) as f32,
        reader.read_float_range(0., 720., 16) as f32,
    )
}
fn event(bridge: &mut Obj, kind: i64, payload: PackedByteArray) {
    let (Some(net), Some(mut game)) = (obj(bridge, "net"), obj(bridge, "game")) else {
        return;
    };
    if net.get("is_server").booleanize() {
        return;
    }
    let mut reader = Reader::new(payload.as_slice());
    match kind {
        0 => {
            let id = reader.read_varint();
            let tick = reader.read_bits(32);
            let rate = reader.read_bits(8);
            let snapshots = reader.read_bits(8);
            if reader.exhausted {
                return;
            }
            bridge.set("local_id", &id.to_variant());
            bridge.call("_adopt_rates", &[rate.to_variant(), snapshots.to_variant()]);
            if let Some(mut clock) = obj(&net, "clock") {
                let rtt = bridge
                    .get("rtt_source")
                    .try_to::<Callable>()
                    .ok()
                    .filter(Callable::is_valid)
                    .map_or(0., |source| {
                        source.call(&[]).try_to_relaxed::<f64>().unwrap_or_default()
                    });
                let served = clock::served(&clock);
                clock::sync(
                    &mut clock,
                    tick,
                    rtt,
                    crate::gs_net::batch_calls::traced(),
                    served,
                );
            }
            bridge.emit_signal("hello_received", &[id.to_variant()]);
        }
        1 => {
            let count = reader.read_bits(8);
            let mut rows = Array::<Vector2>::new();
            for _ in 0..count {
                rows.push(point(&mut reader));
            }
            if !reader.exhausted {
                game.set("coins", &rows.to_variant());
            }
        }
        2 => {
            let index = reader.read_bits(8);
            let spot = point(&mut reader);
            let coins = game.get("coins");
            if !reader.exhausted && index < (coins.to::<AnyArray>().len() as i64) {
                coins.call("set", &[index.to_variant(), spot.to_variant()]);
            }
        }
        3 => {
            let net_id = reader.read_varint();
            let peer = reader.read_varint();
            let id = reader.read_varint();
            let name = PackedByteArray::from(reader.read_bytes(64)).get_string_from_utf8();
            if reader.exhausted || bridge.get("_nets").to::<AnyDictionary>().contains_key(id) {
                return;
            }
            let (Some(mut registry), Some(clock)) = (obj(&net, "registry"), obj(&net, "clock"))
            else {
                return;
            };
            let player = game.call("add_player", &[id.to_variant(), name.to_variant()]);
            let identity = bridge.call("_spawn", &[player, peer.to_variant()]);
            registry.call(
                "register",
                &[
                    identity,
                    net_id.to_variant(),
                    clock.get("tick"),
                    net.get("config"),
                ],
            );
        }
        4 => {
            let gone = reader.read_varint();
            if reader.exhausted {
                return;
            }
            for (id, value) in bridge.get("_nets").to::<AnyDictionary>().iter_shared() {
                if value
                    .try_to::<Obj>()
                    .ok()
                    .and_then(|net| obj(&net, "identity"))
                    .is_some_and(|identity| identity.get("net_id").to::<i64>() == gone)
                {
                    bridge.call("_despawn", std::slice::from_ref(&id));
                    game.call("remove_player", &[id]);
                    break;
                }
            }
        }
        5 => {
            let id = PackedByteArray::from(reader.read_bytes(64)).get_string_from_utf8();
            if !reader.exhausted {
                game.call("use_arena", &[StringName::from(&id).to_variant()]);
            }
        }
        _ => {}
    }
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let Some(mut bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge) {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    let Some(name) = crate::net_packets::stock_name(&message) else {
        return false;
    };
    let kind = message.get("kind").to::<i64>();
    match name.stringify().to_string().as_str() {
        "tpl.event"
            if BRIDGE.own(&bridge) & 32 == 0
                && handler
                    .method_name()
                    .is_some_and(|method| method == "_on_event") =>
        {
            event(&mut bridge, kind, message.get("body").to());
        }
        "tpl.request"
            if BRIDGE.own(&bridge) & 256 == 0
                && handler
                    .method_name()
                    .is_some_and(|method| method == "_on_request") =>
        {
            if kind == 0 {
                ready(&mut bridge, message.get("sender_peer_id").to());
            }
        }
        _ => return false,
    }
    true
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTplBridge {
    base: Base<Node>,
}
#[godot_api]
impl GSSimTplBridge {
    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        game_io::outgoing(&this.upcast(), peer_id, payload, delivery);
    }
    #[func(gd_self)]
    fn _new_command(this: Gd<Self>) -> Option<Obj> {
        command(&this.upcast())
    }
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        let mut bridge = this.upcast::<Object>();
        bridge.set("_tick", &tick.to_variant());
        if let Some(net) = obj(&bridge, "net") {
            crate::net_frame::server_tick(net, tick);
        }
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64, intent: Vector2) {
        client(this.upcast(), tick, intent);
    }
    #[func(gd_self)]
    fn receive_input(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        input(this.upcast(), peer_id, payload);
    }
    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) {
        game_io::snapshot(&this.upcast(), payload);
    }
    #[func(gd_self)]
    fn receive_event(this: Gd<Self>, payload: PackedByteArray) {
        game_io::message(&this.upcast(), 1, payload);
    }
    #[func(gd_self)]
    fn receive_request(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        game_io::message(&this.upcast(), peer_id, payload);
    }
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        event(
            &mut this.upcast(),
            message.get("kind").to(),
            message.get("body").to(),
        );
    }
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        if message.get("kind").to::<i64>() == 0 {
            ready(&mut this.upcast(), message.get("sender_peer_id").to());
        }
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        let bridge = this.upcast::<Object>();
        if let (Some(mut net), Some(mut event)) = (obj(&bridge, "net"), obj(&bridge, "TplEvent")) {
            crate::net_packets::send_body(
                &mut net,
                &mut event,
                "tpl.event",
                peer_id,
                kind,
                &body,
                4,
            );
        }
    }
    #[func(gd_self)]
    fn _on_coin_moved(this: Gd<Self>, index: i64, spot: Vector2) {
        let bridge = this.upcast::<Object>();
        let mut writer = Writer::new();
        writer.write_bits(index, 8);
        writer.write_float_range(f64::from(spot.x), 0., 1280., 16);
        writer.write_float_range(f64::from(spot.y), 0., 720., 16);
        let body = PackedByteArray::from(writer.bytes);
        for peer in bridge
            .get("_ready_peers")
            .to::<AnyDictionary>()
            .keys_array()
            .iter_shared()
        {
            write(&bridge, peer.to(), 2, &body);
        }
    }
    #[func(gd_self)]
    fn ask_ready(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        if let (Some(mut net), Some(mut request)) =
            (obj(&bridge, "net"), obj(&bridge, "TplRequest"))
        {
            crate::net_packets::send_body(
                &mut net,
                &mut request,
                "tpl.request",
                1,
                0,
                &PackedByteArray::new(),
                4,
            );
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTplLink {
    base: Base<Node>,
}
#[godot_api]
impl GSSimTplLink {
    #[func(gd_self)]
    fn _live(this: Gd<Self>) -> bool {
        this.is_inside_tree()
            && this
                .get_multiplayer()
                .is_some_and(|peer| peer.has_multiplayer_peer())
    }
    #[func(gd_self)]
    fn send_snapshot(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "send_snapshot");
        send(&mut this.upcast(), Route::Snapshot, peer_id, &payload);
    }
    #[func(gd_self)]
    fn send_event(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "send_event");
        send(&mut this.upcast(), Route::Event, peer_id, &payload);
    }
    #[func(gd_self)]
    fn send_input(this: Gd<Self>, payload: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "send_input");
        send(&mut this.upcast(), Route::Input, 1, &payload);
    }
    #[func(gd_self)]
    fn send_request(this: Gd<Self>, payload: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "send_request");
        send(&mut this.upcast(), Route::Request, 1, &payload);
    }
    #[func(gd_self)]
    fn deliver(this: Gd<Self>, kind: StringName, peer: i64, payload: PackedByteArray) {
        let Some(mut bridge) = obj(&this.upcast(), "bridge") else {
            return;
        };
        let hooks = BRIDGE.own(&bridge);
        match kind.to_string().as_str() {
            "snapshot" if hooks & 8 == 0 => {
                game_io::snapshot(&bridge, payload);
            }
            "event" if hooks & 2 == 0 => {
                game_io::message(&bridge, 1, payload);
            }
            "request" if hooks & 4 == 0 => {
                game_io::message(&bridge, peer, payload);
            }
            "input" if hooks & 16 == 0 => {
                input(bridge, peer, payload);
            }
            "snapshot" => {
                bridge.call("receive_snapshot", &[payload.to_variant()]);
            }
            "event" => {
                bridge.call("receive_event", &[payload.to_variant()]);
            }
            "request" => {
                bridge.call(
                    "receive_request",
                    &[peer.to_variant(), payload.to_variant()],
                );
            }
            "input" => {
                bridge.call("receive_input", &[peer.to_variant(), payload.to_variant()]);
            }
            _ => {}
        }
    }
}
