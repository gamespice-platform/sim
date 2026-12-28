//! `GSSimMeteredPeer`: GameSpice Core's metered peer, whole: any `MultiplayerPeer` behind a counter of payload bytes and
//! packets each way per channel, with the packets queued at the poll. `GSMeteredPeer` is the script's view of it.
//!
//! The inner peer's signals run script while it polls (a joined player's first sends), so every call into it that can
//! come back holds `base_mut()`, which lets this peer be entered again.

use std::collections::VecDeque;

use godot::classes::multiplayer_peer::{ConnectionStatus, TransferMode};
use godot::classes::{IMultiplayerPeerExtension, MultiplayerPeer, MultiplayerPeerExtension, Time};
use godot::global::Error;
use godot::prelude::*;
use gs_sim_net_history::hold::{Hold, Verdict};
use gs_sim_net_history::stall::Stall;

use super::{Packet, link, max_packet};

/// Where the ENet transport leaves the limits it gave a link (`GSTransport.PEER_TIMEOUT_META`).
const TIMEOUT_META: &str = "gs_peer_timeout";

#[derive(GodotClass)]
#[class(tool, base = MultiplayerPeerExtension, init)]
pub struct GSSimMeteredPeer {
    /// The peer underneath; [method setup] sets it.
    #[var(no_set)]
    inner: Option<Gd<MultiplayerPeer>>,
    #[var]
    bytes_in: i64,
    #[var]
    bytes_out: i64,
    #[var]
    packets_in: i64,
    #[var]
    packets_out: i64,
    #[var]
    #[init(val = PackedInt64Array::from([0; 4]))]
    bytes_in_by_channel: PackedInt64Array,
    #[var]
    #[init(val = PackedInt64Array::from([0; 4]))]
    bytes_out_by_channel: PackedInt64Array,
    #[var]
    largest_in: i64,
    #[var]
    #[init(val = -1.0)]
    rtt_ms: f64,
    #[var]
    rtt_jitter_ms: f64,
    #[var]
    remote: VarDictionary,
    #[var]
    remote_at_ms: i64,
    #[var]
    flush_usec: i64,
    #[var]
    #[init(val = 10_000)]
    stall_recovery_ms: i64,
    /// Hold reliable messages for a peer that was streaming and has gone silent (see [`Hold`]).
    #[var]
    #[init(val = true)]
    hold_silent: bool,
    flush_wanted: bool,
    stall: Stall,
    hold: Hold<Packet>,
    queue: VecDeque<Packet>,
    /// What the last packet handed out was, for a reader that asks after taking it.
    #[init(val = (0, 0, TransferMode::RELIABLE))]
    last: (i32, i32, TransferMode),
    target: i32,
    channel: i32,
    #[init(val = TransferMode::RELIABLE)]
    mode: TransferMode,
    closed: bool,
    _base: Base<MultiplayerPeerExtension>,
}

fn ticks_msec() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}

/// `size` more on `channel`, the list grown to it.
fn count(by_channel: &mut PackedInt64Array, channel: i32, size: i64) {
    let Ok(at) = usize::try_from(channel) else {
        return;
    };
    if at >= by_channel.len() {
        by_channel.resize(at + 1);
    }
    by_channel.as_mut_slice()[at] += size;
}

#[godot_api]
impl GSSimMeteredPeer {
    /// Meters [param inner] from here on. Once per meter.
    #[func]
    fn setup(&mut self, mut inner: Gd<MultiplayerPeer>) {
        crate::calls::hit("GSSimMeteredPeer.setup");
        // A method's Callable holds no reference to this peer, so the two do not keep each other alive.
        let this = self.to_gd();
        for signal in ["peer_connected", "peer_disconnected"] {
            let seen = Callable::from_object_method(&this, &format!("on_inner_{signal}"));
            inner.connect(signal, &seen);
        }
        self.inner = Some(inner);
    }

    #[func]
    fn on_inner_peer_connected(&mut self, id: i64) {
        crate::calls::hit("GSSimMeteredPeer.on_inner_peer_connected");
        self.base_mut()
            .emit_signal("peer_connected", &[id.to_variant()]);
    }

    #[func]
    fn on_inner_peer_disconnected(&mut self, id: i64) {
        crate::calls::hit("GSSimMeteredPeer.on_inner_peer_disconnected");
        self.hold.forget(id as i32);
        self.base_mut()
            .emit_signal("peer_disconnected", &[id.to_variant()]);
    }

    /// The inner peer's `get_peer`, for code that reads ENet's own statistics by duck typing.
    #[func]
    fn get_peer(&self, id: i32) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimMeteredPeer.get_peer");
        link(&mut self.inner.clone()?, id)
    }

    /// Stamps the next transport poll, where queued packets really leave, into `flush_usec`.
    #[func]
    fn request_flush_stamp(&mut self) {
        crate::calls::hit("GSSimMeteredPeer.request_flush_stamp");
        self.flush_usec = 0;
        self.flush_wanted = true;
    }
}

impl GSSimMeteredPeer {
    fn open(&self) -> Option<Gd<MultiplayerPeer>> {
        if self.closed {
            None
        } else {
            self.inner.clone()
        }
    }

    /// Lifts a client's timeouts for the poll after its own stall, and puts them back after the recovery.
    fn forgive_stall(&mut self, inner: &mut Gd<MultiplayerPeer>) {
        let now = ticks_msec();
        let Some(extra) = self.stall.poll(now, self.stall_recovery_ms) else {
            return;
        };
        // The status first: a closed peer has no id to ask for.
        if inner.get_connection_status() != ConnectionStatus::CONNECTED
            || inner.get_unique_id() == 1
            || !inner.has_meta(TIMEOUT_META)
        {
            return;
        }
        let usual: Vector3i = inner.get_meta(TIMEOUT_META).try_to().unwrap_or_default();
        if usual == Vector3i::ZERO {
            return;
        }
        if let Some(mut link) = link(inner, 1)
            && link.has_method("set_timeout")
        {
            let limits = [
                i64::from(usual.x),
                i64::from(usual.y) + extra,
                i64::from(usual.z) + extra,
            ];
            link.call("set_timeout", &limits.map(|v| v.to_variant()));
        }
    }

    /// Puts `packet` on the inner peer and counts it.
    fn send(&mut self, inner: &mut Gd<MultiplayerPeer>, packet: Packet) -> Error {
        inner.set_transfer_channel(packet.channel);
        inner.set_transfer_mode(packet.mode);
        inner.set_target_peer(packet.peer);
        let err = {
            let _reentrant = self.base_mut();
            inner.put_packet(&packet.data)
        };
        if err == Error::OK {
            let size = packet.data.len() as i64;
            self.bytes_out += size;
            self.packets_out += 1;
            count(&mut self.bytes_out_by_channel, packet.channel, size);
        }
        err
    }

    fn arrived(&mut self, packet: Packet) {
        if self.hold_silent {
            self.hold.heard(packet.peer, ticks_msec());
        }
        let size = packet.data.len() as i64;
        self.bytes_in += size;
        self.packets_in += 1;
        self.largest_in = self.largest_in.max(size);
        count(&mut self.bytes_in_by_channel, packet.channel, size);
        self.queue.push_back(packet);
    }

    /// The packet a reader asks about: the front one, or the last one taken.
    fn front(&self) -> (i32, i32, TransferMode) {
        self.queue
            .front()
            .map_or(self.last, |p| (p.peer, p.channel, p.mode))
    }
}

#[godot_api]
impl IMultiplayerPeerExtension for GSSimMeteredPeer {
    fn poll(&mut self) {
        let Some(mut inner) = self.open() else {
            return;
        };
        self.forgive_stall(&mut inner);
        {
            let _reentrant = self.base_mut();
            inner.poll();
        }
        if self.flush_wanted {
            self.flush_wanted = false;
            self.flush_usec = Time::singleton().get_ticks_usec() as i64;
        }
        while let Some(packet) = Packet::take(&mut inner) {
            self.arrived(packet);
        }
        if self.hold_silent {
            let now = ticks_msec();
            for (_, held) in self.hold.release(now) {
                self.send(&mut inner, held);
            }
        }
    }

    fn get_available_packet_count(&self) -> i32 {
        self.queue.len() as i32
    }

    fn get_packet_script(&mut self) -> PackedByteArray {
        let Some(packet) = self.queue.pop_front() else {
            return PackedByteArray::new();
        };
        self.last = (packet.peer, packet.channel, packet.mode);
        packet.data
    }

    fn get_packet_peer(&self) -> i32 {
        self.front().0
    }

    fn get_packet_channel(&self) -> i32 {
        self.front().1
    }

    fn get_packet_mode(&self) -> TransferMode {
        self.front().2
    }

    fn put_packet_script(&mut self, buffer: PackedByteArray) -> Error {
        let Some(mut inner) = self.open() else {
            return Error::ERR_UNCONFIGURED;
        };
        let packet = Packet {
            data: buffer,
            peer: self.target,
            channel: self.channel,
            mode: self.mode,
        };
        if !self.hold_silent || packet.peer <= 0 || !self.hold.holds(packet.peer, ticks_msec()) {
            return self.send(&mut inner, packet);
        }
        let (peer, size) = (packet.peer, packet.data.len());
        let reliable = packet.mode == TransferMode::RELIABLE;
        if let Verdict::Send(all) = self.hold.offer(peer, packet, size, reliable) {
            for held in all {
                self.send(&mut inner, held);
            }
        }
        Error::OK
    }

    fn get_max_packet_size(&self) -> i32 {
        self.inner.as_ref().map_or(1 << 24, max_packet)
    }

    fn set_target_peer(&mut self, peer: i32) {
        self.target = peer;
    }

    fn set_transfer_channel(&mut self, channel: i32) {
        self.channel = channel;
    }

    fn get_transfer_channel(&self) -> i32 {
        self.channel
    }

    fn set_transfer_mode(&mut self, mode: TransferMode) {
        self.mode = mode;
    }

    fn get_transfer_mode(&self) -> TransferMode {
        self.mode
    }

    fn get_unique_id(&self) -> i32 {
        self.inner.as_ref().map_or(0, |p| p.get_unique_id())
    }

    fn is_server(&self) -> bool {
        self.inner.as_ref().is_some_and(|p| p.get_unique_id() == 1)
    }

    fn is_server_relay_supported(&self) -> bool {
        self.inner
            .as_ref()
            .is_some_and(|p| p.is_server_relay_supported())
    }

    fn get_connection_status(&self) -> ConnectionStatus {
        match &self.inner {
            Some(p) if !self.closed => p.get_connection_status(),
            _ => ConnectionStatus::DISCONNECTED,
        }
    }

    fn set_refuse_new_connections(&mut self, enable: bool) {
        if let Some(p) = &mut self.inner {
            p.set_refuse_new_connections(enable);
        }
    }

    fn is_refusing_new_connections(&self) -> bool {
        self.inner
            .as_ref()
            .is_some_and(|p| p.is_refusing_new_connections())
    }

    fn disconnect_peer(&mut self, peer: i32, force: bool) {
        if let Some(mut inner) = self.inner.clone() {
            let _reentrant = self.base_mut();
            inner.disconnect_peer_ex(peer).force(force).done();
        }
    }

    fn close(&mut self) {
        self.hold.clear();
        let Some(mut inner) = self.open() else {
            return;
        };
        self.closed = true;
        {
            let _reentrant = self.base_mut();
            inner.close();
        }
        self.queue.clear();
    }
}
