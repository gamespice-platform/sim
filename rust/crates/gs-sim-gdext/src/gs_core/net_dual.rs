//! `GSSimDualPeer`: a WebSocket server and an ENet server behind one server peer. The engine calls it for every packet
//! and no script runs. `GSDualPeer` is the script's view of it.
//!
//! The inner peers' signals run script while they poll or disconnect (a joined player's first sends), so every call
//! into them that can come back holds `base_mut()`, which lets this peer be entered again.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use godot::classes::multiplayer_peer::{ConnectionStatus, TransferMode};
use godot::classes::web_socket_peer::State;
use godot::classes::{
    IMultiplayerPeerExtension, MultiplayerPeer, MultiplayerPeerExtension, WebSocketMultiplayerPeer,
};
use godot::global::Error;
use godot::prelude::*;

use super::net_demux::GSSimUdpDemux;
use super::net_screen::GSSimTcpScreen;
use super::{Packet, link, max_packet, tell};

const CHANNEL: &str = "transport";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    WebSocket,
    Enet,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Backend::WebSocket => "websocket",
            Backend::Enet => "enet",
        }
    }
}

/// A peer this server has admitted.
struct Member {
    backend: Backend,
    /// The loopback port of its relay, for ENet behind the demux.
    relay: Option<i32>,
}

/// The backend whose `peer_disconnected` is being emitted right now, and for whom; 0 is nobody.
#[derive(Clone, Copy, Default)]
struct Departing {
    websocket: i32,
    enet: i32,
}

#[derive(GodotClass)]
#[class(tool, base = MultiplayerPeerExtension, init)]
pub struct GSSimDualPeer {
    #[var(no_set)]
    websocket: Option<Gd<MultiplayerPeer>>,
    #[var(no_set)]
    enet: Option<Gd<MultiplayerPeer>>,
    /// `GSLog.warn` and `GSLog.debug`, for rare events.
    #[var]
    #[init(val = Callable::invalid())]
    warn: Callable,
    #[var]
    #[init(val = Callable::invalid())]
    debug: Callable,
    #[var(no_set)]
    demux: Option<Gd<GSSimUdpDemux>>,
    #[var(no_set)]
    screen: Option<Gd<GSSimTcpScreen>>,
    members: BTreeMap<i32, Member>,
    /// WebSocket peer id -> the client behind the screen, read when it joins: the screen's link may close before the
    /// peer's `peer_disconnected` handlers ask.
    remotes: BTreeMap<i32, (GString, i32)>,
    queue: VecDeque<Packet>,
    /// What the last packet handed out was, for a reader that asks after taking it.
    #[init(val = (0, 0, TransferMode::RELIABLE))]
    last: (i32, i32, TransferMode),
    target: i32,
    channel: i32,
    #[init(val = TransferMode::RELIABLE)]
    mode: TransferMode,
    refusing: bool,
    closed: bool,
    flush_queued: bool,
    collisions: i64,
    departing: Departing,
    _base: Base<MultiplayerPeerExtension>,
}

#[godot_api]
impl GSSimDualPeer {
    /// The servers this peer stands for, either may be null, and what stands in front of each. Once per peer.
    #[func]
    fn setup(
        &mut self,
        websocket: Option<Gd<MultiplayerPeer>>,
        enet: Option<Gd<MultiplayerPeer>>,
        demux: Option<Gd<GSSimUdpDemux>>,
        screen: Option<Gd<GSSimTcpScreen>>,
    ) {
        crate::calls::hit("GSSimDualPeer.setup");
        // A method's Callable holds no reference to this peer, so the two do not keep each other alive.
        let this = self.to_gd();
        for (inner, backend) in [(&websocket, Backend::WebSocket), (&enet, Backend::Enet)] {
            let Some(inner) = inner else {
                continue;
            };
            let mut inner = inner.clone();
            for (signal, event) in [("peer_connected", "joined"), ("peer_disconnected", "left")] {
                let method = format!("on_{}_{event}", backend.name());
                inner.connect(signal, &Callable::from_object_method(&this, &method));
            }
        }
        self.websocket = websocket;
        self.enet = enet;
        self.demux = demux;
        self.screen = screen;
    }

    #[func]
    fn on_websocket_joined(&mut self, id: i32) {
        crate::calls::hit("GSSimDualPeer.on_websocket_joined");
        self.joined(id, Backend::WebSocket);
    }

    #[func]
    fn on_websocket_left(&mut self, id: i32) {
        crate::calls::hit("GSSimDualPeer.on_websocket_left");
        self.left(id, Backend::WebSocket);
    }

    #[func]
    fn on_enet_joined(&mut self, id: i32) {
        crate::calls::hit("GSSimDualPeer.on_enet_joined");
        self.joined(id, Backend::Enet);
    }

    #[func]
    fn on_enet_left(&mut self, id: i32) {
        crate::calls::hit("GSSimDualPeer.on_enet_left");
        self.left(id, Backend::Enet);
    }

    /// Queued once per frame that sent to a WebSocket client: its bytes are at the screen, not yet at the client.
    #[func]
    fn flush_screen(&mut self) {
        crate::calls::hit("GSSimDualPeer.flush_screen");
        self.flush_queued = false;
        if !self.closed
            && let Some(screen) = &mut self.screen
        {
            screen.bind_mut().flush();
        }
    }

    /// "websocket", "enet" or "" for an unknown id.
    #[func]
    pub(crate) fn backend_name(&self, peer_id: i32) -> GString {
        crate::calls::hit("GSSimDualPeer.backend_name");
        GString::from(self.backend_of(peer_id).map_or("", Backend::name))
    }

    /// The remote address of a peer, whichever backend it is on.
    #[func]
    pub(crate) fn get_peer_address(&self, peer_id: i32) -> GString {
        crate::calls::hit("GSSimDualPeer.get_peer_address");
        self.remote(peer_id).0
    }

    /// The remote port of a peer, whichever backend it is on.
    #[func]
    fn get_peer_port(&self, peer_id: i32) -> i32 {
        crate::calls::hit("GSSimDualPeer.get_peer_port");
        self.remote(peer_id).1
    }

    #[func(rename = peer_counts)]
    fn peer_counts_script(&self) -> VarDictionary {
        crate::calls::hit("GSSimDualPeer.peer_counts");
        self.peer_counts()
    }

    #[func]
    fn describe(&self) -> VarDictionary {
        crate::calls::hit("GSSimDualPeer.describe");
        let mut out = VarDictionary::new();
        out.set("websocket", self.websocket.is_some());
        out.set("enet", self.enet.is_some());
        out.set("peers", &self.peer_counts());
        out.set("id_collisions", self.collisions);
        if let Some(demux) = &self.demux {
            out.set("demux", &demux.bind().describe());
        }
        if let Some(screen) = &self.screen {
            out.set("screen", &screen.bind().describe());
        }
        out
    }
}

impl GSSimDualPeer {
    fn backend_of(&self, id: i32) -> Option<Backend> {
        self.members.get(&id).map(|m| m.backend)
    }

    fn inner(&self, backend: Backend) -> Option<Gd<MultiplayerPeer>> {
        match backend {
            Backend::WebSocket => self.websocket.clone(),
            Backend::Enet => self.enet.clone(),
        }
    }

    fn inners(&self) -> impl Iterator<Item = Gd<MultiplayerPeer>> + use<> {
        [self.websocket.clone(), self.enet.clone()]
            .into_iter()
            .flatten()
    }

    fn peer_counts(&self) -> VarDictionary {
        let count = |backend| {
            self.members
                .values()
                .filter(|m| m.backend == backend)
                .count() as i64
        };
        let mut out = VarDictionary::new();
        out.set("websocket", count(Backend::WebSocket));
        out.set("enet", count(Backend::Enet));
        out
    }

    fn remote(&self, id: i32) -> (GString, i32) {
        let Some(member) = self.members.get(&id) else {
            // Its peer_disconnected is being emitted: the screen's answer outlives the entry.
            return self.remotes.get(&id).cloned().unwrap_or_default();
        };
        let Some(mut inner) = self.inner(member.backend) else {
            return Default::default();
        };
        if member.backend == Backend::WebSocket {
            return self
                .remotes
                .get(&id)
                .cloned()
                .unwrap_or_else(|| websocket_remote(&mut inner, id));
        }
        let Some(mut peer) = link(&mut inner, id) else {
            return Default::default();
        };
        let port = whole(&mut peer, "get_remote_port", &[]);
        if let Some(demux) = &self.demux
            && let Some(remote) = demux.bind().remote(member.relay.unwrap_or(port))
        {
            return remote;
        }
        (text(&mut peer, "get_remote_address", &[]), port)
    }

    fn joined(&mut self, id: i32, backend: Backend) {
        let Some(mut inner) = self.inner(backend) else {
            return;
        };
        let mut fields = VarDictionary::new();
        fields.set("id", id);
        fields.set("backend", backend.name());
        if self.members.contains_key(&id) {
            self.collisions += 1;
            tell(
                &self.warn,
                CHANNEL,
                "peer id taken by the other backend; disconnecting the newcomer",
                &fields,
            );
            let _reentrant = self.base_mut();
            inner.disconnect_peer_ex(id).force(true).done();
            return;
        }
        let mut relay = None;
        match backend {
            Backend::Enet if self.demux.is_some() => {
                let port = link(&mut inner, id).map(|mut p| whole(&mut p, "get_remote_port", &[]));
                relay = Some(port.unwrap_or(0));
                if let Some(demux) = &mut self.demux {
                    demux.bind_mut().confirm(port.unwrap_or(0));
                }
            }
            Backend::WebSocket => {
                if let Some(screen) = &self.screen {
                    let port = websocket_remote(&mut inner, id).1;
                    if let Some(remote) = screen.bind().remote(port) {
                        self.remotes.insert(id, remote);
                    }
                }
            }
            Backend::Enet => {}
        }
        self.members.insert(id, Member { backend, relay });
        tell(&self.debug, CHANNEL, "peer joined", &fields);
        self.base_mut()
            .emit_signal("peer_connected", &[id.to_variant()]);
    }

    fn left(&mut self, id: i32, backend: Backend) {
        // A collision's newcomer was never admitted; its disconnect is not ours to report.
        if self.backend_of(id) != Some(backend) {
            return;
        }
        if let Some(Member {
            relay: Some(port), ..
        }) = self.members.remove(&id)
            && let Some(demux) = &mut self.demux
        {
            demux.bind_mut().release(port);
        }
        // Both backends emit this before they drop the peer from their own table; see `broadcast`.
        let outer = self.departing;
        match backend {
            Backend::WebSocket => self.departing.websocket = id,
            Backend::Enet => self.departing.enet = id,
        }
        self.base_mut()
            .emit_signal("peer_disconnected", &[id.to_variant()]);
        self.remotes.remove(&id);
        self.departing = outer;
    }

    fn serve(&mut self, backend: Backend) {
        let Some(mut inner) = self.inner(backend) else {
            return;
        };
        {
            let _reentrant = self.base_mut();
            inner.poll();
        }
        while let Some(packet) = Packet::take(&mut inner) {
            if self.backend_of(packet.peer) == Some(backend) {
                self.queue.push_back(packet);
            }
        }
    }

    /// Whether `id` can still take a packet. ENet frees a departing client's channels when its datagram is read but
    /// keeps it in the table until its DISCONNECT dispatches; WebSocket keeps a closed peer until its next poll. A send
    /// to either raises an engine ERROR. A stand-in that is not a `WebSocketMultiplayerPeer` is taken as open.
    fn sendable(&self, backend: Backend, id: i32) -> bool {
        let Some(mut inner) = self.inner(backend) else {
            return false;
        };
        match backend {
            Backend::Enet => {
                link(&mut inner, id).is_some_and(|mut p| whole(&mut p, "get_channels", &[]) > 0)
            }
            Backend::WebSocket => match inner.try_cast::<WebSocketMultiplayerPeer>() {
                Ok(server) => server
                    .get_peer(id)
                    .is_some_and(|p| p.get_ready_state() == State::OPEN),
                Err(_) => true,
            },
        }
    }

    fn send(&mut self, backend: Backend, target: i32, buffer: &PackedByteArray) -> Error {
        let Some(mut inner) = self.inner(backend) else {
            return Error::OK;
        };
        inner.set_transfer_channel(self.channel);
        inner.set_transfer_mode(self.mode);
        inner.set_target_peer(target);
        let err = {
            let _reentrant = self.base_mut();
            inner.put_packet(buffer)
        };
        if backend == Backend::WebSocket && self.screen.is_some() && !self.flush_queued {
            // Once per frame, not per packet: a flush visits every link.
            self.flush_queued = true;
            self.to_gd().call_deferred("flush_screen", &[]);
        }
        err
    }

    /// Everybody on `backend`, or all but `excluded` when not 0. The engine's own broadcast also reaches a peer that is
    /// leaving, so while one is in the table each live peer is sent to by itself; otherwise it is one broadcast.
    fn broadcast(&mut self, backend: Backend, excluded: i32, buffer: &PackedByteArray) -> Error {
        // ENet's plain broadcast skips a leaving peer by itself; only its all-but-one loop does not.
        if backend == Backend::Enet && excluded == 0 {
            return self.send(backend, 0, buffer);
        }
        let departing = match backend {
            Backend::WebSocket => self.departing.websocket,
            Backend::Enet => self.departing.enet,
        };
        let mut leaving = departing != 0 && departing != excluded;
        let mut live = Vec::new();
        for (&id, member) in &self.members {
            if member.backend != backend || id == excluded {
                continue;
            }
            if self.sendable(backend, id) {
                live.push(id);
            } else {
                leaving = true;
            }
        }
        if !leaving {
            return self.send(backend, -excluded, buffer);
        }
        let mut result = Error::OK;
        for id in live {
            let err = self.send(backend, id, buffer);
            if err != Error::OK {
                result = err;
            }
        }
        result
    }

    /// Tells every ENet client the server is going, through the demux, before closing: behind it a send reaches only
    /// the loopback relay until its pump, so closing at once left clients to their peer timeout.
    fn say_goodbye(&mut self, demux: &mut Gd<GSSimUdpDemux>) {
        let Some(mut enet) = self.enet.clone() else {
            return;
        };
        let ids: Vec<i32> = self
            .members
            .iter()
            .filter(|(_, m)| m.backend == Backend::Enet)
            .map(|(&id, _)| id)
            .collect();
        let _reentrant = self.base_mut();
        for id in ids {
            enet.disconnect_peer_ex(id).force(false).done();
        }
        for _ in 0..4 {
            enet.poll();
            demux.bind_mut().pump_out();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The packet a reader asks about: the front one, or the last one taken.
    fn front(&self) -> (i32, i32, TransferMode) {
        self.queue
            .front()
            .map_or(self.last, |p| (p.peer, p.channel, p.mode))
    }
}

/// `object.method(args)` as a whole number, 0 when it has none to give.
fn whole(object: &mut Gd<Object>, method: &str, args: &[Variant]) -> i32 {
    object.call(method, args).try_to().unwrap_or_default()
}

fn text(object: &mut Gd<Object>, method: &str, args: &[Variant]) -> GString {
    object
        .call(method, args)
        .try_to_relaxed()
        .unwrap_or_default()
}

/// The remote the WebSocket server itself sees, by name: a test's stand-in answers too.
fn websocket_remote(inner: &mut Gd<MultiplayerPeer>, id: i32) -> (GString, i32) {
    let mut inner = inner.clone().upcast::<Object>();
    let id = [id.to_variant()];
    (
        text(&mut inner, "get_peer_address", &id),
        whole(&mut inner, "get_peer_port", &id),
    )
}

#[godot_api]
impl IMultiplayerPeerExtension for GSSimDualPeer {
    fn poll(&mut self) {
        if self.closed {
            return;
        }
        let (demux, screen) = (self.demux.clone(), self.screen.clone());
        if let Some(mut demux) = demux.clone() {
            // A handler is script and may ask this peer something.
            let _reentrant = self.base_mut();
            demux.bind_mut().pump_in();
        }
        // Client bytes cross the screen before the WebSocket server reads, and its replies cross back right after it
        // writes (it writes in poll), so the screen adds no frame.
        if let Some(mut screen) = screen.clone() {
            screen.bind_mut().pump_in();
        }
        self.serve(Backend::WebSocket);
        if let Some(mut screen) = screen {
            screen.bind_mut().pump_out();
        }
        self.serve(Backend::Enet);
        if let Some(mut demux) = demux {
            demux.bind_mut().pump_out();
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
        if self.closed {
            return Error::ERR_UNCONFIGURED;
        }
        let target = self.target;
        if target > 0 {
            let Some(backend) = self.backend_of(target) else {
                return Error::ERR_INVALID_PARAMETER;
            };
            if !self.sendable(backend, target) {
                // Leaving: its disconnect event is on its way. ENet drops such a send without a word, and so does this.
                return Error::OK;
            }
            return self.send(backend, target, &buffer);
        }
        // 0 is everybody; -id is everybody but id, and only the backend holding that peer is told to skip it.
        let skipped = self.backend_of(-target);
        let mut result = Error::OK;
        for backend in [Backend::WebSocket, Backend::Enet] {
            if self.inner(backend).is_none() {
                continue;
            }
            let excluded = if skipped == Some(backend) { -target } else { 0 };
            let err = self.broadcast(backend, excluded, &buffer);
            if err != Error::OK {
                result = err;
            }
        }
        result
    }

    fn get_max_packet_size(&self) -> i32 {
        self.inners()
            .map(|p| max_packet(&p))
            .fold(1 << 24, i32::min)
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
        1
    }

    fn is_server(&self) -> bool {
        true
    }

    fn is_server_relay_supported(&self) -> bool {
        true
    }

    fn get_connection_status(&self) -> ConnectionStatus {
        let up = !self.closed
            && self
                .inners()
                .any(|p| p.get_connection_status() == ConnectionStatus::CONNECTED);
        if up {
            ConnectionStatus::CONNECTED
        } else {
            ConnectionStatus::DISCONNECTED
        }
    }

    fn set_refuse_new_connections(&mut self, enable: bool) {
        self.refusing = enable;
        for mut inner in self.inners() {
            inner.set_refuse_new_connections(enable);
        }
    }

    fn is_refusing_new_connections(&self) -> bool {
        self.refusing
    }

    fn disconnect_peer(&mut self, peer: i32, force: bool) {
        let Some(backend) = self.backend_of(peer) else {
            return;
        };
        if let Some(mut inner) = self.inner(backend) {
            let _reentrant = self.base_mut();
            inner.disconnect_peer_ex(peer).force(force).done();
        }
        if force {
            self.left(peer, backend);
        }
    }

    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let demux = self.demux.clone();
        if let Some(mut demux) = demux.clone() {
            self.say_goodbye(&mut demux);
        }
        for mut inner in self.inners() {
            let _reentrant = self.base_mut();
            inner.close();
        }
        if let Some(mut demux) = demux {
            demux.bind_mut().close();
        }
        if let Some(mut screen) = self.screen.clone() {
            // What the WebSocket server wrote as it closed is still on loopback.
            let mut screen = screen.bind_mut();
            screen.pump_out();
            screen.close();
        }
        self.members.clear();
        self.remotes.clear();
        self.queue.clear();
    }
}
