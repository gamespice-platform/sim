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

fn outgoing(bridge: &Obj, peer: i64, payload: PackedByteArray, delivery: i64) {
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

pub(crate) fn deliver(callback: &Variant, peer: i64, payload: PackedByteArray, delivery: i64) {
    let Ok(callable) = callback.try_to::<Callable>() else {
        return;
    };
    if callable
        .method_name()
        .is_some_and(|method| method == "_send")
        && let Some(bridge) = callable.object()
        && IO.extends(&bridge)
        && IO.own(&bridge) & 1 == 0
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

fn message(bridge: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    let Some(net) = obj(bridge, "net") else {
        return fail(&mut result, &"state".to_variant(), "No manager.");
    };
    crate::net_packets::packet(net, payload, peer, result)
}

fn snapshot(bridge: &Obj, payload: PackedByteArray) -> Variant {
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
    if !IO.extends(bridge) {
        return false;
    }
    let hooks = IO.own(bridge);
    match route {
        Route::Snapshot if hooks & 8 == 0 => snapshot(bridge, payload),
        Route::Event if hooks & 2 == 0 => message(bridge, 1, payload),
        Route::Request if hooks & 4 == 0 => message(bridge, peer, payload),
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
