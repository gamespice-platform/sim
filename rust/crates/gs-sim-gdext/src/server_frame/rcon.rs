//! A socket is polled once per frame. The transport retains incomplete packets and
//! writes only the bytes the socket accepts, preserving the reply queue across polls.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, nodes::GSSimServerFrameNode, transport::host, whole};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{RefCounted, Script, StreamPeerTcp, TcpServer, Time, WebSocketPeer};
use godot::global::Error;
use godot::prelude::*;
static RCON: Stock = Stock::new(
    "gs_rcon_server.gd",
    &[
        "_accept_from",
        "_poll_clients",
        "_poll_client",
        "_close_client",
        "_flush",
        "_consume_packets",
        "_handle_packet",
        "_send_packet",
        "_handle_text_command",
        "packet_limit_bytes",
        "_address_allowed",
        "_is_locked_out",
        "_too_many_unauthed",
        "_log_refusal",
        "response_limit_bytes",
    ],
);
static OUTBOX: Stock = Stock::new("gs_rcon_outbox.gd", &["flush", "add"]);
thread_local! {
 static OUT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server/rcon/gs_rcon_outbox.gd").ok();
}
fn ms() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}
fn limit(rcon: &Obj, key: &str, fallback: i64) -> i64 {
    obj(rcon, "server")
        .and_then(|server| obj(&server, "console"))
        .map_or(fallback, |mut console| {
            console.call("get_int", vslice![key, fallback]).to()
        })
}
fn packet_limit(rcon: &mut Obj) -> i64 {
    if RCON.own(rcon) & 512 != 0 {
        return rcon.call("packet_limit_bytes", &[]).to();
    }
    limit(rcon, "sv_rcon_max_packet_bytes", 4096)
}
fn forms(address: &GString) -> PackedStringArray {
    let host = host(address);
    let raw = host.to_string();
    let mut values = PackedStringArray::new();
    values.push(&host);
    if let Some(bare) = raw.strip_prefix("::ffff:") {
        if bare.matches('.').count() == 3 {
            values.push(bare)
        }
    } else if raw.matches('.').count() == 3 && !raw.contains(':') {
        values.push(&GString::from(&format!("::ffff:{raw}")))
    }
    values
}
fn allowed(address: &GString, allow: &PackedStringArray) -> bool {
    if allow.is_empty() {
        return true;
    }
    let forms = forms(address);
    for entry in allow.as_slice() {
        let entry = host(entry);
        if entry.is_empty() {
            continue;
        }
        let prefix = entry.to_string();
        if forms.as_slice().iter().any(|key| {
            key == &entry || (prefix.ends_with('.') && key.to_string().starts_with(&prefix))
        }) {
            return true;
        }
    }
    false
}
fn locked(rcon: &Obj, address: &GString) -> bool {
    let host = host(address);
    let mut lockouts = rcon.get("_lockouts").to::<VarDictionary>();
    let Some(at) = lockouts.get(&host) else {
        return false;
    };
    if (Time::singleton().get_unix_time_from_system() as i64) < at.to::<i64>() {
        return true;
    }
    lockouts.remove(&host);
    rcon.get("_failures").to::<VarDictionary>().remove(&host);
    false
}
fn crowded(rcon: &Obj, address: &GString) -> bool {
    let maximum = limit(rcon, "sv_rcon_max_unauthed", 8);
    maximum > 0
        && rcon
            .get("_clients")
            .to::<Array<VarDictionary>>()
            .iter_shared()
            .filter(|c| !c.at("authed").booleanize() && c.at("address").stringify() == *address)
            .count() as i64
            >= maximum
}
/// A refusal is a WARN the first time per window and address, and a count reported with the next one after that. Both
/// tables stay bounded by the addresses refused inside the window: a count goes with its limiter bucket.
fn refuse(rcon: &mut Obj, address: &GString, what: &GString) {
    let Some(mut limiter) = obj(rcon, "_refusal_log") else {
        return;
    };
    let mut quiet = rcon.get("_refusals_quiet").to::<VarDictionary>();
    if !quiet.is_empty() {
        let buckets = crate::any_dict::element(&limiter.get("_buckets"));
        for known in quiet.keys_array().iter_shared() {
            if !buckets.contains_key(&known) {
                quiet.remove(&known);
            }
        }
    }
    let missed = quiet.get(address).map_or(0, |v| v.to::<i64>());
    if !limiter.call("allow", vslice![*address]).booleanize() {
        quiet.set(address, missed + 1);
        return;
    }
    quiet.remove(address);
    let mut fields = vdict! {"from"=>address};
    if missed > 0 {
        fields.set("also_refused", missed);
    }
    rcon.call("_rcon_log", vslice!["warn", *what, fields]);
}
/// [param text] in pieces of at most [param limit] encoded bytes, never splitting a character. A limit of 0 never cuts.
fn cut(text: &str, limit: i64) -> Vec<&str> {
    if limit <= 0 || text.len() as i64 <= limit {
        return vec![text];
    }
    let mut out = Vec::new();
    let mut from = 0;
    for (at, c) in text.char_indices() {
        if at > from && (at - from + c.len_utf8()) as i64 > limit {
            out.push(&text[from..at]);
            from = at;
        }
    }
    out.push(&text[from..]);
    out
}
/// A command's output as response packets, split at line boundaries when long, by bytes inside an over-long line.
fn respond(rcon: &mut Obj, client: &VarDictionary, id: i64, body: &GString) {
    let limit = if RCON.own(rcon) & 16384 != 0 {
        rcon.call("response_limit_bytes", &[]).to::<i64>()
    } else {
        limit(rcon, "sv_rcon_max_response_bytes", 3500)
    };
    let text = body.to_string();
    if limit <= 0 || text.len() as i64 <= limit {
        send(rcon, client, id, 0, body);
        return;
    }
    let mut chunk = String::new();
    for line in text.split('\n') {
        for piece in cut(&format!("{line}\n"), limit) {
            if !chunk.is_empty() && (chunk.len() + piece.len()) as i64 > limit {
                send(rcon, client, id, 0, &GString::from(chunk.as_str()));
                chunk.clear();
            }
            chunk.push_str(piece);
        }
    }
    if !chunk.is_empty() {
        send(rcon, client, id, 0, &GString::from(chunk.as_str()));
    }
}
fn accept(rcon: &mut Obj, mut listener: Gd<TcpServer>, web: bool) {
    let hooks = RCON.own(rcon);
    let mut clients = rcon.get("_clients").to::<Array<VarDictionary>>();
    while listener.is_connection_available() {
        let Some(mut tcp) = listener.take_connection() else {
            continue;
        };
        let address = tcp.get_connected_host();
        let open = if hooks & 1024 != 0 {
            rcon.call("_address_allowed", vslice![address]).booleanize()
        } else {
            obj(rcon, "server")
                .and_then(|server| obj(&server, "config"))
                .is_some_and(|cfg| allowed(&address, &cfg.get("rcon_allowed_addresses").to()))
        };
        let mut rejection = if !open {
            "RCON connection refused: address not allowed"
        } else {
            ""
        };
        if rejection.is_empty()
            && (if hooks & 2048 != 0 {
                rcon.call("_is_locked_out", vslice![address]).booleanize()
            } else {
                locked(rcon, &address)
            })
        {
            rejection = "RCON connection refused: address locked out"
        }
        if rejection.is_empty()
            && (if hooks & 4096 != 0 {
                rcon.call("_too_many_unauthed", vslice![address])
                    .booleanize()
            } else {
                crowded(rcon, &address)
            })
        {
            rejection = "RCON connection refused: too many unauthenticated connections"
        }
        if !rejection.is_empty() {
            if hooks & 8192 != 0 {
                rcon.call("_log_refusal", vslice![address, rejection]);
            } else {
                refuse(rcon, &address, &GString::from(rejection));
            }
            tcp.disconnect_from_host();
            continue;
        }
        let mut ws = None;
        if web {
            let mut peer = WebSocketPeer::new_gd();
            let error = peer.accept_stream(&tcp);
            if error != Error::OK {
                rcon.call("_rcon_log",vslice!["warn","WebSocket upgrade failed",vdict!{"from"=>&address,"detail"=>&godot::global::error_string(i64::from(error.ord()))}]);
                tcp.disconnect_from_host();
                continue;
            }
            ws = Some(peer)
        }
        let Some(out) = OUT.with(|script| {
            script
                .as_ref()?
                .clone()
                .call("new", &[])
                .try_to::<Obj>()
                .ok()
        }) else {
            tcp.disconnect_from_host();
            continue;
        };
        let id = whole(rcon, "_next_client_id");
        clients.push(&vdict!{"id"=>id,"tcp"=>&tcp,"ws"=>&ws.to_variant(),"is_websocket"=>web,"authed"=>false,"address"=>&address,"buffer"=>&PackedByteArray::new(),"out"=>&out,"connected_at"=>ms()});
        rcon.set("_next_client_id", &(id + 1).to_variant());
        rcon.call(
            "_rcon_log",
            vslice![
                "debug",
                "RCON client connected",
                vdict! {"from"=>&address,"websocket"=>web}
            ],
        );
    }
}
fn add(out: &mut Obj, packet: PackedByteArray) {
    if OUTBOX.own(out) & 2 != 0 {
        out.call("add", vslice![packet]);
        return;
    }
    let mut pending = out.get("_pending").to::<PackedByteArray>();
    pending.extend_array(&packet);
    out.set("_pending", &pending.to_variant());
}
fn write(out: &mut Obj, tcp: &mut Gd<StreamPeerTcp>, limit: i64, address: &GString) -> bool {
    if OUTBOX.own(out) & 1 != 0 {
        return out
            .call("flush", vslice![*tcp, limit, *address])
            .booleanize();
    }
    let bytes = out.get("_pending").to::<PackedByteArray>();
    if bytes.is_empty() {
        return true;
    }
    let sent = tcp.put_partial_data(&bytes);
    if sent.at(0).try_to::<Error>().ok() != Some(Error::OK) {
        return false;
    }
    let tail = bytes.subarray(sent.at(1).to::<i64>().max(0) as usize..);
    out.set("_pending", &tail.to_variant());
    if limit > 0 && tail.len() as i64 > limit {
        out.call("_log_overflow", vslice![*address, limit]);
        return false;
    }
    true
}
fn flush(rcon: &mut Obj, client: &VarDictionary, tcp: &mut Gd<StreamPeerTcp>) -> bool {
    if RCON.own(rcon) & 16 != 0 {
        return rcon.call("_flush", vslice![*client]).booleanize();
    }
    let Some(mut out) = client.get("out").and_then(|v| v.try_to::<Obj>().ok()) else {
        return false;
    };
    let max = if client.at("authed").booleanize() {
        limit(rcon, "sv_rcon_max_pending_bytes", 4194304)
    } else {
        4096
    };
    write(&mut out, tcp, max, &client.at("address").stringify())
}
fn send(rcon: &mut Obj, client: &VarDictionary, id: i64, kind: i64, body: &GString) {
    if RCON.own(rcon) & 128 != 0 {
        rcon.call("_send_packet", vslice![*client, id, kind, *body]);
        return;
    }
    if client.at("is_websocket").booleanize()
        && let Ok(mut ws) = client.at("ws").try_to::<Gd<WebSocketPeer>>()
    {
        if kind != 2 && ws.get_ready_state().ord() == 1 {
            ws.send_text(body);
        }
        return;
    }
    let Ok(mut out) = client.at("out").try_to::<Obj>() else {
        return;
    };
    let text = body.to_string();
    let mut bytes = Vec::with_capacity(text.len() + 14);
    bytes.extend_from_slice(&(text.len() as i32 + 10).to_le_bytes());
    bytes.extend_from_slice(&(id as i32).to_le_bytes());
    bytes.extend_from_slice(&(kind as i32).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
    bytes.extend_from_slice(&[0, 0]);
    add(&mut out, PackedByteArray::from(bytes.as_slice()));
}
fn packet(rcon: &mut Obj, client: &VarDictionary, id: i64, kind: i64, body: &GString) {
    if RCON.own(rcon) & 64 != 0 {
        rcon.call("_handle_packet", vslice![*client, id, kind, *body]);
        return;
    }
    match kind {
        3 => {
            rcon.call("_handle_auth", vslice![*client, id, *body]);
        }
        2 if client.at("authed").booleanize() => {
            rcon.call("_execute", vslice![*client, id, *body]);
        }
        2 => send(rcon, client, -1, 2, &GString::new()),
        _ => {
            rcon.call(
                "_rcon_log",
                vslice![
                    "debug",
                    "ignoring an unknown RCON packet type",
                    vdict! {"from"=>&client.at("address"),"type"=>kind}
                ],
            );
        }
    }
}
fn text(rcon: &mut Obj, client: &VarDictionary, body: &GString) {
    if RCON.own(rcon) & 256 != 0 {
        rcon.call("_handle_text_command", vslice![*client, *body]);
        return;
    }
    let body = GString::from(body.to_string().trim());
    if client.at("authed").booleanize() {
        rcon.call("_execute", vslice![*client, 1i64, body]);
        return;
    }
    rcon.call("_handle_auth", vslice![*client, 1i64, body]);
    let reply = GString::from(if client.at("authed").booleanize() {
        "Authenticated.\n"
    } else {
        "Authentication failed.\n"
    });
    send(rcon, client, 1, 0, &reply);
}
fn consume(rcon: &mut Obj, client: &VarDictionary, buffer: PackedByteArray) -> PackedByteArray {
    if RCON.own(rcon) & 32 != 0 {
        return rcon.call("_consume_packets", vslice![*client, buffer]).to();
    }
    let bytes = buffer.as_slice();
    let mut offset = 0;
    while bytes.len() - offset >= 4 {
        let at = |start: usize| {
            i32::from_le_bytes(
                bytes[offset + start..offset + start + 4]
                    .try_into()
                    .unwrap(),
            ) as i64
        };
        let size = at(0);
        let max = packet_limit(rcon);
        if size < 10 || (max > 0 && size > max) {
            rcon.call(
                "_rcon_log",
                vslice![
                    "warn",
                    GString::from(&format!(
                        "malformed RCON packet size (sv_rcon_max_packet_bytes {max})"
                    )),
                    vdict! {"from"=>&client.at("address"),"size"=>size}
                ],
            );
            return PackedByteArray::new();
        }
        let end = offset + size as usize + 4;
        if end > bytes.len() {
            break;
        }
        let body = PackedByteArray::from(&bytes[offset + 12..end - 2]).get_string_from_utf8();
        packet(rcon, client, at(4), at(8), &body);
        offset = end;
    }
    if offset == 0 {
        buffer
    } else {
        buffer.subarray(offset..)
    }
}
fn too_large(rcon: &mut Obj, client: &VarDictionary, len: usize, scale: i64) -> bool {
    let cap = packet_limit(rcon).saturating_mul(scale);
    if cap <= 0 || len as i64 <= cap {
        return false;
    }
    rcon.call("_rcon_log",vslice!["warn","dropping an RCON client that sent too much data",vdict!{"from"=>&client.at("address"),"bytes"=>len as i64,"setting"=>"sv_rcon_max_packet_bytes","limit"=>cap}]);
    true
}
fn poll(rcon: &mut Obj, mut client: VarDictionary, now: i64) -> bool {
    if RCON.own(rcon) & 4 != 0 {
        return rcon.call("_poll_client", vslice![client]).booleanize();
    }
    if !client.at("authed").booleanize() && now - client.at("connected_at").to::<i64>() > 30000 {
        rcon.call(
            "_rcon_log",
            vslice![
                "debug",
                "dropping an RCON client that never authenticated",
                vdict! {"from"=>&client.at("address")}
            ],
        );
        return false;
    }
    if client.at("is_websocket").booleanize() {
        let Ok(mut ws) = client.at("ws").try_to::<Gd<WebSocketPeer>>() else {
            return false;
        };
        ws.poll();
        match ws.get_ready_state().ord() {
            3 => return false,
            1 => {}
            _ => return true,
        }
        while ws.get_available_packet_count() > 0 {
            let packet = ws.get_packet();
            if too_large(rcon, &client, packet.len(), 1) {
                return false;
            }
            text(rcon, &client, &packet.get_string_from_utf8());
        }
        return true;
    }
    let Ok(mut tcp) = client.at("tcp").try_to::<Gd<StreamPeerTcp>>() else {
        return false;
    };
    tcp.poll();
    match tcp.get_status().ord() {
        0 | 3 => return false,
        2 => {}
        _ => return true,
    }
    if !flush(rcon, &client, &mut tcp) {
        return false;
    }
    let available = tcp.get_available_bytes();
    if available <= 0 {
        return true;
    }
    let bytes = tcp.get_data(available);
    if bytes.at(0).try_to::<Error>().ok() != Some(Error::OK) {
        return false;
    }
    let mut buffer = client.at("buffer").to::<PackedByteArray>();
    buffer.extend_array(&bytes.at(1).to());
    if too_large(rcon, &client, buffer.len(), 4) {
        return false;
    }
    let tail = consume(rcon, &client, buffer);
    client.set("buffer", &tail);
    flush(rcon, &client, &mut tcp)
}
fn close(rcon: &mut Obj, client: &VarDictionary) {
    if client.at("ws").is_nil()
        && let Ok(mut tcp) = client.at("tcp").try_to::<Gd<StreamPeerTcp>>()
    {
        flush(rcon, client, &mut tcp); // the last reply still goes out
    }
    if let Ok(mut ws) = client.at("ws").try_to::<Gd<WebSocketPeer>>() {
        ws.close();
    }
    if let Ok(mut tcp) = client.at("tcp").try_to::<Gd<StreamPeerTcp>>() {
        tcp.disconnect_from_host();
    }
}
fn clients(rcon: &mut Obj) {
    let list = rcon.get("_clients").to::<Array<VarDictionary>>();
    if list.is_empty() {
        return;
    }
    let now = ms();
    let mut open = Array::<VarDictionary>::new();
    let hooks = RCON.own(rcon);
    for client in list.iter_shared() {
        if poll(rcon, client.clone(), now) {
            open.push(&client)
        } else if hooks & 8 != 0 {
            rcon.call("_close_client", vslice![client]);
        } else {
            close(rcon, &client)
        }
    }
    rcon.set("_clients", &open.to_variant());
}
pub(super) fn frame(rcon: &mut Obj) {
    let hooks = RCON.own(rcon);
    for (key, web) in [("_tcp", false), ("_ws", true)] {
        if let Some(listener) = obj(rcon, key).and_then(|peer| peer.try_cast::<TcpServer>().ok())
            && listener.is_connection_available()
        {
            if hooks & 1 != 0 {
                rcon.call("_accept_from", vslice![listener, web]);
            } else {
                accept(rcon, listener, web)
            }
        }
    }
    if hooks & 2 != 0 {
        rcon.call("_poll_clients", &[]);
    } else {
        clients(rcon)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimRconOutbox {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimRconOutbox {
    #[func(gd_self)]
    fn add(this: Gd<Self>, packet: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "add");
        add(&mut this.upcast(), packet)
    }
    #[func(gd_self)]
    fn flush(this: Gd<Self>, mut tcp: Gd<StreamPeerTcp>, limit: i64, address: GString) -> bool {
        let _entered = crate::stock::entered(&this, "flush");
        write(&mut this.upcast(), &mut tcp, limit, &address)
    }
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn _accept_from(this: Gd<Self>, listener: Option<Gd<TcpServer>>, websocket: bool) {
        if let Some(listener) = listener {
            accept(&mut this.upcast(), listener, websocket)
        }
    }
    #[func(gd_self)]
    fn _poll_clients(this: Gd<Self>) {
        clients(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _poll_client(this: Gd<Self>, client: VarDictionary) -> bool {
        let _entered = crate::stock::entered(&this, "_poll_client");
        poll(&mut this.upcast(), client, ms())
    }
    #[func(gd_self)]
    fn _close_client(this: Gd<Self>, client: VarDictionary) {
        close(&mut this.upcast(), &client)
    }
    #[func(gd_self)]
    fn _flush(this: Gd<Self>, client: VarDictionary) -> bool {
        let _entered = crate::stock::entered(&this, "_flush");
        let Ok(mut tcp) = client.at("tcp").try_to::<Gd<StreamPeerTcp>>() else {
            return false;
        };
        flush(&mut this.upcast(), &client, &mut tcp)
    }
    #[func(gd_self)]
    fn _consume_packets(
        this: Gd<Self>,
        client: VarDictionary,
        buffer: PackedByteArray,
    ) -> PackedByteArray {
        let _entered = crate::stock::entered(&this, "_consume_packets");
        consume(&mut this.upcast(), &client, buffer)
    }
    #[func(gd_self)]
    fn _handle_packet(
        this: Gd<Self>,
        client: VarDictionary,
        packet_id: i64,
        packet_type: i64,
        body: GString,
    ) {
        let _entered = crate::stock::entered(&this, "_handle_packet");
        packet(&mut this.upcast(), &client, packet_id, packet_type, &body)
    }
    #[func(gd_self)]
    fn _handle_text_command(this: Gd<Self>, client: VarDictionary, body: GString) {
        let _entered = crate::stock::entered(&this, "_handle_text_command");
        text(&mut this.upcast(), &client, &body)
    }
    #[func(gd_self)]
    fn _send_packet(
        this: Gd<Self>,
        client: VarDictionary,
        packet_id: i64,
        packet_type: i64,
        body: GString,
    ) {
        let _entered = crate::stock::entered(&this, "_send_packet");
        send(&mut this.upcast(), &client, packet_id, packet_type, &body)
    }
    #[func(gd_self)]
    fn _send_response(this: Gd<Self>, client: VarDictionary, packet_id: i64, text: GString) {
        respond(&mut this.upcast(), &client, packet_id, &text)
    }
    #[func(gd_self)]
    fn _log_refusal(this: Gd<Self>, address: GString, what: GString) {
        refuse(&mut this.upcast(), &address, &what)
    }
    #[func]
    fn _cut_to_bytes(text: GString, limit: i64) -> PackedStringArray {
        let text = text.to_string();
        cut(&text, limit)
            .into_iter()
            .map(GString::from)
            .collect::<PackedStringArray>()
    }
    #[func(gd_self)]
    fn packet_limit_bytes(this: Gd<Self>) -> i64 {
        limit(&this.upcast(), "sv_rcon_max_packet_bytes", 4096)
    }
    #[func(gd_self)]
    fn response_limit_bytes(this: Gd<Self>) -> i64 {
        limit(&this.upcast(), "sv_rcon_max_response_bytes", 3500)
    }
    #[func(gd_self)]
    fn _address_allowed(this: Gd<Self>, address: GString) -> bool {
        obj(&this.upcast(), "server")
            .and_then(|server| obj(&server, "config"))
            .is_some_and(|cfg| allowed(&address, &cfg.get("rcon_allowed_addresses").to()))
    }
    #[func]
    fn address_matches(address: GString, allow: PackedStringArray) -> bool {
        allowed(&address, &allow)
    }
    #[func]
    fn _address_forms(address: GString) -> PackedStringArray {
        forms(&address)
    }
    #[func(gd_self)]
    fn _is_locked_out(this: Gd<Self>, address: GString) -> bool {
        locked(&this.upcast(), &address)
    }
    #[func(gd_self)]
    fn _too_many_unauthed(this: Gd<Self>, address: GString) -> bool {
        crowded(&this.upcast(), &address)
    }
}
