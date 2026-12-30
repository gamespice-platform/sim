//! `GSSimFcReceive`: one input packet of one player into Fatal Contact's server, once a tick for each of them
//! (`FcNetBridge.receive_input`), and what waited to hear from that peer.

use super::late_fires::GSSimFcLateFires;
use crate::any_dict::no_array;
use crate::names::{alive, held, names, read, read_dict};
use godot::builtin::AnyArray;
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;

names!(Names {
    net,
    is_server,
    inputs_from,
    _ready_peers,
    quiet_peers,
    heard,
    link,
    send_event,
    late_shots,
    receive_ack_payload,
    input_buffer_for,
    last_consumed_tick,
    since,
    size,
    capacity,
    push_batch,
    overflow_count,
    overflowed,
    read_batch,
    fail,
    new,
});

/// The scripts Rust cannot name.
struct Kit {
    make: Callable,
    input: Obj,
    reader: Obj,
    result: Obj,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcReceive {
    k: Names,
    kit: Option<Kit>,
}

#[godot_api]
impl GSSimFcReceive {
    /// Once: what makes the game's own command, then `GSNetInput`, `GSNetReader` and `GSResult`.
    #[func]
    fn setup(&mut self, make: Callable, input: Obj, reader: Obj, result: Obj) {
        self.kit = Some(Kit {
            make,
            input,
            reader,
            result,
        });
    }

    /// One packet: the ack in its first `ack_bytes`, then this tick's command behind the ones before it. The ack counts even
    /// when the command is refused: a duplicate or late input says nothing about which snapshots arrived. A `GSResult`.
    #[func]
    fn take(
        &self,
        mut bridge: Obj,
        peer_id: i64,
        payload: PackedByteArray,
        ack_bytes: i64,
    ) -> Variant {
        crate::calls::hit("GSSimFcReceive.take");
        let k = &self.k;
        let net = held::<Object>(&bridge, &k.net).filter(|net| read(net, &k.is_server));
        let Some(mut net) = net else {
            return self.fail("forbidden", "Only the server takes input.");
        };
        let ack = ack_bytes.max(0) as usize;
        if payload.len() <= ack {
            return self.fail("parse", "Input packet is too short.");
        }
        let peer = peer_id.to_variant();
        let acked = payload.subarray(..ack).to_variant();
        net.call(&k.receive_ack_payload, &[peer.clone(), acked]);
        count(&bridge, &k.inputs_from, &peer);
        self.heard(bridge.clone(), peer_id);
        let Some(batch) = self.commands(&payload.subarray(ack..)) else {
            return self.fail("parse", "Input packet carries no command.");
        };
        let buffer = net.call(&k.input_buffer_for, &[peer]);
        let Ok(buffer) = buffer.try_to::<Obj>() else {
            return self.fail("parse", "No input buffer for that peer.");
        };
        self.push(&mut bridge, peer_id, buffer, batch)
    }

    /// Something came from `peer_id`: the events that waited for it go out.
    #[func]
    fn heard(&self, bridge: Obj, peer_id: i64) {
        let k = &self.k;
        let peer = peer_id.to_variant();
        if !read_dict(&bridge, &k._ready_peers).contains_key(&peer) {
            return;
        }
        let Some(mut quiet) = alive::<Object>(&bridge, &k.quiet_peers) else {
            return;
        };
        let now = Time::singleton().get_ticks_usec() as i64;
        let waited = quiet.call(&k.heard, &[peer.clone(), now.to_variant()]);
        let waited = waited.try_to::<AnyArray>().unwrap_or_else(|_| no_array());
        if waited.is_empty() {
            return;
        }
        let Some(mut link) = alive::<Object>(&bridge, &k.link) else {
            return;
        };
        for event in waited.iter_shared() {
            link.call(&k.send_event, &[peer.clone(), event]);
        }
    }
}

impl GSSimFcReceive {
    fn fail(&self, code: &str, message: &str) -> Variant {
        let Some(kit) = &self.kit else {
            return Variant::nil();
        };
        let said = [code.to_variant(), message.to_variant()];
        kit.result.clone().call(&self.k.fail, &said)
    }

    /// The commands of one packet, oldest first; `None` where it carries none.
    fn commands(&self, bytes: &PackedByteArray) -> Option<AnyArray> {
        let kit = self.kit.as_ref()?;
        let reader = kit.reader.clone().call(&self.k.new, &[bytes.to_variant()]);
        let args = [reader, kit.make.to_variant()];
        let batch = kit.input.clone().call(&self.k.read_batch, &args);
        batch.try_to::<AnyArray>().ok().filter(|b| !b.is_empty())
    }

    /// The commands into the peer's buffer in one call: copies of ticks already simulated are skipped there rather than
    /// counted late, and the arrival lead is measured on the packet's own command only.
    fn push(&self, bridge: &mut Obj, peer: i64, mut buffer: Obj, batch: AnyArray) -> Variant {
        let k = &self.k;
        let late = alive::<GSSimFcLateFires>(bridge, &k.late_shots);
        if let Some(mut late) = late.clone() {
            late.bind_mut()
                .note(bridge.clone(), peer, buffer.clone(), batch.clone());
        }
        let was: i64 = read(&buffer, &k.overflow_count);
        // Only a push that can overflow keeps the commands it may drop.
        let size = buffer.call(&k.size, &[]).try_to::<i64>().unwrap_or(0);
        let before = if size + batch.len() as i64 > read::<i64>(&buffer, &k.capacity) {
            let last = buffer.call(&k.last_consumed_tick, &[]);
            let next = last.try_to::<i64>().unwrap_or(-1) + 1;
            buffer.call(&k.since, &[next.to_variant()]).try_to().ok()
        } else {
            None
        };
        let pushed = buffer.call(&k.push_batch, &[batch.to_variant()]);
        // A command dropped unconsumed past the buffer's capacity is a tick, trigger included, the server never simulated:
        // after a stall of 3 s the client is 132 ticks ahead, and a tap it drew would vanish.
        let dropped = read::<i64>(&buffer, &k.overflow_count) - was;
        if dropped > 0 {
            if let Some(mut late) = late {
                let before = before.unwrap_or_else(no_array);
                late.bind_mut()
                    .overflow(bridge.clone(), peer, buffer.clone(), before, batch);
            }
            let told = [peer.to_variant(), dropped.to_variant(), buffer.to_variant()];
            bridge.call(&k.overflowed, &told);
        }
        pushed
    }
}

/// One more under `key` in the bridge's dictionary `name`.
fn count(bridge: &Obj, name: &StringName, key: &Variant) {
    crate::any_dict::edit(read_dict(bridge, name), |counts| {
        let had = counts.get(key).and_then(|n| n.try_to::<i64>().ok());
        counts.set(key, had.unwrap_or(0) + 1);
    });
}
