//! HTTP connection turns. The route table owns the handlers, including authentication.
use crate::stock::Stock;
use godot::classes::{
    StreamPeer, StreamPeerTcp, StreamPeerTls, TcpServer, Time, TlsOptions,
    stream_peer_socket::Status,
};
use godot::global::Error;
use godot::prelude::*;
use std::fmt::Write;
type Obj = Gd<Object>;
static HTTP: Stock = Stock::new(
    "gs_http_server.gd",
    &[
        "poll",
        "_accept",
        "_step",
        "_parse",
        "_dispatch",
        "_reject",
        "_respond",
        "_write",
        "_close",
        "_route",
        "_allowed",
    ],
);
static RESPONSE: Stock = Stock::new("gs_http_response.gd", &["to_wire"]);
static WORKBENCH: Stock = Stock::new("gs_workbench_http.gd", &["poll"]);
fn number(host: &Obj, key: &str) -> i64 {
    host.get(key).try_to().unwrap_or_default()
}
fn field(host: &Obj, key: &str) -> Option<Obj> {
    host.get(key).try_to().ok()
}
fn time() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}
fn add(host: &mut Obj, key: &str) {
    let raised = (number(host, key) + 1).to_variant();
    host.set(key, &raised);
}
fn log(host: &Obj, message: &str, fields: VarDictionary) {
    if let Some(mut log) = field(host, "_log_script") {
        log.call("debug", vslice!["http_server", message, fields]);
    }
}
fn wire(response: &Obj, head_only: bool) -> PackedByteArray {
    let code = number(response, "status");
    let reason = crate::stock::constant(response, "REASONS")
        .and_then(|value| value.try_to::<VarDictionary>().ok())
        .and_then(|table| table.get(code))
        .map_or_else(|| "Status".to_owned(), |value| value.to_string());
    let mut header = format!("HTTP/1.1 {code} {reason}\r\n");
    let mut length = false;
    let mut options = false;
    for (name, value) in response.get("headers").to::<VarDictionary>().iter_shared() {
        let name = name.to_string().replace(['\r', '\n'], "");
        if name.is_empty() {
            continue;
        }
        length |= name.eq_ignore_ascii_case("content-length");
        options |= name.eq_ignore_ascii_case("x-content-type-options");
        let value = value.to_string().replace(['\r', '\n'], "");
        let _ = write!(header, "{name}: {value}\r\n");
    }
    let body = response.get("body").to::<PackedByteArray>();
    if !length {
        let _ = write!(header, "Content-Length: {}\r\n", body.len());
    }
    header.push_str("Connection: close\r\n");
    if !options {
        header.push_str("X-Content-Type-Options: nosniff\r\n");
    }
    header.push_str("\r\n");
    let mut bytes = PackedByteArray::from(header.as_bytes());
    if !head_only {
        bytes.extend_array(&body);
    }
    bytes
}
fn respond(host: &mut Obj, conn: &mut Obj, mut res: Obj) {
    if HTTP.own(host) & 64 != 0 {
        host.call("_respond", vslice![*conn, res]);
        return;
    }
    let head = conn.get("head_only").booleanize();
    let out = if RESPONSE.extends(&res) && RESPONSE.own(&res) == 0 {
        wire(&res, head)
    } else {
        res.call("to_wire", vslice![head]).to()
    };
    conn.set("out", &out.to_variant());
    conn.set("sent", &0.to_variant());
    conn.set("writing", &true.to_variant());
    conn.set("write_started_msec", &time().to_variant());
}
fn reject(host: &mut Obj, conn: &mut Obj, status: i64, detail: &str) -> bool {
    if HTTP.own(host) & 32 != 0 {
        return host
            .call("_reject", vslice![*conn, status, detail])
            .booleanize();
    }
    add(host, "rejected");
    log(
        host,
        "rejected",
        vdict! {"status"=>status,"detail"=>detail,"from"=>&conn.get("remote")},
    );
    if let Some(mut factory) = field(host, "_response_script")
        && let Ok(res) = factory.call("error", vslice![status, detail]).try_to()
    {
        respond(host, conn, res);
    }
    true
}
fn dispatch(host: &mut Obj, conn: &mut Obj, body: PackedByteArray) {
    if HTTP.own(host) & 16 != 0 {
        host.call("_dispatch", vslice![*conn, body]);
        return;
    }
    let Some(mut factory) = field(host, "_request_script") else {
        return;
    };
    let Ok(mut req) = factory.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    let head = conn.get("head").to::<VarDictionary>();
    add(host, "requests");
    for key in ["method", "path", "query", "headers"] {
        req.set(key, &head.at(key));
    }
    req.set("body", &body.to_variant());
    req.set("remote_address", &conn.get("remote"));
    conn.set(
        "head_only",
        &(head.at("method").to_string() == "HEAD").to_variant(),
    );
    let result = if HTTP.own(host) & 512 == 0 {
        route(host, &mut req)
    } else {
        host.call("_route", vslice![req]).try_to().ok()
    };
    if let Some(res) = result {
        log(
            host,
            "request",
            vdict! {"method"=>&head.at("method"),"path"=>&head.at("path"),"status"=>&res.get("status"),"from"=>&conn.get("remote")},
        );
        respond(host, conn, res);
    }
}
fn parse(host: &mut Obj, conn: &mut Obj) {
    if HTTP.own(host) & 8 != 0 {
        host.call("_parse", vslice![*conn]);
        return;
    }
    let buffer = conn.get("buf").to::<PackedByteArray>();
    let bytes = buffer.as_slice();
    let head_limit = number(host, "max_head_bytes");
    let body_limit = number(host, "max_body_bytes");
    let line_limit = number(host, "max_request_line");
    let mut end = number(conn, "head_end");
    if end < 0 {
        let start = (number(conn, "scanned") - 3).max(0) as usize;
        conn.set("scanned", &(bytes.len() as i64).to_variant());
        let Some(at) = bytes
            .get(start..)
            .and_then(|rest| rest.windows(4).position(|part| part == b"\r\n\r\n"))
        else {
            if bytes.len() as i64 > head_limit {
                reject(host, conn, 431, "head too large");
            } else if bytes.len() as i64 > line_limit && !bytes.contains(&10) {
                reject(host, conn, 414, "request line too long");
            }
            return;
        };
        end = (start + at) as i64;
        conn.set("head_end", &end.to_variant());
        if end > head_limit {
            reject(host, conn, 431, "head too large");
            return;
        }
        let raw = &bytes[..end as usize];
        if raw
            .iter()
            .any(|b| *b > 126 || (*b < 32 && !matches!(*b, 9 | 10 | 13)))
        {
            reject(host, conn, 400, "illegal byte in head");
            return;
        }
        let parsed = parse_head(
            std::str::from_utf8(raw).unwrap_or_default(),
            line_limit,
            number(host, "max_headers"),
        );
        if !parsed.at("ok").booleanize() {
            reject(
                host,
                conn,
                parsed.at("status").to(),
                &parsed.at("detail").to_string(),
            );
            return;
        }
        let headers = parsed.at("headers").to::<VarDictionary>();
        if headers.contains_key("transfer-encoding") {
            reject(host, conn, 501, "Transfer-Encoding is not supported");
            return;
        }
        if let Some(value) = headers.get("content-length") {
            let text = value.to_string();
            if text.is_empty() || text.len() > 12 || !text.bytes().all(|b| b.is_ascii_digit()) {
                reject(host, conn, 400, "bad Content-Length");
                return;
            }
            let size = text.parse::<i64>().unwrap_or(i64::MAX);
            conn.set("need", &size.to_variant());
            if size > body_limit {
                reject(host, conn, 413, "body too large");
                return;
            }
        } else if matches!(
            parsed.at("method").to_string().as_str(),
            "POST" | "PUT" | "PATCH"
        ) {
            reject(host, conn, 411, "Content-Length required");
            return;
        }
        conn.set("head", &parsed.to_variant());
    }
    let start = end as usize + 4;
    let have = bytes.len().saturating_sub(start) as i64;
    let need = number(conn, "need");
    if have > need && need >= 0 && have > body_limit {
        reject(host, conn, 413, "body too large");
        return;
    }
    if have >= need && need >= 0 {
        dispatch(
            host,
            conn,
            PackedByteArray::from(&bytes[start..start + need as usize]),
        );
    }
}

fn send(host: &mut Obj, conn: &mut Obj, now: i64) -> bool {
    if HTTP.own(host) & 128 != 0 {
        return host.call("_write", vslice![*conn, now]).booleanize();
    }
    if (now - number(conn, "write_started_msec")) as f64 / 1000.
        > crate::game_frame::num(host, "write_timeout_sec")
    {
        return false;
    }
    let out = conn.get("out").to::<PackedByteArray>();
    let sent = number(conn, "sent").max(0) as usize;
    if sent >= out.len() {
        return false;
    }
    let Ok(mut stream) = conn.get("stream").try_to::<Gd<StreamPeer>>() else {
        return false;
    };
    let result = stream.put_partial_data(&PackedByteArray::from(&out.as_slice()[sent..]));
    if result.at(0).try_to::<Error>().ok() != Some(Error::OK) {
        return false;
    }
    let sent = sent + result.at(1).to::<i64>().max(0) as usize;
    conn.set("sent", &(sent as i64).to_variant());
    sent < out.len()
}
fn step(host: &mut Obj, conn: &mut Obj) -> bool {
    let now = time();
    let expired = (now - number(conn, "started_msec")) as f64 / 1000.
        > crate::game_frame::num(host, "read_timeout_sec");
    if let Ok(mut tls) = conn.get("tls").try_to::<Gd<StreamPeerTls>>() {
        tls.poll();
        match tls.get_status().ord() {
            1 => return !expired,
            2 => {}
            _ => return false,
        }
    } else {
        let Ok(mut tcp) = conn.get("tcp").try_to::<Gd<StreamPeerTcp>>() else {
            return false;
        };
        tcp.poll();
        if tcp.get_status() != Status::CONNECTED {
            return false;
        }
    }
    if conn.get("writing").booleanize() {
        return send(host, conn, now);
    }
    if expired {
        return reject(host, conn, 408, "request not completed in time");
    }
    let Ok(mut stream) = conn.get("stream").try_to::<Gd<StreamPeer>>() else {
        return false;
    };
    let available = stream.get_available_bytes();
    if available > 0 {
        let mut buf = conn.get("buf").to::<PackedByteArray>();
        let room =
            number(host, "max_head_bytes") + number(host, "max_body_bytes") + 4 - buf.len() as i64;
        let got = stream.get_partial_data(i64::from(available).min(room.max(1)) as i32);
        if got.at(0).try_to::<Error>().ok() != Some(Error::OK) {
            return false;
        }
        buf.extend_array(&got.at(1).to());
        conn.set("buf", &buf.to_variant());
        parse(host, conn);
    }
    !conn.get("writing").booleanize() || send(host, conn, now)
}
fn accept(host: &mut Obj, mut tcp: Gd<StreamPeerTcp>) {
    let Some(mut factory) = field(host, "_conn_script") else {
        return;
    };
    let Ok(mut conn) = factory.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    conn.set("tcp", &tcp.to_variant());
    conn.set("remote", &tcp.get_connected_host().to_variant());
    conn.set("started_msec", &time().to_variant());
    tcp.set_no_delay(true);
    if let Ok(options) = host.get("_tls_options").try_to::<Gd<TlsOptions>>() {
        let mut tls = StreamPeerTls::new_gd();
        if tls.accept_stream(&tcp, &options) != Error::OK {
            tcp.disconnect_from_host();
            return;
        }
        conn.set("tls", &tls.to_variant());
        conn.set("stream", &tls.to_variant());
    } else {
        conn.set("stream", &tcp.to_variant());
    }
    let connections = host.get("_conns");
    if connections.call("size", &[]).to::<i64>() >= number(host, "max_connections") {
        add(host, "rejected");
        if let Some(mut factory) = field(host, "_response_script")
            && let Ok(res) = factory
                .call("error", vslice![503, "too many connections"])
                .try_to()
        {
            respond(host, &mut conn, res);
        }
    }
    connections.call("append", vslice![conn]);
}
fn close(conn: &Obj) {
    if let Ok(mut tls) = conn.get("tls").try_to::<Gd<StreamPeerTls>>() {
        tls.disconnect_from_stream();
    }
    if let Ok(mut tcp) = conn.get("tcp").try_to::<Gd<StreamPeerTcp>>() {
        tcp.disconnect_from_host();
    }
}
pub(crate) fn poll(host: &mut Obj) {
    let Ok(mut server) = host.get("_server").try_to::<Gd<TcpServer>>() else {
        return;
    };
    let hooks = HTTP.own(host);
    while server.is_connection_available() {
        let Some(tcp) = server.take_connection() else {
            break;
        };
        if hooks & 2 != 0 {
            host.call("_accept", vslice![tcp]);
        } else {
            accept(host, tcp);
        }
    }
    let connections = host.get("_conns");
    let mut at = 0;
    while at < connections.call("size", &[]).to::<i64>() {
        let Some(mut conn) = connections
            .to::<godot::builtin::AnyArray>()
            .get(at as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            break;
        };
        let keep = if hooks & 4 != 0 {
            host.call("_step", vslice![conn]).booleanize()
        } else {
            step(host, &mut conn)
        };
        if keep {
            at += 1;
            continue;
        }
        if hooks & 256 != 0 {
            host.call("_close", vslice![conn]);
        } else {
            close(&conn);
        }
        connections.call("remove_at", vslice![at]);
    }
}
fn transport(host: &Obj) {
    if let Some(mut server) = field(host, "server") {
        if HTTP.extends(&server) && HTTP.own(&server) & 1 == 0 {
            poll(&mut server);
        } else {
            server.call("poll", &[]);
        }
    }
}
pub(super) fn workbench(host: &mut Obj) {
    if WORKBENCH.extends(host) && WORKBENCH.own(host) == 0 {
        transport(host);
    } else {
        host.call("poll", &[]);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimWorkbenchHttp {}
#[godot_api]
impl GSSimWorkbenchHttp {
    #[func(gd_self)]
    fn poll(this: Gd<Self>) {
        transport(&this.upcast());
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHttpResponse {}
#[godot_api]
impl GSSimHttpResponse {
    #[func(gd_self)]
    fn to_wire(this: Gd<Self>, #[opt(default = false)] head_only: bool) -> PackedByteArray {
        wire(&this.upcast(), head_only)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHttpServer {}
#[godot_api]
impl GSSimHttpServer {
    #[func(gd_self)]
    fn poll(this: Gd<Self>) {
        poll(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _accept(this: Gd<Self>, tcp: Gd<StreamPeerTcp>) {
        accept(&mut this.upcast(), tcp);
    }
    #[func(gd_self)]
    fn _step(this: Gd<Self>, mut c: Obj) -> bool {
        step(&mut this.upcast(), &mut c)
    }
    #[func(gd_self)]
    fn _parse(this: Gd<Self>, mut c: Obj) {
        let _entered = crate::stock::entered(&this, "_parse");
        parse(&mut this.upcast(), &mut c);
    }
    #[func(gd_self)]
    fn _dispatch(this: Gd<Self>, mut c: Obj, body: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "_dispatch");
        dispatch(&mut this.upcast(), &mut c, body);
    }
    #[func(gd_self)]
    fn _reject(this: Gd<Self>, mut c: Obj, status: i64, detail: GString) -> bool {
        let _entered = crate::stock::entered(&this, "_reject");
        reject(&mut this.upcast(), &mut c, status, &detail.to_string())
    }
    #[func(gd_self)]
    fn _respond(this: Gd<Self>, mut c: Obj, res: Obj) {
        let _entered = crate::stock::entered(&this, "_respond");
        respond(&mut this.upcast(), &mut c, res);
    }
    #[func(gd_self)]
    fn _write(this: Gd<Self>, mut c: Obj, now: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_write");
        send(&mut this.upcast(), &mut c, now)
    }
    #[func(gd_self)]
    fn _close(_this: Gd<Self>, c: Obj) {
        close(&c);
    }
    /// `GSHttpServer.stop`'s connections: each closed, a game's own `_close` asked, the list emptied.
    #[func(gd_self)]
    fn close_connections(this: Gd<Self>) {
        let mut host: Obj = this.upcast();
        let own = HTTP.own(&host) & 256 != 0;
        let connections = host.get("_conns");
        for conn in connections.to::<godot::builtin::AnyArray>().iter_shared() {
            if own {
                host.call("_close", &[conn]);
            } else if let Ok(conn) = conn.try_to::<Obj>() {
                close(&conn);
            }
        }
        connections.call("clear", &[]);
    }
    #[func(gd_self)]
    fn _route(this: Gd<Self>, mut req: Obj) -> Option<Obj> {
        route(&mut this.upcast(), &mut req)
    }
    #[func(gd_self)]
    fn _allowed(this: Gd<Self>, path: GString) -> PackedStringArray {
        allowed(&this.upcast(), &path.to_string())
    }
    #[func]
    fn parse_head(
        head: GString,
        #[opt(default = 2048)] p_max_line: i64,
        #[opt(default = 64)] p_max_headers: i64,
    ) -> VarDictionary {
        parse_head(&head.to_string(), p_max_line, p_max_headers)
    }
    #[func]
    fn percent_decode(s: GString) -> GString {
        GString::from(&decode(&s.to_string()))
    }
}

fn decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_owned();
    }
    let mut bytes = s.as_bytes().iter();
    let mut out = Vec::with_capacity(s.len());
    while let Some(&b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let Some((&hi, &lo)) = bytes.next().zip(bytes.next()) else {
            return String::new();
        };
        let Some((hi, lo)) = (hi as char).to_digit(16).zip((lo as char).to_digit(16)) else {
            return String::new();
        };
        let value = (hi * 16 + lo) as u8;
        if value == 0 {
            return String::new();
        }
        out.push(value);
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn token(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}
fn bad(status: i64, detail: &str) -> VarDictionary {
    vdict! {"ok"=>false,"status"=>status,"detail"=>detail}
}
fn parse_head(head: &str, max_line: i64, max_headers: i64) -> VarDictionary {
    if head
        .bytes()
        .any(|b| b > 126 || b < 32 && !matches!(b, 9 | 10 | 13))
    {
        return bad(400, "illegal character in head");
    }
    let mut lines = head.split("\r\n");
    if lines.clone().any(|line| line.contains(['\r', '\n'])) {
        return bad(400, "bare line break");
    }
    let line = lines.next().unwrap_or_default();
    if line.len() as i64 > max_line {
        return bad(414, "request line too long");
    }
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return bad(400, "malformed request line");
    };
    if method.is_empty()
        || method.len() > 16
        || !token(method)
        || method.bytes().any(|b| b.is_ascii_lowercase())
    {
        return bad(400, "bad method");
    }
    if !version.starts_with("HTTP/") {
        return bad(400, "not HTTP");
    }
    if !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return bad(505, "only HTTP/1.0 and 1.1");
    }
    if !target.starts_with('/') || target.starts_with("//") {
        return bad(400, "target must be an absolute path");
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = decode(path);
    if path.is_empty() {
        return bad(400, "bad percent-encoding in path");
    }
    if path.bytes().any(|b| b < 32 || b == 127) {
        return bad(400, "control character in path");
    }
    let mut values = VarDictionary::new();
    for pair in query
        .split('#')
        .next()
        .unwrap_or_default()
        .split('&')
        .filter(|s| !s.is_empty())
    {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(&key.replace('+', " "));
        if key.is_empty() && !pair.starts_with('=') {
            return bad(400, "bad percent-encoding in query");
        }
        values.set(key.as_str(), decode(&value.replace('+', " ")));
    }
    if lines.clone().count() as i64 > max_headers {
        return bad(431, "too many headers");
    }
    let mut headers = VarDictionary::new();
    for line in lines {
        if line.is_empty() || line.starts_with([' ', '\t']) {
            return bad(400, "empty or folded header line");
        }
        let Some((name, value)) = line.split_once(':') else {
            return bad(400, "header without a name");
        };
        if name.is_empty() {
            return bad(400, "header without a name");
        }
        if !token(name) {
            return bad(400, "bad header name");
        }
        let key = name.to_ascii_lowercase();
        let value = value.trim();
        if let Some(old) = headers.get(key.as_str()) {
            let old = old.to_string();
            if key == "content-length" {
                if old != value {
                    return bad(400, "conflicting Content-Length");
                }
            } else {
                headers.set(key.as_str(), format!("{old}, {value}"));
            }
        } else {
            headers.set(key.as_str(), value);
        }
    }
    vdict! {"ok"=>true,"method"=>method,"path"=>path,"query"=>&values,"headers"=>&headers}
}
fn prefix(path: &str, pre: &str) -> bool {
    path == pre
        || path
            .strip_prefix(pre)
            .is_some_and(|rest| rest.starts_with('/'))
}
fn allowed(host: &Obj, path: &str) -> PackedStringArray {
    let mut out = PackedStringArray::new();
    let routes = host.get("_routes").to::<VarDictionary>();
    for (key, _) in routes.iter_shared() {
        let key = key.to_string();
        if let Some((method, target)) = key.split_once(' ')
            && target == path
        {
            out.push(method);
        }
    }
    for raw in host
        .get("_prefixes")
        .to::<godot::builtin::AnyArray>()
        .iter_shared()
    {
        let row = raw.to::<VarDictionary>();
        let method = row.at("method").to::<GString>();
        if prefix(path, &row.at("prefix").to_string()) && !out.as_slice().contains(&method) {
            out.push(&method);
        }
    }
    out
}
fn route(host: &mut Obj, req: &mut Obj) -> Option<Obj> {
    let method = req.get("method").to_string();
    let method = if method == "HEAD" { "GET" } else { &method };
    let path = req.get("path").to_string();
    let routes = host.get("_routes").to::<VarDictionary>();
    let name = format!("{method} {path}");
    let mut handler = routes
        .get(name.as_str())
        .and_then(|v| v.try_to::<Callable>().ok());
    if handler.is_none() {
        let mut longest = None;
        for raw in host
            .get("_prefixes")
            .to::<godot::builtin::AnyArray>()
            .iter_shared()
        {
            let row = raw.to::<VarDictionary>();
            if row.at("method").to_string() != method {
                continue;
            }
            let pre = row.at("prefix").to_string();
            if (pre.is_empty() || prefix(&path, &pre)) && longest.is_none_or(|n| pre.len() > n) {
                longest = Some(pre.len());
                handler = row.at("handler").try_to().ok();
                req.set(
                    "rest",
                    &path[pre.len()..].trim_start_matches('/').to_variant(),
                );
            }
        }
    }
    let mut factory = field(host, "_response_script")?;
    if let Some(handler) = handler.filter(Callable::is_valid) {
        if let Ok(result) = handler.call(vslice![*req]).try_to::<Obj>()
            && RESPONSE.extends(&result)
        {
            return Some(result);
        }
        if let Some(mut log) = field(host, "_log_script") {
            log.call(
                "error",
                vslice![
                    "http_server",
                    "handler returned no response",
                    vdict! {"path"=>path}
                ],
            );
        }
        return factory.call("error", vslice![500]).try_to().ok();
    }
    let methods = if HTTP.own(host) & 1024 != 0 {
        host.call("_allowed", vslice![path])
            .to::<PackedStringArray>()
    } else {
        allowed(host, &path)
    };
    if methods.is_empty() {
        return factory.call("error", vslice![404]).try_to().ok();
    }
    let res = factory.call("error", vslice![405]).try_to::<Obj>().ok()?;
    let names = methods
        .as_slice()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    res.get("headers")
        .to::<VarDictionary>()
        .set("Allow", names.as_str());
    Some(res)
}
