//! `GSSimFcSend`: what Fatal Contact's server sends a client: an event as the bytes gs-net's registry reads, to one ready
//! peer or to all of them, and gs-net's own packets, which wait for a peer that is not ready and for one that is silent.

use godot::classes::Time;
use godot::prelude::*;

use crate::fc_server::quiet_peers::GSSimFcQuietPeers;
use crate::gs_net::game_link::{Route, send};
use crate::names::{alive, held, names, read, read_dict, write};

type Obj = Gd<Object>;

pub(crate) fn request(bridge: &mut Obj, kind: i64, body: PackedByteArray) {
    static REQUEST: crate::stock::Stock =
        crate::stock::Stock::new("fc_net_bridge.gd", &["send_request"]);
    if REQUEST.own(bridge) != 0 || !REQUEST.extends(bridge) {
        bridge.call("send_request", &[kind.to_variant(), body.to_variant()]);
    } else if let Ok(sender) = bridge.get("_send_native").try_to::<Gd<GSSimFcSend>>() {
        sender.bind().request(bridge.clone(), kind, body);
    }
}

static BRIDGE: crate::stock::Stock = crate::stock::Stock::new("fc_net_bridge.gd", &["send_event"]);

pub(crate) fn event(bridge: &mut Obj, peer: i64, kind: i64, body: PackedByteArray) {
    if BRIDGE.own(bridge) != 0 || !BRIDGE.extends(bridge) {
        bridge.call(
            "send_event",
            &[peer.to_variant(), kind.to_variant(), body.to_variant()],
        );
    } else if let Ok(sender) = bridge.get("_send_native").try_to::<Gd<GSSimFcSend>>() {
        GSSimFcSend::event(sender, bridge.clone(), peer, kind, body);
    }
}

#[cfg(all(feature = "motor", feature = "net_core"))]
pub(crate) fn props(transport: &Callable, bytes: &PackedByteArray, reliable: bool) -> bool {
    static SIDE: crate::stock::Stock =
        crate::stock::Stock::new("fc_net_props.gd", &["_send", "_tell"]);
    let Some(side) = transport.object() else {
        return false;
    };
    if transport.method_name().is_none_or(|name| name != "_send")
        || !SIDE.extends(&side)
        || SIDE.own(&side) & 1 != 0
    {
        return false;
    }
    send_props(side, bytes, reliable);
    true
}

#[cfg(feature = "net_core")]
pub(crate) fn send_props(mut side: Obj, bytes: &PackedByteArray, reliable: bool) {
    static SIDE: crate::stock::Stock = crate::stock::Stock::new("fc_net_props.gd", &["_tell"]);
    if !reliable {
        let Some(bridge) = crate::game_frame::obj(&side, "bridge") else {
            return;
        };
        let mut packet = bytes.clone();
        packet.push(crate::net_glue::whole(&side, "_epoch") as u8);
        crate::fc_tick::bridge::GSSimFcBridge::send_props(bridge, packet);
        return;
    }
    crate::net_glue::add(&mut side, "_news", 1);
    if SIDE.own(&side) != 0 {
        side.call(
            "_tell",
            &[0.to_variant(), 0.to_variant(), bytes.to_variant()],
        );
    } else {
        tell_props(&side, 0, 0, bytes);
    }
    if crate::net_glue::whole(&side, "_news") == 64 {
        side.call_deferred("_refresh", &[]);
    }
}

#[cfg(feature = "net_core")]
pub(crate) fn tell_props(side: &Obj, peer: i64, op: i64, bytes: &PackedByteArray) {
    let Some(mut bridge) = crate::game_frame::obj(side, "bridge") else {
        return;
    };
    let Some(map) = crate::game_frame::obj(&bridge, "game")
        .and_then(|game| crate::game_frame::obj(&game, "map"))
    else {
        return;
    };
    let mut writer = gs_sim_snapshot::Writer::new();
    writer.write_varint(10);
    writer.write_varint(op);
    writer.write_varint(crate::net_glue::whole(side, "_epoch"));
    crate::net_bits::stream::write_text(&mut writer, &map.get("id").stringify().to_string(), 1024);
    writer.write_varint(bytes.len() as i64);
    writer.write_bytes(bytes.as_slice());
    if writer.bytes.len() <= MAX_BODY {
        event(&mut bridge, peer, 31, PackedByteArray::from(writer.bytes));
    } else {
        godot_error!("[arena.map_props] physics props too large for one event, dropped");
    }
}

/// `GSNetMessage.Delivery.UNRELIABLE`.
const UNRELIABLE: i64 = 1;
/// `FcEvent.NAME`, `KIND_BITS`, and the largest body a client reads.
const EVENT: &str = "arena.event";
const REQUEST: &str = "arena.request";
const KIND_BITS: i64 = 5;
const MAX_BODY: usize = 1 << 20;

names!(Names {
    net,
    is_server,
    messages,
    clock,
    tick,
    link,
    loopback,
    _ready_peers,
    unready_held,
    quiet_peers,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcSend {
    k: Names,
}

#[godot_api]
impl GSSimFcSend {
    /// An event to `peer_id` once it is ready, or to every ready peer for 0.
    #[func(gd_self)]
    pub(crate) fn event(
        this: Gd<Self>,
        bridge: Obj,
        peer_id: i64,
        kind: i64,
        body: PackedByteArray,
    ) {
        crate::calls::hit("GSSimFcSend.event");
        let me = this.bind();
        let k = &me.k;
        let Some(net) = held::<Object>(&bridge, &k.net) else {
            return;
        };
        let server: bool = read(&net, &k.is_server);
        if !server {
            return;
        }
        let Some(mut link) = alive::<Object>(&bridge, &k.link) else {
            return;
        };
        let peers = me.ready(&bridge, peer_id);
        if peers.is_empty() {
            return;
        }
        let payload = me.bytes(&net, kind, &body, EVENT, MAX_BODY);
        if payload.is_empty() {
            return;
        }
        let quiet = held::<GSSimFcQuietPeers>(&bridge, &k.quiet_peers);
        for peer in peers {
            let mut quiet = quiet.clone();
            let kept = quiet
                .as_mut()
                .is_some_and(|quiet| quiet.bind_mut().keeps(peer, payload.clone()));
            if !kept {
                send(&mut link, Route::Event, peer, payload.clone());
            }
        }
    }

    /// An event as the bytes a client's `receive_event` reads; empty, and a warning, when it cannot be written.
    #[func]
    pub(crate) fn encode(&self, bridge: Obj, kind: i64, body: PackedByteArray) -> PackedByteArray {
        crate::calls::hit("GSSimFcSend.encode");
        held::<Object>(&bridge, &self.k.net)
            .map(|net| self.bytes(&net, kind, &body, EVENT, MAX_BODY))
            .unwrap_or_default()
    }

    /// A client's request goes to the authority, with the same simulated delay as its inputs.
    #[func]
    pub(crate) fn request(&self, bridge: Obj, kind: i64, body: PackedByteArray) {
        let Some(net) = held::<Object>(&bridge, &self.k.net) else {
            return;
        };
        if read::<bool>(&net, &self.k.is_server) {
            return;
        }
        let Some(mut link) = alive::<Object>(&bridge, &self.k.link) else {
            return;
        };
        let payload = self.bytes(&net, kind, &body, REQUEST, 2048);
        if payload.is_empty() {
            return;
        }
        if let Some(latency) = crate::game_frame::obj(&net, "latency")
            && crate::game_frame::num(&latency, "_effective") > 0.0
        {
            let sender =
                Callable::from_object_method(&link, "send_request").bind(&[payload.to_variant()]);
            crate::net_latency::hold(&latency, &sender.to_variant());
        } else {
            send(&mut link, Route::Request, 1, payload);
        }
    }

    /// Where gs-net's outgoing bytes go (`GSNetManager.send_fn`). Over a socket only a peer that said READY gets any:
    /// gs-net sends its schema on add_peer and snapshots from the next tick, while the client may still be building the
    /// scene the link sits in, and each call that came in that time was an engine error on its console.
    #[func(gd_self)]
    fn packet(
        this: Gd<Self>,
        peer_id: i64,
        payload: PackedByteArray,
        delivery: i64,
        mut bridge: Obj,
    ) {
        crate::calls::hit("GSSimFcSend.packet");
        let me = this.bind();
        let k = &me.k;
        let Some(net) = held::<Object>(&bridge, &k.net) else {
            return;
        };
        let Some(mut link) = alive::<Object>(&bridge, &k.link) else {
            return;
        };
        let server: bool = read(&net, &k.is_server);
        let unreliable = delivery == UNRELIABLE;
        let socket = server && !read_callable(&link, &k.loopback).is_valid();
        let peers = if socket {
            me.ready(&bridge, peer_id)
        } else {
            vec![peer_id]
        };
        if peers.is_empty() && peer_id != 0 {
            let held_back: i64 = read(&bridge, &k.unready_held);
            write(&mut bridge, &k.unready_held, held_back + 1);
        }
        // A client's reliable send is a request: `send_event` is a call only the server may make.
        let how = match (unreliable, server) {
            (true, _) => Route::Snapshot,
            (false, true) => Route::Event,
            (false, false) => {
                send(&mut link, Route::Request, 1, payload);
                return;
            }
        };
        for peer in peers {
            if socket && unreliable && !me.goes(&bridge, &net, &mut link, peer, payload.len()) {
                continue;
            }
            send(&mut link, how, peer, payload.clone());
        }
    }
}

impl GSSimFcSend {
    /// `peer_id` when it is ready, or every ready peer for 0.
    fn ready(&self, bridge: &Obj, peer_id: i64) -> Vec<i64> {
        let ready = read_dict(bridge, &self.k._ready_peers);
        if peer_id != 0 {
            let known = ready.contains_key(&peer_id.to_variant());
            return known.then_some(peer_id).into_iter().collect();
        }
        ready
            .keys_array()
            .iter_shared()
            .filter_map(|peer| peer.try_to::<i64>().ok())
            .collect()
    }

    /// Whether a snapshot of `bytes` goes to `peer` now; the events that waited long enough go with it.
    fn goes(&self, bridge: &Obj, net: &Obj, link: &mut Obj, peer: i64, bytes: usize) -> bool {
        let k = &self.k;
        let Some(mut quiet) = held::<GSSimFcQuietPeers>(bridge, &k.quiet_peers) else {
            return true;
        };
        let tick = held::<Object>(net, &k.clock).map_or(0, |clock| read(&clock, &k.tick));
        let now = Time::singleton().get_ticks_usec() as i64;
        if !quiet.bind_mut().lets(peer, tick, now, bytes as i64) {
            return false;
        }
        let due = quiet.bind_mut().due(peer, now);
        for waited in due.iter_shared() {
            send(link, Route::Event, peer, waited);
        }
        true
    }

    /// The registry id and bit count precede the aligned message body.
    fn bytes(
        &self,
        net: &Obj,
        kind: i64,
        body: &PackedByteArray,
        message: &str,
        max_body: usize,
    ) -> PackedByteArray {
        let id = held::<Object>(net, &self.k.messages).map_or(-1, |mut messages| {
            crate::net_glue::id_in(&mut messages, &StringName::from(message).to_variant())
        });
        if id < 0 || body.len() > max_body {
            godot_warn!(
                "[fc.net] could not encode {message}: kind {kind}, {} bytes",
                body.len()
            );
            return PackedByteArray::new();
        }
        let mut inner = gs_sim_snapshot::Writer::new();
        inner.write_bits(kind, KIND_BITS);
        inner.write_bytes(body.as_slice());
        let mut out = gs_sim_snapshot::Writer::new();
        out.write_bits(id, crate::net_packets::ID_BITS);
        out.write_varint(inner.bit_pos as i64);
        out.align();
        out.append_aligned(&inner.bytes);
        PackedByteArray::from(out.bytes)
    }
}

fn read_callable(of: &Obj, name: &StringName) -> Callable {
    of.get(name)
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}
