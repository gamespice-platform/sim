//! `GSSimFcSend`: what Fatal Contact's server sends a client: an event as the bytes gs-net's registry reads, to one ready
//! peer or to all of them, and gs-net's own packets, which wait for a peer that is not ready and for one that is silent.

use godot::classes::Time;
use godot::prelude::*;

use crate::fc_server::quiet_peers::GSSimFcQuietPeers;
use crate::names::{alive, held, names, read, read_dict, write};

type Obj = Gd<Object>;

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

/// `GSNetMessage.Delivery.UNRELIABLE`.
const UNRELIABLE: i64 = 1;
/// `FcEvent.NAME`, `KIND_BITS`, and the largest body a client reads.
const EVENT: &str = "arena.event";
const KIND_BITS: u32 = 5;
const MAX_BODY: usize = 1 << 20;

names!(Names {
    net,
    is_server,
    messages,
    id_of,
    clock,
    tick,
    link,
    loopback,
    _ready_peers,
    unready_held,
    quiet_peers,
    send_event,
    send_snapshot,
    send_request,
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
    fn event(this: Gd<Self>, bridge: Obj, peer_id: i64, kind: i64, body: PackedByteArray) {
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
        let payload = me.bytes(&net, kind, &body);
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
                link.call(&k.send_event, &[peer.to_variant(), payload.to_variant()]);
            }
        }
    }

    /// An event as the bytes a client's `receive_event` reads; empty, and a warning, when it cannot be written.
    #[func]
    fn encode(&self, bridge: Obj, kind: i64, body: PackedByteArray) -> PackedByteArray {
        crate::calls::hit("GSSimFcSend.encode");
        held::<Object>(&bridge, &self.k.net)
            .map(|net| self.bytes(&net, kind, &body))
            .unwrap_or_default()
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
            (true, _) => &k.send_snapshot,
            (false, true) => &k.send_event,
            (false, false) => {
                link.call(&k.send_request, &[payload.to_variant()]);
                return;
            }
        };
        for peer in peers {
            if socket && unreliable && !me.goes(&bridge, &net, &mut link, peer, payload.len()) {
                continue;
            }
            link.call(how, &[peer.to_variant(), payload.to_variant()]);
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
            link.call(&k.send_event, &[peer.to_variant(), waited.to_variant()]);
        }
        true
    }

    /// `FcEvent` framed as `GSNetMessageRegistry.encode` does: the id (32 bits), the message's length in bits (varint),
    /// aligned, then the kind, the body's length (varint), aligned, and the body.
    fn bytes(&self, net: &Obj, kind: i64, body: &PackedByteArray) -> PackedByteArray {
        let k = &self.k;
        let id = held::<Object>(net, &k.messages).map_or(-1, |mut messages| {
            let name = StringName::from(EVENT).to_variant();
            let id = messages.call(&k.id_of, &[name]);
            id.try_to::<i64>().unwrap_or(-1)
        });
        if id < 0 || body.len() > MAX_BODY {
            godot_warn!(
                "[fc.net] could not encode an event: kind {kind}, {} bytes",
                body.len()
            );
            return PackedByteArray::new();
        }
        let kind = kind as u64 & ((1 << KIND_BITS) - 1);
        let mut head = Vec::with_capacity(8);
        varint(&mut head, kind, KIND_BITS, body.len() as u64);
        let mut out = Vec::with_capacity(body.len() + 16);
        out.extend_from_slice(&(id as u32).to_le_bytes());
        varint(&mut out, 0, 0, ((head.len() + body.len()) * 8) as u64);
        out.extend_from_slice(&head);
        out.extend_from_slice(body.as_slice());
        PackedByteArray::from(out)
    }
}

/// `value` in groups of 7 bits, low first, behind `bits` bits of `before`; padded to a whole byte.
fn varint(out: &mut Vec<u8>, before: u64, mut bits: u32, mut value: u64) {
    let mut packed = before;
    loop {
        let more = value > 0x7F;
        packed |= ((value & 0x7F) | (u64::from(more) << 7)) << bits;
        bits += 8;
        value >>= 7;
        if !more {
            break;
        }
    }
    let count = bits.div_ceil(8) as usize;
    out.extend_from_slice(&packed.to_le_bytes()[..count]);
}

fn read_callable(of: &Obj, name: &StringName) -> Callable {
    of.get(name)
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}
