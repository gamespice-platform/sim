//! `GSSimFcReceive`: one input packet of one player into Fatal Contact's server, once a tick for each of them
//! (`FcNetBridge.receive_input`), and what waited to hear from that peer.

use super::late_fires::GSSimFcLateFires;
use crate::any_dict::no_array;
use crate::gs_net::input_path::{self, Kinds};
use crate::gs_net::server_roster::{inputs_of, int, lower_bound};
use crate::names::{alive, held, names, read, read_dict};
use godot::builtin::AnyArray;
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;

pub(crate) fn incoming(
    bridge: &Obj,
    route: crate::gs_net::game_link::Route,
    peer: i64,
    payload: PackedByteArray,
) -> bool {
    use crate::gs_net::game_link::Route;
    static BRIDGE: crate::stock::Stock = crate::stock::Stock::new(
        "fc_net_bridge.gd",
        &[
            "receive_input",
            "receive_request",
            "_heard",
            "receive_voice",
            "receive_voice_frame",
            "receive_props",
        ],
    );
    let hooks = BRIDGE.own(bridge);
    if !BRIDGE.extends(bridge) {
        return false;
    }
    if matches!(route, Route::Voice | Route::VoiceFrame) {
        let is_voice = matches!(route, Route::Voice);
        if hooks & (if is_voice { 8 } else { 16 }) != 0 {
            return false;
        }
        let name = if is_voice {
            "voice_in_fn"
        } else {
            "voice_relay_fn"
        };
        let Ok(voice) = bridge.get(name).try_to::<Callable>() else {
            return true;
        };
        if voice.is_valid() {
            if is_voice {
                crate::voice_port::route::listen(&voice, payload.clone());
            } else {
                crate::voice_port::route::incoming(&voice, peer, payload.clone());
            }
        }
        return true;
    }
    if matches!(route, Route::Props) && hooks & 32 == 0 {
        let Some(net) = crate::game_frame::obj(bridge, "net") else {
            return true;
        };
        if net.get("is_server").booleanize() || crate::game_frame::obj(bridge, "game").is_none() {
            return true;
        }
        if let Some(side) = crate::game_frame::obj(bridge, "_props_net") {
            props_moved(&side, payload);
        }
        return true;
    }
    let Ok(receiver) = bridge.get("_receive_native").try_to::<Gd<GSSimFcReceive>>() else {
        return false;
    };
    match route {
        Route::Input if hooks & 1 == 0 => {
            receiver.bind().take(bridge.clone(), peer, payload, 4);
        }
        Route::Request if hooks & 2 == 0 => {
            let Some(net) = crate::game_frame::obj(bridge, "net") else {
                return true;
            };
            if hooks & 4 != 0 {
                bridge.clone().call("_heard", &[peer.to_variant()]);
            } else {
                receiver.bind().heard(bridge.clone(), peer);
            }
            if let Some(result) = crate::game_frame::obj(&net, "_packet_result") {
                crate::net_packets::packet(net, payload, peer, result);
            }
        }
        _ => return false,
    }
    true
}

fn props_moved(side: &Obj, bytes: PackedByteArray) {
    static PROPS: crate::stock::Stock = crate::stock::Stock::new("fc_net_props.gd", &["moved"]);
    if !PROPS.extends(side) || PROPS.own(side) != 0 {
        side.clone().call("moved", &[bytes.to_variant()]);
        return;
    }
    moved_stock(side, bytes);
}

pub(crate) fn moved_stock(side: &Obj, bytes: PackedByteArray) {
    let Some(mut field) = crate::game_frame::obj(side, "_field") else {
        return;
    };
    if bytes.len() < 2 || i64::from(bytes[bytes.len() - 1]) != int(side, "_told_epoch") {
        return;
    }
    let map = crate::game_frame::obj(side, "bridge")
        .and_then(|bridge| crate::game_frame::obj(&bridge, "game"))
        .and_then(|game| crate::game_frame::obj(&game, "map"));
    if !map.is_some_and(|map| map.get("id").stringify() == side.get("_told_map").stringify()) {
        return;
    }
    let data = bytes.subarray(..bytes.len() - 1);
    #[cfg(feature = "prop_field")]
    crate::prop_field::transport::receive(&mut field, data);
    #[cfg(not(feature = "prop_field"))]
    field.call("receive", &[data.to_variant()]);
}

names!(Names {
    net,
    is_server,
    inputs_from,
    _ready_peers,
    quiet_peers,
    link,
    late_shots,
    capacity,
    overflow_count,
    overflowed,
    fail,
});

/// The scripts Rust cannot name.
struct Kit {
    make: Callable,
    kinds: Kinds,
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
    /// Once: what makes the game's own command, and `GSResult`. `GSNetInput` and `GSNetReader` are read and written here.
    #[func]
    fn setup(&mut self, make: Callable, _input: Obj, _reader: Obj, result: Obj) {
        self.kit = Some(Kit {
            make,
            kinds: Kinds::default(),
            result,
        });
    }

    /// One packet: the ack in its first `ack_bytes`, then this tick's command behind the ones before it. The ack counts even
    /// when the command is refused: a duplicate or late input says nothing about which snapshots arrived. A `GSResult`.
    #[func]
    pub(crate) fn take(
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
        input_path::take_ack(&mut net, peer_id, &payload, ack);
        count(&bridge, &k.inputs_from, &peer);
        self.heard(bridge.clone(), peer_id);
        let Some(batch) = self.commands(&payload.subarray(ack..)) else {
            return self.fail("parse", "Input packet carries no command.");
        };
        let Some(buffer) = input_path::buffer_of(&mut net, &peer) else {
            return self.fail("parse", "No input buffer for that peer.");
        };
        self.push(&mut bridge, peer_id, buffer, batch)
    }

    /// Something came from `peer_id`: the events that waited for it go out.
    #[func]
    pub(crate) fn heard(&self, bridge: Obj, peer_id: i64) {
        let k = &self.k;
        let peer = peer_id.to_variant();
        if !read_dict(&bridge, &k._ready_peers).contains_key(&peer) {
            return;
        }
        let Some(mut quiet) =
            alive::<crate::fc_server::quiet_peers::GSSimFcQuietPeers>(&bridge, &k.quiet_peers)
        else {
            return;
        };
        let now = Time::singleton().get_ticks_usec() as i64;
        let waited = quiet.bind_mut().heard(peer_id, now);
        if waited.is_empty() {
            return;
        }
        let Some(mut link) = alive::<Object>(&bridge, &k.link) else {
            return;
        };
        for event in waited.iter_shared() {
            crate::gs_net::game_link::send(
                &mut link,
                crate::gs_net::game_link::Route::Event,
                peer_id,
                event,
            );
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
    fn commands(&self, bytes: &PackedByteArray) -> Option<Vec<Obj>> {
        let kit = self.kit.as_ref()?;
        Some(kit.kinds.read(bytes, &kit.make)).filter(|batch| !batch.is_empty())
    }

    /// The commands into the peer's buffer in one call: copies of ticks already simulated are skipped there rather than
    /// counted late, and the arrival lead is measured on the packet's own command only.
    fn push(&self, bridge: &mut Obj, peer: i64, buffer: Obj, inputs: Vec<Obj>) -> Variant {
        let k = &self.k;
        let Some(kit) = &self.kit else {
            return Variant::nil();
        };
        let batch: VarArray = inputs.iter().map(ToGodot::to_variant).collect();
        let batch = batch.upcast_any_array();
        let late = alive::<GSSimFcLateFires>(bridge, &k.late_shots);
        if let Some(mut late) = late.clone() {
            late.bind_mut()
                .note(bridge.clone(), peer, buffer.clone(), batch.clone());
        }
        let was: i64 = read(&buffer, &k.overflow_count);
        // Only a push that can overflow keeps the commands it may drop.
        let queued = inputs_of(&buffer).filter(|queued| {
            (queued.len() + inputs.len()) as i64 > read::<i64>(&buffer, &k.capacity)
        });
        let before = queued.map(|queued| {
            let from = lower_bound(&queued, int(&buffer, "_last_consumed_tick") + 1);
            let kept: VarArray = (from..queued.len()).map(|i| queued.at(i)).collect();
            kept.upcast_any_array()
        });
        let pushed = input_path::queue(&buffer, &inputs, &kit.result);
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
