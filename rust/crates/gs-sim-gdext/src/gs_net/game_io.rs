//! Game bridges share a packet entry point. A game's own receive or send hook
//! still takes precedence when a bridge specialises the transport.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::game_link::{Route, send};
use crate::game_frame::obj;
use crate::net_glue::{fail, flag};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
#[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
static WO: Stock = Stock::new(
    "wo_net_bridge.gd",
    &[
        "receive_input",
        "receive_voice",
        "_broadcast",
        "_tell",
        "_ask",
        "send_voice",
    ],
);
#[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
pub(crate) const WO_CHANNEL: super::match_link::Channel = super::match_link::Channel {
    event: "_event_type",
    request: "WoRequest",
    event_name: "wo.event",
    request_name: "wo.request",
    request_bits: 4,
};
static IO: Stock = Stock::new(
    "gs_game_net_io.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
    ],
);

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameNetIo {
    base: Base<Node>,
}

pub(crate) fn outgoing(bridge: &Obj, peer: i64, payload: PackedByteArray, delivery: i64) {
    let Some(mut link) = obj(bridge, "link") else {
        return;
    };
    let route = if delivery == 1 {
        Route::Snapshot
    } else if obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        Route::Event
    } else {
        Route::Request
    };

    #[cfg(all(
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "coin_grab"
    ))]
    if super::template::send(&mut link, route, peer, &payload) {
        return;
    }
    send(&mut link, route, peer, payload);
}

fn hooks(bridge: &Obj) -> Option<u32> {
    #[cfg(feature = "net_bits")]
    if crate::delivery::net::IO.extends(bridge) {
        return Some(crate::delivery::net::IO.own(bridge));
    }
    #[cfg(all(
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "coin_grab"
    ))]
    if super::template::BRIDGE.extends(bridge) {
        return Some(super::template::BRIDGE.own(bridge));
    }

    #[cfg(all(
        feature = "deathrun",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::deathrun_port::net::BRIDGE.extends(bridge) {
        return Some(crate::deathrun_port::net::BRIDGE.own(bridge));
    }
    #[cfg(all(feature = "witches", feature = "net_bits"))]
    if crate::lm_port::net::BRIDGE.extends(bridge) {
        return Some(crate::lm_port::net::BRIDGE.own(bridge));
    }
    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::buses_port::net::IO.extends(bridge) {
        return Some(crate::buses_port::net::IO.own(bridge));
    }
    #[cfg(all(
        feature = "brain",
        feature = "decks",
        feature = "motor",
        feature = "volumes",
        feature = "players",
        feature = "weapon",
        feature = "killview",
        feature = "events",
        feature = "present",
        feature = "hull_view",
        feature = "rank",
        feature = "doors",
        feature = "crowd",
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net",
        feature = "interp"
    ))]
    if crate::smash::net::IO.extends(bridge) {
        return Some(crate::smash::net::IO.own(bridge));
    }
    if IO.extends(bridge) {
        return Some(IO.own(bridge));
    }
    #[cfg(all(feature = "playlot", feature = "net_bits"))]
    if super::playlot::BRIDGE.extends(bridge) {
        return Some(super::playlot::BRIDGE.own(bridge));
    }
    #[cfg(all(feature = "airdrift", feature = "net_bits"))]
    if super::airdrift::BRIDGE.extends(bridge) {
        return Some(super::airdrift::BRIDGE.own(bridge));
    }
    #[cfg(all(feature = "net_bits", feature = "hunger", feature = "motor2d"))]
    if super::hungry::BRIDGE.extends(bridge) {
        return Some(super::hungry::BRIDGE.own(bridge));
    }
    #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
    if super::prop_hunt::BRIDGE.extends(bridge) {
        return Some(super::prop_hunt::BRIDGE.own(bridge));
    }
    #[cfg(all(
        feature = "deathrun",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits"
    ))]
    if crate::hide_seek_port::net::BRIDGE.extends(bridge) {
        return Some(crate::hide_seek_port::net::BRIDGE.own(bridge));
    }
    #[cfg(all(
        feature = "brain",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits"
    ))]
    if crate::murder::net::BRIDGE.extends(bridge) {
        return Some(crate::murder::net::BRIDGE.own(bridge));
    }
    None
}

pub(crate) fn deliver(callback: &Variant, peer: i64, payload: PackedByteArray, delivery: i64) {
    let Ok(callable) = callback.try_to::<Callable>() else {
        return;
    };
    if callable
        .method_name()
        .is_some_and(|method| method == "_send")
        && let Some(bridge) = callable.object()
        && hooks(&bridge).is_some_and(|hooks| hooks & 1 == 0)
    {
        outgoing(&bridge, peer, payload, delivery);
        return;
    }
    callable.call(&[
        peer.to_variant(),
        payload.to_variant(),
        delivery.to_variant(),
    ]);
}

pub(crate) fn message(bridge: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    let Some(net) = obj(bridge, "net") else {
        return fail(&mut result, &"state".to_variant(), "No manager.");
    };
    crate::net_packets::packet(net, payload, peer, result)
}

pub(crate) fn snapshot(bridge: &Obj, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    let Some(net) = obj(bridge, "net").filter(|net| !flag(net, "is_server")) else {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "Only a client receives these.",
        );
    };
    if let Ok(rtt) = bridge.get("rtt_source").try_to::<Callable>()
        && rtt.is_valid()
        && let Some(stats) = obj(&net, "stats")
    {
        let sample = rtt.call(&[]);
        crate::net_say::note_rtt(
            &stats,
            sample
                .try_to::<f64>()
                .unwrap_or_else(|_| sample.try_to_relaxed::<i64>().unwrap_or_default() as f64),
        );
    }
    crate::net_packets::snapshot(net, payload, result)
}

pub(crate) fn voice_frame(bridge: &Obj, method: &StringName, bytes: &PackedByteArray) -> bool {
    static GAMES: [Stock; 9] = [
        Stock::new("hs_net_bridge.gd", &["send_voice"]),
        Stock::new("mm_net_bridge.gd", &["send_voice"]),
        Stock::new("ph_net_bridge.gd", &["send_voice"]),
        Stock::new("dr_net_bridge.gd", &["send_voice"]),
        Stock::new("wo_net_bridge.gd", &["send_voice"]),
        Stock::new("bfh_net_bridge.gd", &["send_voice"]),
        Stock::new("sc_net_bridge.gd", &["send_voice"]),
        Stock::new("dd_net_bridge.gd", &["send_voice_up"]),
        Stock::new("lm_net_bridge.gd", &["send_voice_up"]),
    ];
    let Some(index) = GAMES.iter().position(|game| game.extends(bridge)) else {
        return false;
    };
    if GAMES[index].own(bridge) != 0 {
        return false;
    }
    if index < 7 {
        if *method != "send_voice" {
            return false;
        }
        if obj(bridge, "net").is_none_or(|net| flag(&net, "is_server")) {
            return true;
        }
    } else if *method != "send_voice_up" {
        return false;
    }
    if let Some(mut link) = obj(bridge, "link") {
        send(&mut link, Route::Voice, 1, bytes.clone());
    }
    true
}

pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    let Some(hooks) = hooks(bridge) else {
        return false;
    };
    match route {
        #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
        Route::Input if WO.extends(bridge) && WO.own(bridge) & 1 == 0 => {
            input(bridge.clone(), peer, payload)
        }
        #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
        Route::Voice if WO.extends(bridge) && WO.own(bridge) & 2 == 0 => {
            super::match_link::voice(bridge, peer, payload)
        }
        #[cfg(feature = "net_bits")]
        Route::Input | Route::Voice
            if crate::delivery::net::IO.extends(bridge)
                && crate::delivery::net::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(
            feature = "deathrun",
            feature = "net_bits",
            feature = "motor",
            feature = "net_pack",
            feature = "weapon_net"
        ))]
        Route::Input | Route::Voice
            if crate::deathrun_port::net::BRIDGE.extends(bridge)
                && crate::deathrun_port::net::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(feature = "witches", feature = "net_bits"))]
        Route::Input | Route::Voice
            if crate::lm_port::net::BRIDGE.extends(bridge)
                && crate::lm_port::net::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(
            feature = "buses",
            feature = "vehicle",
            feature = "playlot",
            feature = "motor",
            feature = "volumes",
            feature = "events",
            feature = "players",
            feature = "weapon",
            feature = "present",
            feature = "killview",
            feature = "hull_view",
            feature = "rank",
            feature = "net_bits",
            feature = "net_core",
            feature = "snapshot",
            feature = "net_pack",
            feature = "weapon_net"
        ))]
        Route::Input | Route::Voice
            if crate::buses_port::net::IO.extends(bridge)
                && crate::buses_port::net::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(
            feature = "brain",
            feature = "decks",
            feature = "motor",
            feature = "volumes",
            feature = "players",
            feature = "weapon",
            feature = "killview",
            feature = "events",
            feature = "present",
            feature = "hull_view",
            feature = "rank",
            feature = "doors",
            feature = "crowd",
            feature = "net_core",
            feature = "net_bits",
            feature = "snapshot",
            feature = "net_pack",
            feature = "weapon_net",
            feature = "interp"
        ))]
        Route::Input | Route::Voice
            if crate::smash::net::IO.extends(bridge)
                && crate::smash::net::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        Route::Snapshot if hooks & 8 == 0 => snapshot(bridge, payload),
        Route::Event if hooks & 2 == 0 => message(bridge, 1, payload),
        Route::Request if hooks & 4 == 0 => message(bridge, peer, payload),
        #[cfg(all(feature = "playlot", feature = "net_bits"))]
        Route::Input | Route::Voice
            if super::playlot::BRIDGE.extends(bridge)
                && super::playlot::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(feature = "airdrift", feature = "net_bits"))]
        Route::Input | Route::Voice | Route::VoiceFrame
            if super::airdrift::BRIDGE.extends(bridge)
                && super::airdrift::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(feature = "net_bits", feature = "hunger", feature = "motor2d"))]
        Route::Input | Route::Voice
            if super::hungry::BRIDGE.extends(bridge)
                && super::hungry::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
        Route::Input | Route::Voice
            if super::prop_hunt::BRIDGE.extends(bridge)
                && super::prop_hunt::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(
            feature = "deathrun",
            feature = "doors",
            feature = "crowd",
            feature = "net_bits"
        ))]
        Route::Input | Route::Voice
            if crate::hide_seek_port::net::BRIDGE.extends(bridge)
                && crate::hide_seek_port::net::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        #[cfg(all(
            feature = "brain",
            feature = "doors",
            feature = "crowd",
            feature = "net_bits"
        ))]
        Route::Input | Route::Voice
            if crate::murder::net::BRIDGE.extends(bridge)
                && crate::murder::net::incoming(bridge, route, peer, payload.clone()) =>
        {
            return true;
        }
        _ => return false,
    };
    true
}

#[godot_api]
impl GSSimGameNetIo {
    #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
    #[func(gd_self)]
    fn _new_command(this: Gd<Self>) -> Option<Obj> {
        obj(&this.upcast(), "_packet_type")?
            .call("new", &[])
            .try_to()
            .ok()
    }
    #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
    #[func(gd_self)]
    fn receive_input(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        input(this.upcast(), peer_id, payload)
    }
    #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        super::match_link::voice(&this.upcast(), peer_id, payload)
    }
    #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        WO_CHANNEL.broadcast(&this.upcast(), kind, &body)
    }
    #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        WO_CHANNEL.tell(&this.upcast(), peer_id, kind, &body)
    }
    #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        WO_CHANNEL.ask(&this.upcast(), kind, &body)
    }
    #[cfg(all(feature = "course", feature = "hazards", feature = "net_bits"))]
    #[func(gd_self)]
    fn send_voice(this: Gd<Self>, payload: PackedByteArray) {
        let bridge = this.upcast::<Object>();
        if obj(&bridge, "net").is_some_and(|n| !flag(&n, "is_server"))
            && let Some(mut link) = obj(&bridge, "link")
        {
            send(&mut link, Route::Voice, 1, payload)
        }
    }
    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        outgoing(&this.upcast(), peer_id, payload, delivery)
    }

    #[func(gd_self)]
    fn receive_event(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        message(&this.upcast(), 1, payload)
    }

    #[func(gd_self)]
    fn receive_request(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        message(&this.upcast(), peer_id, payload)
    }

    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        snapshot(&this.upcast(), payload)
    }
}

#[cfg(feature = "net_bits")]
pub(crate) fn input(mut bridge: Obj, peer: i64, payload: PackedByteArray) -> Variant {
    use super::input_path;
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

#[cfg(feature = "net_bits")]
pub(crate) fn fill(packet: &mut Obj, net: &Obj, tick: i64) {
    fill_view(packet, net, tick, ["view_lag_q", "view_back", "view_span"]);
}
#[cfg(feature = "net_bits")]
pub(crate) fn fill_view(packet: &mut Obj, net: &Obj, tick: i64, fields: [&str; 3]) {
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
    packet.set(fields[0], &lag.to_variant());
    let back = tick - i64::from(pair.x);
    let span = i64::from(pair.y) - i64::from(pair.x);
    if pair.x >= 0 && back < 1024 && span < 64 {
        packet.set(fields[1], &back.to_variant());
        packet.set(fields[2], &span.to_variant());
    }
}

#[cfg(feature = "net_bits")]
pub(crate) fn action(
    handler: &Callable,
    message: &Variant,
    stock: &Stock,
    prefix: &str,
) -> Option<(Obj, bool, i64, i64, PackedByteArray)> {
    let bridge = handler.object()?;
    let request = match handler.method_name()?.to_string().as_str() {
        "_on_event" => false,
        "_on_request" => true,
        _ => return None,
    };
    if !stock.extends(&bridge) || stock.own(&bridge) & (1 << u32::from(request)) != 0 {
        return None;
    }
    let message = message.try_to::<Obj>().ok()?;
    let name = crate::net_packets::stock_name(&message)?.stringify();
    let event = if request { "request" } else { "event" };
    if name.to_string() != format!("{prefix}.{event}") {
        return None;
    }
    let peer = message
        .get("sender_peer_id")
        .try_to_relaxed::<i64>()
        .unwrap_or_default();
    Some((
        bridge,
        request,
        peer,
        message.get("kind").to(),
        message.get("body").to(),
    ))
}

#[cfg(feature = "net_bits")]
pub(crate) fn session(bridge: &Obj, peer: i64) -> i64 {
    bridge
        .get("_player_of_peer")
        .to::<godot::builtin::AnyDictionary>()
        .get(peer)
        .map_or(0, |v| v.to())
}

#[cfg(feature = "net_bits")]
pub(crate) fn say(bridge: &mut Obj, peer: i64, r: &mut gs_sim_snapshot::Reader) {
    let channel = PackedByteArray::from(r.read_bytes(24)).get_string_from_utf8();
    let text = PackedByteArray::from(r.read_bytes(200)).get_string_from_utf8();
    if !r.exhausted {
        bridge.emit_signal(
            "say_requested",
            vslice![peer, StringName::from(&channel), text],
        );
    }
}

#[cfg(feature = "net_bits")]
pub(crate) fn light(game: &mut Obj, session: i64, id: GString, alive: bool) {
    if session == 0 || !alive {
        return;
    }
    let key = StringName::from(format!("u{session}").as_str());
    let Some(mut player) = game
        .get("players")
        .to::<godot::builtin::AnyDictionary>()
        .get(&key)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    if let Some(mut host) = obj(game, "spectate") {
        static HOST: Stock = Stock::new("gs_spectator_host.gd", &["is_spectating"]);
        let watching = if HOST.extends(&host) && HOST.own(&host) == 0 {
            crate::spectate_camera::host::watching(&host, &GString::from(&key)).0 != 0
        } else {
            host.call("is_spectating", vslice![key]).booleanize()
        };
        if watching {
            return;
        }
    }
    // `flashlight_conf` makes the config on first use, as the original toggle did.
    let Some(config) = obj(game, "flashlight_config")
        .or_else(|| game.call("flashlight_conf", &[]).try_to::<Obj>().ok())
    else {
        return;
    };
    let allowed = config.get("allowed_maps").to::<PackedStringArray>();
    if flag(&config, "enabled") && (allowed.is_empty() || allowed.as_slice().contains(&id)) {
        let flashlight = (!flag(&player, "flashlight")).to_variant();
        player.set("flashlight", &flashlight);
    }
}

#[cfg(feature = "net_bits")]
pub(crate) fn id(key: &GString) -> i64 {
    let text = key.to_string();
    GString::from(text.strip_prefix('u').unwrap_or(&text)).to_int()
}

#[cfg(feature = "net_bits")]
pub(crate) fn death(bridge: &Obj, id: &StringName) -> Option<Obj> {
    let game = obj(bridge, "game")?;
    let player = game
        .get("players")
        .to::<godot::builtin::AnyDictionary>()
        .get(id)?
        .try_to::<Obj>()
        .ok()?;
    obj(&player, "death")
}

#[cfg(feature = "net_bits")]
pub(crate) fn fall(bridge: &Obj, game: &Obj, session: i64, r: &mut gs_sim_snapshot::Reader) {
    if r.end - r.bit_pos < 8 {
        return;
    }
    let death = super::death::read_death(bridge, r);
    let key = StringName::from(format!("u{session}").as_str());
    if !r.exhausted
        && let Some(mut player) = game
            .get("players")
            .to::<godot::builtin::AnyDictionary>()
            .get(&key)
            .and_then(|v| v.try_to::<Obj>().ok())
    {
        player.set("death", &death);
    }
}

#[cfg(feature = "net_bits")]
pub(crate) fn seat(
    bridge: &Obj,
    vehicle: &Obj,
    rider: &StringName,
    seated: bool,
) -> Option<gs_sim_snapshot::Writer> {
    if !obj(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return None;
    }
    let node = vehicle.get("node");
    let bodies = bridge.get("_bodies").to::<godot::builtin::AnyDictionary>();
    let id = bodies
        .iter_shared()
        .find_map(|(key, v)| {
            let behaviour = v.try_to::<Obj>().ok()?;
            (behaviour.get("prop") == node).then(|| key.to::<i64>())
        })
        .unwrap_or_default();
    let mut w = gs_sim_snapshot::Writer::new();
    w.write_varint(self::id(&GString::from(rider)));
    w.write_varint(id);
    w.write_bits(i64::from(seated), 1);
    Some(w)
}

#[cfg(feature = "net_bits")]
pub(crate) fn apply_seat(bridge: &mut Obj, r: &mut gs_sim_snapshot::Reader, buses: bool) {
    let session = r.read_varint();
    let body = r.read_varint();
    let seated = r.read_bits(1) != 0;
    if r.exhausted {
        return;
    }
    let Some(mut player) = bridge
        .get("_behaviours")
        .to::<godot::builtin::AnyDictionary>()
        .get(session)
        .and_then(|v| v.try_to::<Obj>().ok())
        .and_then(|behaviour| obj(&behaviour, "player"))
    else {
        return;
    };
    static BFH: Stock = Stock::new("bfh_player.gd", &["set_riding", "_on_riding_changed"]);
    static SC: Stock = Stock::new("sc_player.gd", &["set_riding"]);
    let stock = if buses { &BFH } else { &SC };
    if stock.own(&player) != 0 {
        player.call("set_riding", vslice![seated]);
    } else if flag(&player, "riding") != seated {
        player.set("riding", &seated.to_variant());
        if let Some(mut state) = obj(&player, "controller").and_then(|c| obj(&c, "state")) {
            state.set("velocity", &Vector3::ZERO.to_variant());
            if !seated {
                state.set("mode", &1i64.to_variant());
            }
        }
        if buses && !seated {
            player.set("ridden", &Variant::nil());
        }
    }
    if buses && seated {
        let ridden = bridge
            .get("_bodies")
            .to::<godot::builtin::AnyDictionary>()
            .get(body)
            .and_then(|v| v.try_to::<Obj>().ok())
            .and_then(|b| obj(&b, "prop"));
        player.set("ridden", &ridden.to_variant());
    }
    bridge.emit_signal("seat_changed", vslice![session, seated]);
}

pub(crate) fn send_chat(bridge: &mut Obj, peer: i64, wire: &VarDictionary) -> bool {
    #[cfg(all(feature = "playlot", feature = "net_bits"))]
    if super::playlot::BRIDGE.extends(bridge) {
        static PLAYLOT: Stock = Stock::new("playlot_net_bridge.gd", &["send_chat"]);
        if PLAYLOT.own(bridge) == 0 {
            super::playlot::tell(bridge, peer, 12, &super::chat::write(bridge, wire));
            return true;
        }
    }
    #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
    if super::hungry::BRIDGE.extends(bridge) {
        static HUNGRY: Stock = Stock::new("hungry_net_bridge.gd", &["send_chat"]);
        if HUNGRY.own(bridge) == 0 {
            super::hungry::events::send_chat(bridge, peer, wire);
            return true;
        }
    }
    #[cfg(feature = "net_bits")]
    super::chat::send(bridge, peer, wire)
}
