//! What every match bridge does with gs-net round its tick, shared by the per-game `GSSim*Net` classes: the input batch
//! out, the input batch in, and the small reads and calls onto the bridge.

use godot::prelude::*;

use super::input_path::{self, Kinds};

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
    let Some(clock) = held(net, "clock") else {
        return 0.0;
    };
    crate::net_clock_frame::tick_duration(&clock)
}

/// `net.local_inputs()`, the history a replay reads.
pub(crate) fn local_inputs(net: &Gd<Object>) -> Option<Gd<Object>> {
    held(net, "_local_inputs")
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

/// The script's side of a match's input packets: what Rust cannot name. Of `kit`,
/// `[make_command, GSNetInput, GSNetWriter, GSNetReader, GSResult]`, the first and the last are used.
pub(crate) struct MatchLink {
    make: Callable,
    kinds: Kinds,
    result: Gd<Object>,
}

impl MatchLink {
    pub(crate) fn new(kit: &VarArray) -> Option<Self> {
        Some(Self {
            make: kit.get(0)?.try_to().ok()?,
            kinds: Kinds::default(),
            result: object(&kit.get(4)?)?,
        })
    }

    /// A fresh command of the game's own class.
    pub(crate) fn command(&self) -> Option<Gd<Object>> {
        object(&self.make.call(&[]))
    }

    /// `packet` and the commands before it, `copies` in all, behind the ack, out through `link`.
    pub(crate) fn send(
        &self,
        net: &Gd<Object>,
        link: &mut Gd<Object>,
        packet: &Gd<Object>,
        copies: i64,
    ) {
        let payload = self.kinds.packet(net, packet, copies);
        super::game_link::send(link, super::game_link::Route::Input, 1, payload);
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
        input_path::take_ack(&mut net, peer_id, payload, ack);
        let batch = self.kinds.read(&payload.subarray(ack..), &self.make);
        if batch.is_empty() {
            return self.fail("parse", "Input packet carries no command.");
        }
        let Some(buffer) = input_path::buffer_of(&mut net, &peer_id.to_variant()) else {
            return self.fail("parse", "No input buffer for that peer.");
        };
        input_path::queue(&buffer, &batch, &self.result)
    }
}
