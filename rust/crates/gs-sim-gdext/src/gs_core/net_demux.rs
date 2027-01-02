//! `GSSimUdpDemux`: one public UDP port shared by an ENet host and connectionless protocols. A datagram goes to the
//! first handler that claims it, else to the relay standing for its remote. `GSUdpDemux` is the script's view of it.

use std::collections::BTreeMap;

use godot::builtin::AnyArray;
use godot::classes::{PacketPeerUdp, Time};
use godot::global::Error;
use godot::prelude::*;

use super::net_handshake::is_enet_connect;
use super::tell;

const CHANNEL: &str = "transport";
const LOOPBACK: &str = "127.0.0.1";
/// A relay nothing has crossed for this long is closed.
const RELAY_IDLE_MS: u64 = 45_000;
/// A relay whose ENet peer has not connected by this age is closed.
const HANDSHAKE_MS: u64 = 10_000;

struct Relay {
    socket: Gd<PacketPeerUdp>,
    ip: GString,
    port: i32,
    local: i32,
    /// When it was opened, until its ENet peer connects.
    pending_since: Option<u64>,
    seen: u64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimUdpDemux {
    /// Most relays allowed at once. Bounds the sockets a flood can open.
    #[var]
    #[init(val = 128)]
    max_relays: i64,
    /// Most relays one address may hold before their ENet peers connect; 0 is no limit.
    #[var]
    #[init(val = 8)]
    max_pending_per_ip: i64,
    /// `GSLog.warn` and `GSLog.debug`, for rare events.
    #[var]
    #[init(val = Callable::invalid())]
    warn: Callable,
    #[var]
    #[init(val = Callable::invalid())]
    debug: Callable,
    socket: Option<Gd<PacketPeerUdp>>,
    enet_port: i32,
    /// (claim, handle), in the order they were added.
    handlers: Vec<(Callable, Callable)>,
    relays: BTreeMap<(String, i32), Relay>,
    relayed_in: i64,
    relayed_out: i64,
    handled: i64,
    dropped: i64,
    _base: Base<RefCounted>,
}

fn pending_full(pending: usize, most: i64) -> bool {
    most > 0 && pending as i64 >= most
}

fn live(pending_since: Option<u64>, seen: u64, now: u64) -> bool {
    pending_since.is_none_or(|since| now.saturating_sub(since) <= HANDSHAKE_MS)
        && now.saturating_sub(seen) <= RELAY_IDLE_MS
}

fn now() -> u64 {
    Time::singleton().get_ticks_msec()
}

#[godot_api]
impl GSSimUdpDemux {
    /// Binds the public port; [param enet_port] is the loopback port the ENet host listens on. An engine error.
    #[func]
    fn open(&mut self, port: i32, bind: GString, enet_port: i32) -> Error {
        crate::calls::hit("GSSimUdpDemux.open");
        let mut socket = PacketPeerUdp::new_gd();
        let err = socket.bind_ex(port).bind_address(&bind).done();
        if err == Error::OK {
            self.socket = Some(socket);
            self.enet_port = enet_port;
        }
        err
    }

    #[func]
    fn is_open(&self) -> bool {
        crate::calls::hit("GSSimUdpDemux.is_open");
        self.socket.is_some()
    }

    #[func]
    pub(crate) fn public_port(&self) -> i32 {
        crate::calls::hit("GSSimUdpDemux.public_port");
        self.port()
    }

    /// A connectionless protocol on this port: `claim(data) -> bool`, `handle(data, ip, port) -> Array` of replies.
    #[func]
    pub(crate) fn add_handler(&mut self, claim: Callable, handle: Callable) {
        crate::calls::hit("GSSimUdpDemux.add_handler");
        self.handlers.push((claim, handle));
    }

    #[func]
    pub(crate) fn remove_handler(&mut self, handle: Callable) {
        crate::calls::hit("GSSimUdpDemux.remove_handler");
        self.handlers.retain(|(_, held)| *held != handle);
    }

    #[func(rename = pump_in)]
    fn pump_in_script(&mut self) {
        crate::calls::hit("GSSimUdpDemux.pump_in");
        self.pump_in();
    }

    #[func(rename = pump_out)]
    fn pump_out_script(&mut self) {
        crate::calls::hit("GSSimUdpDemux.pump_out");
        self.pump_out();
    }

    /// The real remote behind a relay's loopback port, `{ip, port}`, or empty.
    #[func]
    fn remote_for_relay_port(&self, relay_port: i32) -> VarDictionary {
        crate::calls::hit("GSSimUdpDemux.remote_for_relay_port");
        let mut remote = VarDictionary::new();
        if let Some((ip, port)) = self.remote(relay_port) {
            remote.set("ip", &ip);
            remote.set("port", port);
        }
        remote
    }

    #[func(rename = release_relay_port)]
    fn release_script(&mut self, relay_port: i32) {
        crate::calls::hit("GSSimUdpDemux.release_relay_port");
        self.release(relay_port);
    }

    #[func]
    fn relay_count(&self) -> i64 {
        crate::calls::hit("GSSimUdpDemux.relay_count");
        self.relays.len() as i64
    }

    #[func(rename = close)]
    fn close_script(&mut self) {
        crate::calls::hit("GSSimUdpDemux.close");
        self.close();
    }

    #[func(rename = describe)]
    fn describe_script(&self) -> VarDictionary {
        crate::calls::hit("GSSimUdpDemux.describe");
        self.describe()
    }

    #[func]
    fn is_enet_connect(data: PackedByteArray) -> bool {
        crate::calls::hit("GSSimUdpDemux.is_enet_connect");
        is_enet_connect(data.as_slice())
    }
}

impl GSSimUdpDemux {
    fn port(&self) -> i32 {
        self.socket.as_ref().map_or(0, |s| s.get_local_port())
    }

    /// Moves datagrams from the public port to handlers and relays; before the ENet host is serviced.
    pub(super) fn pump_in(&mut self) {
        // Asked again each time: a handler may close this port.
        while let Some(mut socket) = self.socket.clone() {
            if socket.get_available_packet_count() <= 0 {
                return;
            }
            let data = socket.get_packet();
            let (ip, port) = (socket.get_packet_ip(), socket.get_packet_port());
            if self.dispatch(&mut socket, &data, &ip, port) {
                continue;
            }
            let Some(relay) = self.relay_for(&ip, port, &data) else {
                self.dropped += 1;
                continue;
            };
            relay.socket.put_packet(&data);
            relay.seen = now();
            self.relayed_in += 1;
        }
    }

    fn dispatch(
        &mut self,
        socket: &mut Gd<PacketPeerUdp>,
        data: &PackedByteArray,
        ip: &GString,
        port: i32,
    ) -> bool {
        let mut at = 0;
        while let Some((claim, handle)) = self.handlers.get(at).cloned() {
            at += 1;
            let replies = {
                // A handler is script and may ask this object something.
                let _reentrant = self.base_mut();
                if let Some(reply) =
                    crate::gs_net::query::shared(&claim, &handle, data, ip, i64::from(port))
                {
                    let Some(packets) = reply else { continue };
                    for packet in packets.iter_shared() {
                        socket.set_dest_address(ip, port);
                        socket.put_packet(&packet);
                    }
                    drop(_reentrant);
                    self.handled += 1;
                    return true;
                }
                if !claim.call(&[data.to_variant()]).booleanize() {
                    continue;
                }
                handle.call(&[data.to_variant(), ip.to_variant(), port.to_variant()])
            };
            self.handled += 1;
            if let Ok(replies) = replies.try_to::<AnyArray>() {
                for reply in replies.iter_shared() {
                    if let Ok(reply) = reply.try_to::<PackedByteArray>() {
                        socket.set_dest_address(ip, port);
                        socket.put_packet(&reply);
                    }
                }
            }
            return true;
        }
        false
    }

    /// Moves what ENet sent to each relay back out to its remote; after the ENet host is serviced.
    pub(super) fn pump_out(&mut self) {
        let Some(public) = &mut self.socket else {
            return;
        };
        let now = now();
        let mut sent = 0;
        self.relays.retain(|_, relay| {
            if relay.socket.get_available_packet_count() > 0 {
                relay.seen = now;
            }
            if !live(relay.pending_since, relay.seen, now) {
                relay.socket.close();
                return false;
            }
            public.set_dest_address(&relay.ip, relay.port);
            while relay.socket.get_available_packet_count() > 0 {
                public.put_packet(&relay.socket.get_packet());
                sent += 1;
            }
            true
        });
        self.relayed_out += sent;
    }

    fn relay_for(&mut self, ip: &GString, port: i32, data: &PackedByteArray) -> Option<&mut Relay> {
        let key = (ip.to_string(), port);
        if !self.relays.contains_key(&key) {
            // Only a connect opens a relay. Anything else from an unknown source is noise, or for one that expired.
            if !is_enet_connect(data.as_slice()) {
                return None;
            }
            let relay = self.open_relay(ip, port)?;
            self.relays.insert(key.clone(), relay);
        }
        self.relays.get_mut(&key)
    }

    fn open_relay(&self, ip: &GString, port: i32) -> Option<Relay> {
        let mut fields = VarDictionary::new();
        fields.set("from", ip);
        if self.relays.len() as i64 >= self.max_relays {
            fields.set("limit", self.max_relays);
            tell(&self.warn, CHANNEL, "udp relay limit reached", &fields);
            return None;
        }
        let pending = self
            .relays
            .iter()
            .filter(|((from, _), r)| r.pending_since.is_some() && *from == ip.to_string())
            .count();
        if pending_full(pending, self.max_pending_per_ip) {
            fields.set("limit", self.max_pending_per_ip);
            tell(
                &self.debug,
                CHANNEL,
                "udp relay refused: too many unconnected from one address",
                &fields,
            );
            return None;
        }
        let mut socket = PacketPeerUdp::new_gd();
        if socket.bind_ex(0).bind_address(LOOPBACK).done() != Error::OK {
            tell(
                &self.warn,
                CHANNEL,
                "could not open a udp relay socket",
                &fields,
            );
            return None;
        }
        socket.set_dest_address(LOOPBACK, self.enet_port);
        fields.set("port", port);
        tell(&self.debug, CHANNEL, "udp relay opened", &fields);
        Some(Relay {
            local: socket.get_local_port(),
            socket,
            ip: ip.clone(),
            port,
            pending_since: Some(now()),
            seen: now(),
        })
    }

    pub(super) fn remote(&self, relay_port: i32) -> Option<(GString, i32)> {
        self.relays
            .values()
            .find(|r| r.local == relay_port)
            .map(|r| (r.ip.clone(), r.port))
    }

    /// The ENet peer behind a loopback port has connected.
    pub(super) fn confirm(&mut self, relay_port: i32) {
        for relay in self.relays.values_mut() {
            if relay.local == relay_port {
                relay.pending_since = None;
            }
        }
    }

    /// Closes the relay standing for a loopback port: its ENet peer has gone.
    pub(super) fn release(&mut self, relay_port: i32) {
        self.relays.retain(|_, relay| {
            let keep = relay.local != relay_port;
            if !keep {
                relay.socket.close();
            }
            keep
        });
    }

    pub(super) fn close(&mut self) {
        for relay in self.relays.values_mut() {
            relay.socket.close();
        }
        self.relays.clear();
        if let Some(mut socket) = self.socket.take() {
            socket.close();
        }
    }

    pub(super) fn describe(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("port", self.port());
        out.set("enet_loopback_port", self.enet_port);
        out.set("relays", self.relays.len() as i64);
        out.set("handlers", self.handlers.len() as i64);
        out.set("relayed_in", self.relayed_in);
        out.set("relayed_out", self.relayed_out);
        out.set("handled", self.handled);
        out.set("dropped", self.dropped);
        out
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimUdpDemuxHost {}

fn core(host: &Gd<Object>) -> Option<Gd<GSSimUdpDemux>> {
    host.get("native").try_to().ok()
}

#[godot_api]
impl GSSimUdpDemuxHost {
    #[func(gd_self)]
    fn is_open(this: Gd<Self>) -> bool {
        core(&this.upcast()).is_some_and(|core| core.bind().is_open())
    }
    #[func(gd_self)]
    fn public_port(this: Gd<Self>) -> i32 {
        core(&this.upcast()).map_or(0, |core| core.bind().port())
    }
    #[func(gd_self)]
    fn add_handler(this: Gd<Self>, claim: Callable, handle: Callable) {
        if let Some(mut core) = core(&this.upcast()) {
            core.bind_mut().add_handler(claim, handle);
        }
    }
    #[func(gd_self)]
    fn remove_handler(this: Gd<Self>, handle: Callable) {
        if let Some(mut core) = core(&this.upcast()) {
            core.bind_mut().remove_handler(handle);
        }
    }
    #[func(gd_self)]
    fn remote_for_relay_port(this: Gd<Self>, relay_port: i32) -> VarDictionary {
        core(&this.upcast()).map_or_else(VarDictionary::new, |core| {
            core.bind().remote_for_relay_port(relay_port)
        })
    }
    #[func(gd_self)]
    fn release_relay_port(this: Gd<Self>, relay_port: i32) {
        if let Some(mut core) = core(&this.upcast()) {
            core.bind_mut().release(relay_port);
        }
    }
    #[func(gd_self)]
    fn relay_count(this: Gd<Self>) -> i64 {
        core(&this.upcast()).map_or(0, |core| core.bind().relay_count())
    }
    #[func(gd_self)]
    fn close(this: Gd<Self>) {
        if let Some(mut core) = core(&this.upcast()) {
            core.bind_mut().close();
        }
    }
    #[func(gd_self)]
    fn describe(this: Gd<Self>) -> VarDictionary {
        core(&this.upcast()).map_or_else(VarDictionary::new, |core| core.bind().describe())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconnected_relay_expires_even_while_traffic_crosses_it() {
        assert!(live(Some(0), HANDSHAKE_MS, HANDSHAKE_MS));
        assert!(!live(Some(0), HANDSHAKE_MS + 1, HANDSHAKE_MS + 1));
        assert!(live(None, HANDSHAKE_MS + 1, HANDSHAKE_MS + 1));
        assert!(!live(None, 0, RELAY_IDLE_MS + 1));
    }

    #[test]
    fn one_address_holds_a_bounded_number_of_unconnected_relays() {
        assert!(!pending_full(7, 8));
        assert!(pending_full(8, 8));
        assert!(!pending_full(1000, 0));
    }
}
