//! GameSpice Core's per-frame code: the network peers and what they stand on.

pub(crate) mod frame_cost;
mod hitch;
pub(crate) mod net_demux;
pub(crate) mod net_dual;
mod net_handshake;
mod net_meter;
mod net_screen;
mod rate_limit;
mod schedule;
pub(crate) mod view_lens;

use godot::classes::MultiplayerPeer;
use godot::classes::multiplayer_peer::TransferMode;
use godot::prelude::*;

/// One packet taken off an inner peer, described before it was taken.
struct Packet {
    data: PackedByteArray,
    peer: i32,
    channel: i32,
    mode: TransferMode,
}

impl Packet {
    /// The next packet of `from`. Asked before it is taken: a peer describes the packet at the front.
    fn take(from: &mut Gd<MultiplayerPeer>) -> Option<Packet> {
        if from.get_available_packet_count() <= 0 {
            return None;
        }
        let (peer, channel) = (from.get_packet_peer(), from.get_packet_channel());
        let mode = from.get_packet_mode();
        Some(Packet {
            data: from.get_packet(),
            peer,
            channel,
            mode,
        })
    }
}

/// The inner peer's `get_peer(id)`, asked by name: ENet's class is absent on the web.
fn link(inner: &mut Gd<MultiplayerPeer>, id: i32) -> Option<Gd<Object>> {
    if !inner.has_method("get_peer") {
        return None;
    }
    inner
        .call("get_peer", &[id.to_variant()])
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
}

/// The largest packet `inner` takes, for the peers that say.
fn max_packet(inner: &Gd<MultiplayerPeer>) -> i32 {
    let mut inner = inner.clone();
    if !inner.has_method("get_max_packet_size") {
        return 1 << 24;
    }
    inner
        .call("get_max_packet_size", &[])
        .try_to()
        .unwrap_or(1 << 24)
}

/// Tells `log` (a script's `GSLog.warn` or `GSLog.debug`) about a rare event.
fn tell(log: &Callable, channel: &str, message: &str, fields: &VarDictionary) {
    if log.is_valid() {
        log.call(&[
            StringName::from(channel).to_variant(),
            GString::from(message).to_variant(),
            fields.to_variant(),
        ]);
    }
}

pub(crate) mod transport;
