//! What every match bridge does with gs-net round its tick, shared by the per-game `GSSim*Net` classes: the input batch
//! out, the input batch in, and the small reads and calls onto the bridge.

use godot::prelude::*;

/// A live object, or `None` for null, freed or anything else.
pub(crate) fn object(value: &Variant) -> Option<Gd<Object>> {
    value
        .try_to::<Gd<Object>>()
        .ok()
        .filter(Gd::is_instance_valid)
}

/// The object held by property `name` of `owner`.
pub(crate) fn held(owner: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    object(&owner.get(name))
}

pub(crate) fn int(owner: &Gd<Object>, name: &str) -> i64 {
    owner.get(name).try_to().unwrap_or(0)
}

pub(crate) fn float(owner: &Gd<Object>, name: &str) -> f64 {
    owner.get(name).try_to().unwrap_or(0.0)
}

/// `owner.name += by`.
pub(crate) fn add(owner: &mut Gd<Object>, name: &str, by: f64) {
    let now = float(owner, name);
    owner.set(name, &(now + by).to_variant());
}

/// The length of a tick of `net`'s clock.
pub(crate) fn tick_duration(net: &Gd<Object>) -> f64 {
    held(net, "clock")
        .and_then(|mut clock| clock.call("tick_duration", &[]).try_to().ok())
        .unwrap_or(0.0)
}

/// `net.local_inputs()`, the history a replay reads.
pub(crate) fn local_inputs(net: &mut Gd<Object>) -> Option<Gd<Object>> {
    object(&net.call("local_inputs", &[]))
}

/// The bridge's behaviour of the player `key` names (`local_player_id` or `local_key`).
pub(crate) fn mine(bridge: &Gd<Object>, key: &str) -> Option<Gd<Object>> {
    let behaviours = bridge.get("_behaviours").try_to::<VarDictionary>().ok()?;
    behaviours.get(&bridge.get(key)).and_then(|v| object(&v))
}

/// Histories of what was unregistered during the tick and stayed so, forgotten.
pub(crate) fn forget_unregistered(bridge: &Gd<Object>, net: &Gd<Object>) {
    let waiting = bridge.get("_unregistered_in_tick");
    let Ok(ids) = waiting.try_to::<AnyArray>() else {
        return;
    };
    if ids.is_empty() {
        return;
    }
    if let (Some(mut registry), Some(mut history)) = (held(net, "registry"), held(net, "history")) {
        for id in ids.iter_shared() {
            if !registry.call("has", std::slice::from_ref(&id)).booleanize() {
                history.call("forget", &[id]);
            }
        }
    }
    waiting.clone().call("clear", &[]);
}

/// The script's side of a match's input packets: what Rust cannot name. `kit` is
/// `[make_command, GSNetInput, GSNetWriter, GSNetReader, GSResult]`.
pub(crate) struct MatchLink {
    make: Callable,
    input: Gd<Object>,
    writer: Gd<Object>,
    reader: Gd<Object>,
    result: Gd<Object>,
}

impl MatchLink {
    pub(crate) fn new(kit: &VarArray) -> Option<Self> {
        let script = |i: usize| kit.get(i).and_then(|v| object(&v));
        Some(Self {
            make: kit.get(0)?.try_to().ok()?,
            input: script(1)?,
            writer: script(2)?,
            reader: script(3)?,
            result: script(4)?,
        })
    }

    /// A fresh command of the game's own class.
    pub(crate) fn command(&self) -> Option<Gd<Object>> {
        object(&self.make.call(&[]))
    }

    /// `packet` and the commands before it, `copies` in all, behind the ack, out through `link`.
    pub(crate) fn send(
        &self,
        net: &mut Gd<Object>,
        link: &mut Gd<Object>,
        packet: &Gd<Object>,
        copies: i64,
    ) {
        let Some(mut inputs) = local_inputs(net) else {
            return;
        };
        let tick = int(packet, "tick");
        let recent = inputs.call("recent", &[copies.to_variant(), (tick - 1).to_variant()]);
        let Ok(recent) = recent.try_to::<AnyArray>() else {
            return;
        };
        let keep = (copies - 1).max(0) as usize;
        let mut batch = VarArray::new();
        for input in recent.iter_shared().skip(recent.len().saturating_sub(keep)) {
            batch.push(&input);
        }
        batch.push(&packet.to_variant());
        let Ok(mut payload) = net.call("encode_ack", &[]).try_to::<PackedByteArray>() else {
            return;
        };
        let Some(mut writer) = object(&self.writer.clone().call("new", &[])) else {
            return;
        };
        self.input
            .clone()
            .call("write_batch", &[writer.to_variant(), batch.to_variant()]);
        if let Ok(bytes) = writer.call("to_bytes", &[]).try_to::<PackedByteArray>() {
            payload.extend_array(&bytes);
        }
        link.call("send_input", &[payload.to_variant()]);
    }

    fn fail(&self, code: &str, message: &str) -> Variant {
        self.result
            .clone()
            .call("fail", &[code.to_variant(), message.to_variant()])
    }

    /// One input packet of `peer_id` into its buffer; the answer is a `GSResult`. `peers` maps the peers that have a
    /// player.
    pub(crate) fn receive(
        &self,
        net: Option<Gd<Object>>,
        peers: &VarDictionary,
        peer_id: i64,
        payload: &PackedByteArray,
        ack_bytes: i64,
    ) -> Variant {
        let Some(mut net) = net.filter(|n| n.get("is_server").booleanize()) else {
            return self.fail("forbidden", "Only the server takes input.");
        };
        if !peers.contains_key(peer_id) {
            return self.fail("forbidden", "That peer has no player.");
        }
        let ack = ack_bytes.max(0) as usize;
        if payload.len() <= ack {
            return self.fail("parse", "Input packet is too short.");
        }
        net.call(
            "receive_ack_payload",
            &[peer_id.to_variant(), payload.subarray(..ack).to_variant()],
        );
        // A batch: this tick's command and the ones before it. Copies of ticks already simulated are skipped rather than
        // pushed, or each would count as a late input; the packet's own tick is always pushed, so a late one still counts.
        let reader = self
            .reader
            .clone()
            .call("new", &[payload.subarray(ack..).to_variant()]);
        let batch = self
            .input
            .clone()
            .call("read_batch", &[reader, self.make.to_variant()]);
        let Some(batch) = batch.try_to::<AnyArray>().ok().filter(|b| !b.is_empty()) else {
            return self.fail("parse", "Input packet carries no command.");
        };
        let Some(mut buffer) = object(&net.call("input_buffer_for", &[peer_id.to_variant()]))
        else {
            return self.fail("parse", "No input buffer for that peer.");
        };
        let newest = batch.len() - 1;
        let mut pushed = self.result.clone().call("success", &[false.to_variant()]);
        for (at, input) in batch.iter_shared().enumerate() {
            let Some(command) = object(&input) else {
                continue;
            };
            if at != newest
                && int(&command, "tick")
                    <= buffer
                        .call("last_consumed_tick", &[])
                        .try_to::<i64>()
                        .unwrap_or(-1)
            {
                continue;
            }
            pushed = buffer.call("push", &[input]);
        }
        pushed
    }
}
