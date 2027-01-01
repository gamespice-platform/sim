//! `GSSimTcpScreen`: the public side of the WebSocket port. It reads each connection's first bytes, closes what is no
//! WebSocket handshake, and relays the rest over loopback. `GSTcpScreen` is the script's view of it.

use godot::classes::stream_peer_socket::Status;
use godot::classes::{StreamPeerTcp, TcpServer, Time};
use godot::global::{Error, error_string};
use godot::prelude::*;

use super::net_handshake::{
    MAX_HEADER_BYTES, TLS_HANDSHAKE, Verdict, client_address, first_line, judge,
};
use super::tell;

const CHANNEL: &str = "transport";
const LOOPBACK: &str = "127.0.0.1";

/// A connection whose request is not whole yet.
struct Waiting {
    outer: Gd<StreamPeerTcp>,
    since: u64,
    held: Vec<u8>,
}

struct Link {
    outer: Gd<StreamPeerTcp>,
    inner: Gd<StreamPeerTcp>,
    to_inner: Vec<u8>,
    to_outer: Vec<u8>,
    ip: GString,
    port: i32,
    inner_port: i32,
}

impl Link {
    /// Closes both ends, giving each the bytes still owed to it first.
    fn close(&mut self) {
        write_from(&mut self.outer, &mut self.to_outer);
        write_from(&mut self.inner, &mut self.to_inner);
        self.inner.disconnect_from_host();
        self.outer.disconnect_from_host();
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTcpScreen {
    /// Most connections at once, waiting and relayed.
    #[var]
    #[init(val = 256)]
    max_links: i64,
    /// Bytes held each way for a side that is slow to take them.
    #[var]
    #[init(val = 1 << 18)]
    max_buffered: i64,
    /// How long a connection may take to send its whole request.
    #[var]
    #[init(val = 5.0)]
    first_byte_timeout_sec: f64,
    /// Believe `X-Real-IP` from this machine.
    #[var]
    trust_proxy_address: bool,
    /// `GSLog.warn` and `GSLog.debug`, for rare events.
    #[var]
    #[init(val = Callable::invalid())]
    warn: Callable,
    #[var]
    #[init(val = Callable::invalid())]
    debug: Callable,
    server: Option<Gd<TcpServer>>,
    #[var(no_set)]
    public_port: i32,
    #[var]
    inner_port: i32,
    waiting: Vec<Waiting>,
    links: Vec<Link>,
    relayed: i64,
    refused: i64,
    refused_tls: i64,
    refused_http: i64,
    timed_out: i64,
    over_limit: i64,
}

/// Up to `room` bytes `from` holds, or an engine error.
fn read(from: &mut Gd<StreamPeerTcp>, room: usize) -> Result<PackedByteArray, Error> {
    let size = (from.get_available_bytes().max(0) as usize).min(room);
    if size == 0 {
        return Ok(PackedByteArray::new());
    }
    let got = from.get_partial_data(size as i32);
    let err = got.at(0).try_to::<Error>().unwrap_or(Error::FAILED);
    if err != Error::OK {
        return Err(err);
    }
    got.at(1)
        .try_to::<PackedByteArray>()
        .map_err(|_| Error::FAILED)
}

/// Appends what `from` has, while `held` is under `max`.
fn read_into(from: &mut Gd<StreamPeerTcp>, held: &mut Vec<u8>, max: usize) {
    let room = max.saturating_sub(held.len());
    // A socket its poll found closed errors on get_available_bytes; pump_out closes the link.
    if room == 0 || from.get_status() != Status::CONNECTED {
        return;
    }
    if let Ok(data) = read(from, room) {
        held.extend_from_slice(data.as_slice());
    }
}

/// Writes as much of `held` as `to` takes and keeps the rest.
fn write_from(to: &mut Gd<StreamPeerTcp>, held: &mut Vec<u8>) {
    if held.is_empty() || to.get_status() != Status::CONNECTED {
        return;
    }
    let put = to.put_partial_data(&PackedByteArray::from(held.as_slice()));
    if put.at(0).try_to::<Error>().ok() != Some(Error::OK) {
        return;
    }
    let sent = put.at(1).try_to_relaxed::<i64>().unwrap_or(0).max(0) as usize;
    held.drain(..sent.min(held.len()));
}

#[godot_api]
impl GSSimTcpScreen {
    /// Listens on the public port; relayed connections go to [param inner_port] on loopback. An engine error.
    #[func]
    fn open(&mut self, port: i32, bind: GString, inner_port: i32) -> Error {
        crate::calls::hit("GSSimTcpScreen.open");
        let Ok(port) = u16::try_from(port) else {
            return Error::ERR_INVALID_PARAMETER;
        };
        let mut server = TcpServer::new_gd();
        let err = server.listen_ex(port).bind_address(&bind).done();
        if err == Error::OK {
            self.public_port = server.get_local_port();
            self.inner_port = inner_port;
            self.server = Some(server);
        }
        err
    }

    #[func]
    fn is_open(&self) -> bool {
        crate::calls::hit("GSSimTcpScreen.is_open");
        self.server.is_some()
    }

    #[func(rename = pump_in)]
    fn pump_in_script(&mut self) {
        crate::calls::hit("GSSimTcpScreen.pump_in");
        self.pump_in();
    }

    #[func(rename = pump_out)]
    fn pump_out_script(&mut self) {
        crate::calls::hit("GSSimTcpScreen.pump_out");
        self.pump_out();
    }

    #[func(rename = flush)]
    fn flush_script(&mut self) {
        crate::calls::hit("GSSimTcpScreen.flush");
        self.flush();
    }

    /// The remote a relayed connection stands for, by the port the WebSocket server sees: `{ip, port}`, or empty.
    #[func]
    fn remote_for_inner_port(&self, port: i32) -> VarDictionary {
        crate::calls::hit("GSSimTcpScreen.remote_for_inner_port");
        let mut remote = VarDictionary::new();
        if let Some((ip, port)) = self.remote(port) {
            remote.set("ip", &ip);
            remote.set("port", port);
        }
        remote
    }

    #[func]
    fn link_count(&self) -> i64 {
        crate::calls::hit("GSSimTcpScreen.link_count");
        self.links.len() as i64
    }

    #[func]
    fn waiting_count(&self) -> i64 {
        crate::calls::hit("GSSimTcpScreen.waiting_count");
        self.waiting.len() as i64
    }

    #[func(rename = close)]
    fn close_script(&mut self) {
        crate::calls::hit("GSSimTcpScreen.close");
        self.close();
    }

    #[func(rename = describe)]
    fn describe_script(&self) -> VarDictionary {
        crate::calls::hit("GSSimTcpScreen.describe");
        self.describe()
    }

    /// The address a handshake from [param host] with the header [param head] counts as.
    #[func]
    fn client_address(&self, host: GString, head: GString) -> GString {
        crate::calls::hit("GSSimTcpScreen.client_address");
        let (host, head) = (host.to_string(), head.to_string());
        GString::from(client_address(&host, &head, self.trust_proxy_address))
    }
}

impl GSSimTcpScreen {
    /// Accepts, screens first bytes, and moves client bytes towards the WebSocket server; before that server's poll.
    pub(super) fn pump_in(&mut self) {
        if self.server.is_none() {
            return;
        }
        self.accept();
        self.screen();
        let max = self.max_buffered.max(0) as usize;
        // No poll here: status is pump_out's, once per link per poll, and a socket's poll is a system call.
        for link in &mut self.links {
            if link.inner.get_status() == Status::CONNECTING {
                link.inner.poll();
            }
            read_into(&mut link.outer, &mut link.to_inner, max);
            write_from(&mut link.inner, &mut link.to_inner);
        }
    }

    /// Moves the WebSocket server's bytes back to the clients and closes links either side has left; after its poll.
    pub(super) fn pump_out(&mut self) {
        if self.server.is_none() {
            return;
        }
        let max = self.max_buffered.max(0) as usize;
        self.links.retain_mut(|link| {
            link.inner.poll();
            let inner = link.inner.get_status();
            read_into(&mut link.inner, &mut link.to_outer, max);
            write_from(&mut link.outer, &mut link.to_outer);
            link.outer.poll();
            let live = inner != Status::NONE
                && inner != Status::ERROR
                && link.outer.get_status() == Status::CONNECTED;
            if !live {
                link.close();
            }
            live
        });
    }

    /// Moves what the WebSocket server has written since the last pump back to the clients. Its sends do not wait for
    /// the poll, so without this a packet arrives a frame late.
    pub(super) fn flush(&mut self) {
        let max = self.max_buffered.max(0) as usize;
        for link in &mut self.links {
            read_into(&mut link.inner, &mut link.to_outer, max);
            write_from(&mut link.outer, &mut link.to_outer);
        }
    }

    pub(super) fn remote(&self, inner_port: i32) -> Option<(GString, i32)> {
        self.links
            .iter()
            .find(|l| l.inner_port == inner_port)
            .map(|l| (l.ip.clone(), l.port))
    }

    pub(super) fn close(&mut self) {
        for mut entry in self.waiting.drain(..) {
            entry.outer.disconnect_from_host();
        }
        for mut link in self.links.drain(..) {
            link.close();
        }
        if let Some(mut server) = self.server.take() {
            server.stop();
        }
    }

    pub(super) fn describe(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("port", self.public_port);
        out.set("inner_port", self.inner_port);
        out.set("links", self.links.len() as i64);
        out.set("waiting", self.waiting.len() as i64);
        out.set("relayed", self.relayed);
        out.set("refused", self.refused);
        out.set("refused_tls", self.refused_tls);
        out.set("refused_http", self.refused_http);
        out.set("timed_out", self.timed_out);
        out.set("over_limit", self.over_limit);
        out
    }

    fn accept(&mut self) {
        let Some(mut server) = self.server.clone() else {
            return;
        };
        while server.is_connection_available() {
            let Some(mut outer) = server.take_connection() else {
                return;
            };
            if (self.waiting.len() + self.links.len()) as i64 >= self.max_links {
                self.over_limit += 1;
                outer.disconnect_from_host();
                continue;
            }
            self.waiting.push(Waiting {
                outer,
                since: Time::singleton().get_ticks_msec(),
                held: Vec::new(),
            });
        }
    }

    fn screen(&mut self) {
        if self.waiting.is_empty() {
            return;
        }
        let now = Time::singleton().get_ticks_msec();
        let limit = (self.first_byte_timeout_sec * 1000.0) as u64;
        for mut entry in std::mem::take(&mut self.waiting) {
            entry.outer.poll();
            if entry.outer.get_status() != Status::CONNECTED {
                continue;
            }
            // Judged only when bytes arrived: a silent connection has nothing new to parse.
            if entry.outer.get_available_bytes() > 0 {
                let room = (MAX_HEADER_BYTES + 1).saturating_sub(entry.held.len());
                match read(&mut entry.outer, room) {
                    Ok(data) if !data.is_empty() => entry.held.extend_from_slice(data.as_slice()),
                    _ => {
                        entry.outer.disconnect_from_host();
                        continue;
                    }
                }
                let verdict = judge(&entry.held);
                if verdict != Verdict::Wait {
                    self.settle(entry, verdict);
                    continue;
                }
            }
            if now.saturating_sub(entry.since) <= limit {
                self.waiting.push(entry);
                continue;
            }
            self.timed_out += 1;
            if !entry.held.is_empty() {
                // Closed here rather than left for the engine's own handshake timeout to report.
                let mut fields = from(&entry.outer);
                fields.set("bytes", entry.held.len() as i64);
                self.note("closed a truncated request header", &fields);
            }
            entry.outer.disconnect_from_host();
        }
    }

    fn settle(&mut self, entry: Waiting, verdict: Verdict) {
        match verdict {
            Verdict::Wait => {}
            Verdict::NotHttp => self.refuse(entry),
            Verdict::TooLarge => self.refuse_http(entry, "431 Request Header Fields Too Large"),
            Verdict::NotWebSocket => self.refuse_http(entry, "426 Upgrade Required"),
            Verdict::WebSocket(head) => self.open_link(entry, &head),
        }
    }

    fn refuse(&mut self, mut entry: Waiting) {
        let first = entry.held.first().copied().unwrap_or_default();
        let tls = first == TLS_HANDSHAKE;
        self.refused += 1;
        self.refused_tls += i64::from(tls);
        let mut fields = from(&entry.outer);
        fields.set("first_byte", i64::from(first));
        fields.set("tls", tls);
        self.note(
            "closed a connection that is not a WebSocket handshake",
            &fields,
        );
        entry.outer.disconnect_from_host();
    }

    fn refuse_http(&mut self, mut entry: Waiting, status: &str) {
        self.refused += 1;
        self.refused_http += 1;
        let mut fields = from(&entry.outer);
        fields.set("request", first_line(&entry.held).as_str());
        self.note(
            "closed a plain HTTP request that is not a WebSocket upgrade",
            &fields,
        );
        // Unread request bytes would make the close a reset that discards the reply below.
        let rest = entry.outer.get_available_bytes();
        if rest > 0 {
            entry.outer.get_partial_data(rest);
        }
        let reply = format!(
            "HTTP/1.1 {status}\r\nUpgrade: websocket\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
        );
        entry
            .outer
            .put_data(&PackedByteArray::from(reply.as_bytes()));
        entry.outer.disconnect_from_host();
    }

    fn open_link(&mut self, mut entry: Waiting, head: &str) {
        let mut inner = StreamPeerTcp::new_gd();
        let err = inner.connect_to_host(LOOPBACK, self.inner_port);
        if err != Error::OK {
            let mut fields = VarDictionary::new();
            fields.set("inner_port", self.inner_port);
            fields.set("error", &error_string(i64::from(err.ord())));
            tell(
                &self.warn,
                CHANNEL,
                "could not reach the WebSocket server on loopback; dropping a client",
                &fields,
            );
            entry.outer.disconnect_from_host();
            return;
        }
        let host = entry.outer.get_connected_host().to_string();
        let ip = client_address(&host, head, self.trust_proxy_address);
        self.links.push(Link {
            ip: GString::from(ip),
            port: entry.outer.get_connected_port(),
            inner_port: inner.get_local_port(),
            outer: entry.outer,
            inner,
            to_inner: entry.held,
            to_outer: Vec::new(),
        });
        self.relayed += 1;
    }

    fn note(&self, message: &str, fields: &VarDictionary) {
        tell(&self.debug, CHANNEL, message, fields);
    }
}

/// A log line's fields, starting with whom it is about.
fn from(outer: &Gd<StreamPeerTcp>) -> VarDictionary {
    let mut fields = VarDictionary::new();
    fields.set("ip", &outer.get_connected_host());
    fields
}
