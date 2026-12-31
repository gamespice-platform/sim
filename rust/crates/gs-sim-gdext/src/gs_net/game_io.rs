//! Game bridges share a packet entry point. A game's own receive or send hook
//! still takes precedence when a bridge specialises the transport.
use super::game_link::{Route, send};
use crate::game_frame::obj;
use crate::net_glue::{fail, flag};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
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
    send(&mut link, route, peer, payload);
}

fn hooks(bridge: &Obj) -> Option<u32> {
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
                .unwrap_or_else(|_| sample.try_to::<i64>().unwrap_or_default() as f64),
        );
    }
    crate::net_packets::snapshot(net, payload, result)
}

pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    let Some(hooks) = hooks(bridge) else {
        return false;
    };
    match route {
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
