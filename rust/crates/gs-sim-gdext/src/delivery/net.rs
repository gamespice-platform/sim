//! The bridge owns the wire. Drive and walking are byte-aligned records
//! following the acknowledgement, just as the DD decoder expects.
use super::game::dict;
mod admission;
mod bodies;
mod client;
mod drivers;
mod garage;
mod signals;
mod toys;
mod walk;
use super::tick::GSSimDeliveryTick;
use crate::game_frame::{float, num, obj};
use crate::gs_net::game_link::{self, Route};
use crate::net_bits::stream::write_text;
use crate::net_glue::{fail, success};
use crate::stock::Stock;
pub(crate) use garage::garage_view;
use godot::builtin::AnyArray;
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
pub(crate) use walk::walk_player;
pub(crate) static IO: Stock = Stock::new(
    "dd_net_bridge.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "receive_voice",
    ],
);
static WIRE: Stock = Stock::new(
    "dd_net_bridge.gd",
    &[
        "_tell",
        "_ask",
        "_broadcast",
        "_send_garage",
        "act",
        "ask_act",
        "_on_request",
        "_on_event",
        "notice",
        "_say_to",
        "ask_ready",
        "_admit",
        "_send_trip",
        "peer_of",
        "ask_say",
        "send_chat",
        "send_voice_up",
        "send_voice",
    ],
);
static GAME: Stock = Stock::new("dd_game.gd", &["garage_view", "set_command", "walk"]);
type Obj = Gd<Object>;

static BRIDGE: Stock = Stock::new(
    "dd_net_bridge.gd",
    &[
        "server_tick",
        "client_tick",
        "_send_trip",
        "trip_view_of",
        "peer_of",
    ],
);

fn trip_view(bridge: &mut Obj, key: &Variant) -> VarDictionary {
    let Some(game) = obj(bridge, "game") else {
        return vdict! {"on_road"=>false};
    };
    let Some(driver) = dict(&game, "drivers")
        .get(key)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return vdict! {"on_road"=>false};
    };
    let Some(trip) = obj(&driver, "trip") else {
        return vdict! {"on_road"=>false};
    };
    let mut out = super::frame::trip_facts_of(&game, &driver);
    out.set("on_road", !out.is_empty());
    out.set("falls", &trip.get("falls"));
    out.set("paid", &trip.get("paid"));
    out.set("solo", &driver.get("solo"));
    out
}

fn send_trip(bridge: &mut Obj, key: &Variant) {
    if BRIDGE.own(bridge) & 4 != 0 {
        bridge.call("_send_trip", std::slice::from_ref(key));
        return;
    }
    let peer = if BRIDGE.own(bridge) & 16 != 0 {
        bridge
            .call("peer_of", std::slice::from_ref(key))
            .to::<i64>()
    } else {
        dict(bridge, "_peer_of_key")
            .get(key)
            .map_or(0, |v| v.to::<i64>())
    };
    if peer <= 0 || !dict(bridge, "_ready_peers").contains_key(peer) {
        return;
    }
    let view = if BRIDGE.own(bridge) & 8 != 0 {
        bridge.call("trip_view_of", std::slice::from_ref(key))
    } else {
        trip_view(bridge, key).to_variant()
    };
    tell(bridge, peer, 3, &view);
}

fn json(data: &Variant) -> PackedByteArray {
    let mut out = Writer::new();
    write_text(&mut out, &Json::stringify(data).to_string(), 131072);
    PackedByteArray::from(out.bytes)
}
fn read(body: &PackedByteArray) -> VarDictionary {
    let mut r = Reader::new(body.as_slice());
    let text = PackedByteArray::from(r.read_bytes(131072)).get_string_from_utf8();
    if r.exhausted {
        return VarDictionary::new();
    }
    Json::parse_string(&text).try_to().unwrap_or_default()
}
pub(crate) fn tell(bridge: &mut Obj, peer: i64, kind: i64, data: &Variant) {
    if WIRE.own(bridge) & 1 != 0 {
        bridge.call("_tell", vslice![peer, kind, *data]);
        return;
    }
    if peer <= 0 {
        return;
    }
    let (Some(mut net), Some(mut factory)) = (obj(bridge, "net"), obj(bridge, "DdEvent")) else {
        return;
    };
    crate::net_packets::send_body(
        &mut net,
        &mut factory,
        "delivery.event",
        peer,
        kind,
        &json(data),
        5,
    );
}
pub(crate) fn broadcast(bridge: &mut Obj, kind: i64, data: &VarDictionary) {
    if WIRE.own(bridge) & 4 != 0 {
        bridge.call("_broadcast", vslice![kind, *data]);
        return;
    }
    if data.is_empty() {
        return;
    }
    let Some(mut net) = obj(bridge, "net") else {
        return;
    };
    let Some(mut factory) = obj(bridge, "DdEvent") else {
        return;
    };
    let bytes = json(&data.to_variant());
    for peer in dict(bridge, "_ready_peers").keys_shared() {
        let peer = peer.to::<i64>();
        if WIRE.own(bridge) & 1 != 0 {
            bridge.call("_tell", vslice![peer, kind, *data]);
        } else if peer > 0 {
            crate::net_packets::send_body(
                &mut net,
                &mut factory,
                "delivery.event",
                peer,
                kind,
                &bytes,
                5,
            );
        }
    }
}
fn ask(bridge: &mut Obj, kind: i64, data: &VarDictionary) {
    if WIRE.own(bridge) & 2 != 0 {
        bridge.call("_ask", vslice![kind, *data]);
        return;
    }
    let (Some(mut net), Some(mut factory)) = (obj(bridge, "net"), obj(bridge, "DdRequest")) else {
        return;
    };
    if net.get("is_server").booleanize() {
        return;
    }
    crate::net_packets::send_body(
        &mut net,
        &mut factory,
        "delivery.request",
        1,
        kind,
        &json(&data.to_variant()),
        4,
    );
}
pub(crate) fn ask_act(bridge: &mut Obj, action: &GString, args: VarDictionary) {
    if WIRE.own(bridge) & 32 != 0 {
        bridge.call("ask_act", vslice![*action, args]);
        return;
    }
    let mut body = args.duplicate_shallow();
    body.set("action", action);
    ask(bridge, 1, &body);
}
pub(crate) fn act(bridge: &mut Obj, key: &StringName, args: VarDictionary) -> Variant {
    if WIRE.own(bridge) & 16 != 0 {
        return bridge.call("act", vslice![*key, args]);
    }
    let Some(mut game) = obj(bridge, "game") else {
        return Variant::nil();
    };
    super::game::act(&mut game, key, args)
}
fn peer_of(bridge: &mut Obj, key: &StringName) -> i64 {
    if WIRE.own(bridge) & 8192 != 0 {
        return bridge.call("peer_of", vslice![*key]).to();
    }
    dict(bridge, "_peer_of_key").get(key).map_or(0, |v| v.to())
}
fn garage(bridge: &mut Obj, key: &StringName) {
    if WIRE.own(bridge) & 8 != 0 {
        bridge.call("_send_garage", vslice![*key]);
        return;
    }
    let peer = peer_of(bridge, key);
    if peer <= 0 || !dict(bridge, "_ready_peers").contains_key(peer) {
        return;
    }
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let view = garage_view(&mut game, key).to_variant();
    tell(bridge, peer, 4, &view);
}
fn notice(bridge: &mut Obj, peer: i64, text: &GString) {
    if WIRE.own(bridge) & 256 != 0 {
        bridge.call("notice", vslice![peer, *text]);
        return;
    }
    tell(
        bridge,
        peer,
        5,
        &vdict! {"text"=>text,"tone"=>"info"}.to_variant(),
    );
}
fn request(bridge: &mut Obj, packet: &Obj) {
    if obj(bridge, "net").is_none_or(|net| !net.get("is_server").booleanize()) {
        return;
    }
    let peer = packet.get("sender_peer_id").to::<i64>();
    match packet.get("kind").to::<i64>() {
        0 => {
            admission::admit(bridge, peer);
        }
        1 => {
            let Some(key) = dict(bridge, "_player_of_peer")
                .get(peer)
                .and_then(|v| v.try_to_relaxed::<StringName>().ok())
                .filter(|k| !k.is_empty())
            else {
                return;
            };
            let args = read(&packet.get("body").to());
            if args.get("action").is_some_and(|v| v.stringify() == "say") {
                let channel = StringName::from(
                    &args
                        .get("channel")
                        .map_or_else(|| GString::from("all"), |v| v.stringify()),
                );
                let text = args
                    .get("text")
                    .map_or_else(GString::new, |v| v.stringify());
                bridge.emit_signal("say_requested", vslice![peer, channel, text]);
                return;
            }
            let done = act(bridge, &key, args);
            if let Ok(done) = done.try_to::<Obj>()
                && !done.get("ok").booleanize()
                && let Some(error) = obj(&done, "error")
            {
                notice(bridge, peer, &error.get("message").stringify());
            }
            garage(bridge, &key);
            send_trip(bridge, &key.to_variant());
        }
        _ => {}
    }
}
pub(crate) fn dispatch(handler: &Callable, packet: &Variant) -> bool {
    let Some(mut bridge) = handler.object().filter(|b| WIRE.extends(b)) else {
        return false;
    };
    let Ok(packet) = packet.try_to::<Obj>() else {
        return false;
    };
    let Some(name) = crate::net_packets::stock_name(&packet) else {
        return false;
    };
    let Some(method) = handler.method_name() else {
        return false;
    };
    if method == "_on_request"
        && name.stringify() == "delivery.request"
        && WIRE.own(&bridge) & 64 == 0
    {
        request(&mut bridge, &packet);
        return true;
    }
    if method == "_on_event" && name.stringify() == "delivery.event" && WIRE.own(&bridge) & 128 == 0
    {
        event(&mut bridge, &packet);
        return true;
    }
    false
}
fn event(bridge: &mut Obj, packet: &Obj) {
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    if obj(bridge, "net").is_none_or(|net| net.get("is_server").booleanize()) {
        return;
    }
    let data = read(&packet.get("body").to());
    let kind = packet.get("kind").to::<i64>();
    let value = |name: &str| data.get(name).unwrap_or_default();
    let text = |name: &str| data.get(name).map_or_else(GString::new, |v| v.stringify());
    match kind {
        0 => {
            admission::hello(bridge, &data);
        }
        1 | 2 | 11 | 14 | 15 => drivers::apply(bridge, kind, &data),
        7 | 8 => bodies::apply(bridge, kind, &data),
        3 | 4 => {
            let (field, signal) = if kind == 3 {
                ("trip_view", "trip_received")
            } else {
                ("garage_view", "garage_received")
            };
            bridge.set(field, &data.to_variant());
            bridge.emit_signal(signal, vslice![data]);
        }
        5 => {
            let wire = value("wire");
            if wire.try_to::<VarDictionary>().is_ok() {
                bridge.emit_signal("chat_received", vslice![wire]);
            } else {
                let message = text("text");
                let tone = data
                    .get("tone")
                    .map_or_else(|| GString::from("info"), |v| v.stringify());
                bridge.emit_signal("said", vslice![message, tone]);
                bridge.emit_signal("notice_received", vslice![message]);
            }
        }
        6 => admission::apply_weather(&mut game, &data),
        9 => {
            if let Ok(at) = value("at").try_to::<AnyArray>()
                && at.len() == 3
            {
                let pos = Vector3::new(
                    float(&at.at(0)) as f32,
                    float(&at.at(1)) as f32,
                    float(&at.at(2)) as f32,
                );
                game.emit_signal(
                    "boulder_dropped",
                    vslice![StringName::from(&text("route")), pos],
                );
            }
        }
        10 => {
            let id = StringName::from(&text("mountain"));
            let routes = value("routes").try_to::<VarArray>().unwrap_or_default();
            game.call("adopt_documents", vslice![routes, id, value("map")]);
            bridge.emit_signal("mountain_received", vslice![id, text("name")]);
        }
        12 => {
            let mut ids = PackedInt64Array::new();
            if let Ok(rows) = value("ids").try_to::<AnyArray>() {
                for raw in rows.iter_shared() {
                    ids.push(float(&raw) as i64);
                }
            }
            toys::apply(bridge, StringName::from(&text("map")), ids);
        }
        13 => {
            if let Some(mut disasters) = obj(&game, "disasters")
                && disasters.call("linked", &[]).booleanize()
            {
                disasters.call("receive", vslice![data]);
            }
        }
        _ => {}
    }
}
fn duration(net: &Obj) -> f64 {
    obj(net, "clock").map_or(1. / 60., |clock| {
        crate::net_clock_frame::tick_duration(&clock)
    })
}

pub(crate) fn server_tick(bridge: &mut Obj, tick: i64) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("server_tick", vslice![tick]);
        return;
    }
    bridge.set("_tick", &tick.to_variant());
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let net = obj(bridge, "net");
    super::game::step(&mut game, net.as_ref().map_or(1. / 60., duration));
    if let Some(net) = net {
        let mirror = crate::body_mirror::GSSimBodyMirror::new_gd();
        mirror.bind().pull_all(dict(bridge, "_entities"));
        if let Ok(toys) = bridge.get("_toy_nets").try_to::<AnyArray>() {
            mirror.bind().pull_list(toys);
        }
        crate::net_frame::server_tick(net, tick);
    }
    if tick % 10 == 0
        && let Ok(native) = game.get("_native_tick").try_to::<Gd<GSSimDeliveryTick>>()
    {
        let due = native
            .bind()
            .trips_due(dict(&game, "drivers"), dict(bridge, "_peer_of_key"));
        for key in due.iter_shared() {
            send_trip(bridge, &key);
        }
    }
}

fn drive(cmd: &Obj) -> PackedByteArray {
    let mut out = Writer::new();
    for name in ["throttle", "steer"] {
        out.write_bits((num(cmd, name).clamp(-1., 1.) * 127.).round() as i64, 8);
    }
    out.write_bits((num(cmd, "brake").clamp(0., 1.) * 255.).round() as i64, 8);
    out.write_bits(i64::from(cmd.get("handbrake").booleanize()), 1);
    PackedByteArray::from(out.bytes.as_slice())
}

fn read_drive(bridge: &Obj, bytes: &PackedByteArray) -> Option<Obj> {
    let mut factory = obj(bridge, "_command_script")?;
    let mut command = factory.call("new", &[]).try_to::<Obj>().ok()?;
    let mut r = Reader::new(bytes.as_slice());
    let throttle = (r.read_int(8) as f64 / 127.).clamp(-1., 1.);
    let steer = (r.read_int(8) as f64 / 127.).clamp(-1., 1.);
    let brake = r.read_bits(8) as f64 / 255.;
    let handbrake = r.read_bits(1) != 0;
    if !r.exhausted {
        command.set("throttle", &throttle.to_variant());
        command.set("steer", &steer.to_variant());
        command.set("brake", &brake.to_variant());
        command.set("handbrake", &handbrake.to_variant());
    }
    Some(command)
}
fn read_walk(bytes: &PackedByteArray) -> Option<(Vector3, f64)> {
    let mut r = Reader::new(bytes.as_slice());
    if r.read_bits(1) == 0 || r.exhausted {
        return None;
    }
    let at = Vector3::new(
        r.read_float32() as f32,
        r.read_float32() as f32,
        r.read_float32() as f32,
    );
    let yaw = r.read_angle(10).to_radians();
    (!r.exhausted).then_some((at, yaw))
}
fn input(bridge: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    let Some(mut net) = obj(bridge, "net").filter(|n| n.get("is_server").booleanize()) else {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "Only the server takes input.",
        );
    };
    let Some(key) = dict(bridge, "_player_of_peer")
        .get(peer)
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
        .filter(|key| !key.is_empty())
    else {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "That peer has no player.",
        );
    };
    if payload.len() <= 4 {
        return fail(
            &mut result,
            &"parse".to_variant(),
            "Input packet is too short.",
        );
    }
    crate::gs_net::input_path::take_ack(&mut net, peer, &payload, 4);
    let Some(mut game) = obj(bridge, "game") else {
        return Variant::nil();
    };
    let drive = payload.subarray(4..payload.len().min(8));
    if let Some(command) = read_drive(bridge, &drive) {
        if GAME.own(&game) & 2 != 0 {
            game.call("set_command", vslice![key, command]);
        } else if let Some(mut driver) = dict(&game, "drivers")
            .get(&key)
            .and_then(|v| v.try_to::<Obj>().ok())
        {
            driver.set("command", &command.to_variant());
        }
    }
    if payload.len() > 8
        && let Some((at, yaw)) = read_walk(&payload.subarray(8..))
    {
        walk_player(&mut game, &key, at, yaw);
    }
    success(&mut result, &true.to_variant())
}
fn voice(bridge: &mut Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    if obj(bridge, "net").is_some_and(|net| net.get("is_server").booleanize()) {
        bridge.emit_signal("voice_requested", vslice![peer, payload]);
        if let Ok(relay) = bridge.get("voice_relay_fn").try_to::<Callable>()
            && relay.is_valid()
        {
            crate::voice_port::route::incoming(&relay, peer, payload);
        }
    } else {
        bridge.emit_signal("voice_arrived", vslice![payload]);
    }
    success(&mut result, &true.to_variant())
}
fn voice_send(bridge: &Obj, peer: i64, payload: PackedByteArray) {
    if let Some(mut link) = obj(bridge, "link") {
        game_link::send(&mut link, Route::Voice, peer, payload);
    }
}
pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    let own = IO.own(bridge);
    match route {
        Route::Input if own & 16 == 0 => {
            input(bridge, peer, payload);
        }
        Route::Voice if own & 32 == 0 => {
            voice(&mut bridge.clone(), peer, payload);
        }
        _ => return false,
    }
    true
}
fn walk(report: &AnyArray) -> PackedByteArray {
    let mut out = Writer::new();
    let walking = report.len() == 2;
    out.write_bits(i64::from(walking), 1);
    if walking {
        let at = report.at(0).to::<Vector3>();
        for component in [at.x, at.y, at.z] {
            out.write_float32(f64::from(component));
        }
        out.write_angle(float(&report.at(1)).to_degrees(), 10);
    }
    PackedByteArray::from(out.bytes.as_slice())
}

pub(crate) fn client_tick(bridge: &mut Obj, tick: i64, command: Option<Obj>) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 2 != 0 {
        bridge.call("client_tick", vslice![tick, command]);
        return;
    }
    let (Some(mut net), Some(mut game)) = (obj(bridge, "net"), obj(bridge, "game")) else {
        return;
    };
    if net.get("is_server").booleanize() {
        return;
    }
    bridge.set("_tick", &tick.to_variant());
    game.set("tick", &tick.to_variant());
    crate::net_frame::predict_tick(&mut net, tick, &Variant::nil());
    super::game::step(&mut game, duration(&net));
    let (Some(mut link), Some(cmd)) = (obj(bridge, "link"), command) else {
        return;
    };
    if bridge.get("local_key").stringify().is_empty() {
        return;
    }
    let mut payload = crate::gs_net::input_path::encode_ack(&net);
    payload.extend_array(&drive(&cmd));
    if let Ok(report) = bridge.get("walk_report").try_to::<AnyArray>() {
        payload.extend_array(&walk(&report));
    }
    crate::gs_net::game_link::send(
        &mut link,
        crate::gs_net::game_link::Route::Input,
        1,
        payload,
    );
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn send_trip(mut bridge: Obj, key: StringName) {
        let _entered = crate::stock::entered(&bridge, "_send_trip");
        send_trip(&mut bridge, &key.to_variant());
    }
    #[func]
    fn trip_view(mut bridge: Obj, key: StringName) -> VarDictionary {
        trip_view(&mut bridge, &key.to_variant())
    }

    #[func]
    fn server_tick(mut bridge: Obj, tick: i64) {
        let _entered = crate::stock::entered(&bridge, "server_tick");
        server_tick(&mut bridge, tick);
    }
    #[func]
    fn client_tick(mut bridge: Obj, tick: i64, command: Option<Obj>) {
        let _entered = crate::stock::entered(&bridge, "client_tick");
        client_tick(&mut bridge, tick, command);
    }
    #[func]
    fn write_json(data: Variant) -> PackedByteArray {
        json(&data)
    }
    #[func]
    fn read_json(mut reader: Gd<crate::net_bits::stream::GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            let text = PackedByteArray::from(r.read_bytes(131072)).get_string_from_utf8();
            if r.exhausted {
                return VarDictionary::new();
            }
            Json::parse_string(&text).try_to().unwrap_or_default()
        })
    }
    #[func]
    fn tell(mut bridge: Obj, peer: i64, kind: i64, data: VarDictionary) {
        let _entered = crate::stock::entered(&bridge, "_tell");
        tell(&mut bridge, peer, kind, &data.to_variant());
    }
    #[func]
    fn broadcast(mut bridge: Obj, kind: i64, data: VarDictionary) {
        let _entered = crate::stock::entered(&bridge, "_broadcast");
        broadcast(&mut bridge, kind, &data);
    }
    #[func]
    fn ask(mut bridge: Obj, kind: i64, data: VarDictionary) {
        let _entered = crate::stock::entered(&bridge, "_ask");
        ask(&mut bridge, kind, &data);
    }
    #[func]
    fn ask_act(mut bridge: Obj, action: GString, args: VarDictionary) {
        let _entered = crate::stock::entered(&bridge, "ask_act");
        ask_act(&mut bridge, &action, args);
    }
    #[func]
    fn act(mut bridge: Obj, key: StringName, args: VarDictionary) -> Variant {
        let _entered = crate::stock::entered(&bridge, "act");
        act(&mut bridge, &key, args)
    }
    #[func]
    fn send_garage(mut bridge: Obj, key: StringName) {
        let _entered = crate::stock::entered(&bridge, "_send_garage");
        garage(&mut bridge, &key);
    }
    #[func]
    fn request(mut bridge: Obj, packet: Obj) {
        request(&mut bridge, &packet);
    }
    #[func]
    fn event(mut bridge: Obj, packet: Obj) {
        event(&mut bridge, &packet);
    }
    #[func]
    fn notice(mut bridge: Obj, peer: i64, text: GString) {
        let _entered = crate::stock::entered(&bridge, "notice");
        notice(&mut bridge, peer, &text);
    }
    #[func]
    fn receive_input(bridge: Obj, peer: i64, payload: PackedByteArray) -> Variant {
        input(&bridge, peer, payload)
    }
    #[func]
    fn receive_voice(mut bridge: Obj, peer: i64, payload: PackedByteArray) -> Variant {
        voice(&mut bridge, peer, payload)
    }
    #[func]
    fn send_voice(bridge: Obj, peer: i64, payload: PackedByteArray) {
        voice_send(&bridge, peer, payload);
    }
    #[func]
    fn send_chat(mut bridge: Obj, peer: i64, wire: VarDictionary) {
        if obj(&bridge, "link").is_none() {
            return;
        }
        let text = |name: &str| wire.get(name).map_or_else(GString::new, |v| v.stringify());
        let line = format!("{}: {}", text("from"), text("text"));
        tell(
            &mut bridge,
            peer,
            5,
            &vdict! {"text"=>line,"tone"=>"chat","wire"=>&wire}.to_variant(),
        );
    }
    #[func]
    fn say_to(mut bridge: Obj, key: StringName, text: GString, tone: GString) {
        let peer = peer_of(&mut bridge, &key);
        if peer > 0 {
            tell(
                &mut bridge,
                peer,
                5,
                &vdict! {"text"=>&text,"tone"=>&tone}.to_variant(),
            );
        }
    }
    #[func]
    fn ask_say(mut bridge: Obj, channel: StringName, text: GString) {
        ask_act(
            &mut bridge,
            &GString::from("say"),
            vdict! {"channel"=>&GString::from(&channel),"text"=>&text},
        );
    }
    #[func]
    fn walk_player(mut game: Obj, key: StringName, at: Vector3, yaw: f64) -> bool {
        let _entered = crate::stock::entered(&game, "walk");
        walk_player(&mut game, &key, at, yaw)
    }
    #[func]
    fn walkable(mut game: Obj, at: Vector3) -> bool {
        let _entered = crate::stock::entered(&game, "walkable");
        walk::walkable(&mut game, at)
    }
    #[func]
    fn put_on_foot(mut game: Obj, mut driver: Obj, where_: Transform3D) {
        let _entered = crate::stock::entered(&game, "_put_on_foot");
        walk::place(&mut game, &mut driver, where_);
    }
    #[func]
    fn garage_view(mut game: Obj, key: StringName) -> VarDictionary {
        let _entered = crate::stock::entered(&game, "garage_view");
        garage_view(&mut game, &key)
    }
    #[func]
    fn write_drive(command: Obj) -> PackedByteArray {
        drive(&command)
    }
}
