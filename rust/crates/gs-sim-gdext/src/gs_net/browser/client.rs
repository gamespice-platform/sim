//! Pollable UDP and WebSocket clients. A lookup, a packet and a timeout
//! each advance only the client that owns the socket.
use super::{Obj, Stock, a2s, dqp, fail, flag, now, obj, success, target, udp, whole};
use godot::{
    builtin::AnyArray,
    classes::{ClassDb, Ip, Json, PacketPeerUdp, WebSocketPeer},
    global::Error,
    prelude::*,
};
use std::net::IpAddr;
static DQP: Stock = Stock::new(
    "gs_browser_dqp_client.gd",
    &[
        "begin",
        "poll",
        "close",
        "_open",
        "_handle",
        "_send_challenge_request",
        "_send_query",
        "_handle_result",
        "_finish",
    ],
);
static A2S: Stock = Stock::new(
    "gs_browser_a2s_client.gd",
    &[
        "begin",
        "poll",
        "close",
        "_open",
        "_handle",
        "_send_info",
        "_send_players",
        "_handle_split",
        "_finish",
        "_handle_single",
    ],
);
static WS: Stock = Stock::new(
    "gs_browser_ws_client.gd",
    &["begin", "poll", "close", "url", "_send", "_finish"],
);
static BASE: Stock = Stock::new(
    "gs_browser_query.gd",
    &["lookup_begin", "lookup_poll", "lookup_cancel", "finish"],
);
#[derive(Clone, Copy, PartialEq)]
enum Protocol {
    Dqp,
    A2s,
    Web,
}
fn stock(client: &Obj) -> Option<(Protocol, u32)> {
    for (kind, stock) in [
        (Protocol::Dqp, &DQP),
        (Protocol::A2s, &A2S),
        (Protocol::Web, &WS),
    ] {
        if stock.extends(client) {
            return Some((kind, stock.own(client)));
        }
    }
    None
}
fn set(client: &mut Obj, key: &str, value: i64) {
    client.set(key, &value.to_variant());
}
fn deadline(client: &mut Obj, state: i64) {
    let sent = now();
    set(client, "state", state);
    set(client, "_sent_at", sent);
    set(client, "_deadline", sent + whole(client, "timeout_ms"));
}
fn address(client: &Obj) -> GString {
    obj(client, "target").map_or_else(GString::new, |t| t.get("address").stringify())
}
fn key(client: &Obj) -> GString {
    obj(client, "target").map_or_else(GString::new, |t| target::key(&t))
}
fn lookup_cancel(client: &mut Obj) {
    if BASE.own(client) & 4 != 0 {
        client.call("lookup_cancel", &[]);
        return;
    }
    let id = whole(client, "_lookup_id");
    if id < 0 {
        return;
    }
    Ip::singleton().call("erase_resolve_item", vslice![id]);
    set(client, "_lookup_id", -1);
}
fn lookup_begin(client: &mut Obj) -> Option<Obj> {
    if BASE.own(client) & 1 != 0 {
        return client.call("lookup_begin", &[]).try_to().ok();
    }
    let address = address(client).to_string();
    let host = address.strip_prefix('[').unwrap_or(&address);
    let host = host.strip_suffix(']').unwrap_or(host);
    if host.parse::<IpAddr>().is_ok()
        || host
            .split_once('%')
            .is_some_and(|(ip, _)| ip.parse::<IpAddr>().is_ok())
    {
        return success(host.to_variant());
    }
    let id = Ip::singleton()
        .call("resolve_hostname_queue_item", vslice![host, 3i64])
        .to::<i64>();
    if id < 0 {
        return fail("network", "Could not start a name lookup.", host);
    }
    set(client, "_lookup_id", id);
    set(
        client,
        "_lookup_deadline",
        now() + whole(client, "timeout_ms"),
    );
    success("".to_variant())
}
fn lookup_poll(client: &mut Obj, now: i64) -> Option<Obj> {
    if BASE.own(client) & 2 != 0 {
        return client.call("lookup_poll", vslice![now]).try_to().ok();
    }
    let id = whole(client, "_lookup_id");
    if id < 0 {
        return fail("state", "No name lookup is running.", "");
    }
    let mut ip = Ip::singleton();
    let status = ip.call("get_resolve_item_status", vslice![id]).to::<i64>();
    if status == 1 && now < whole(client, "_lookup_deadline") {
        return success("".to_variant());
    }
    let addresses = if status == 2 {
        ip.call("get_resolve_item_addresses", vslice![id])
            .to::<PackedStringArray>()
    } else {
        PackedStringArray::new()
    };
    lookup_cancel(client);
    let name = address(client).to_string();
    if status == 1 {
        return fail("timeout", "The name lookup took too long.", &name);
    }
    if status != 2 {
        return fail("network", "That name does not resolve.", &name);
    }
    let values = addresses.as_slice();
    let Some(value) = values
        .iter()
        .find(|v| v.to_string().parse::<std::net::Ipv4Addr>().is_ok())
        .or_else(|| values.first())
    else {
        return fail("network", "That name has no address.", &name);
    };
    success(value.to_variant())
}
pub(super) fn close(client: &mut Obj) {
    let Some((kind, hooks)) = stock(client) else {
        lookup_cancel(client);
        return;
    };
    if hooks & 4 != 0 {
        client.call("close", &[]);
        return;
    }
    if kind == Protocol::Web {
        if let Some(mut ws) = obj(client, "_peer").and_then(|p| p.try_cast::<WebSocketPeer>().ok())
        {
            ws.close();
            client.set("_peer", &Variant::nil());
        }
    } else {
        lookup_cancel(client);
        if let Some(mut udp) = socket(client) {
            udp.close();
            client.set("_socket", &Variant::nil());
        }
    }
}
fn finish(client: &mut Obj, res: Option<Obj>) -> Option<Obj> {
    let res = res?;
    if BASE.own(client) & 8 != 0 {
        return client.call("finish", vslice![res]).try_to().ok();
    }
    client.set("result", &res.to_variant());
    close(client);
    if !flag(&res, "ok")
        && let Some(mut log) = obj(client, "_log_type")
    {
        let name = match stock(client).map(|v| v.0) {
            Some(Protocol::Dqp) => "dqp",
            Some(Protocol::A2s) => "a2s",
            Some(Protocol::Web) => "dqp-ws",
            None => "query",
        };
        let fields = vdict! {"protocol"=>name,"address"=>&address(client),"port"=>obj(client,"target").map_or(0,|t|target::port(&t)),"error"=>&res.get("error").stringify()};
        if matches!(
            super::code(&res).to_string().as_str(),
            "unsupported" | "invalid"
        ) {
            log.call(
                "warn",
                vslice!["browser", "a server query could not be made at all", fields],
            );
        } else {
            log.call(
                "debug",
                vslice!["browser", "a server query did not come back", fields],
            );
        }
    }
    Some(res)
}
fn done(client: &mut Obj, res: Option<Obj>) -> Option<Obj> {
    if let Some((kind, hooks)) = stock(client) {
        let hook = if kind == Protocol::Web { 32 } else { 256 };
        if hooks & hook != 0 {
            return client.call("_finish", vslice![res]).try_to().ok();
        }
    }
    set(client, "state", 3);
    finish(client, res)
}
fn socket(client: &Obj) -> Option<Gd<PacketPeerUdp>> {
    obj(client, "_socket")?.try_cast().ok()
}
fn request(client: &Obj) -> VarDictionary {
    let fields = client.get("sections").to::<PackedStringArray>();
    let mut body =
        vdict! {"sections"=>&fields.as_slice().iter().cloned().collect::<Array<GString>>()};
    let rev = whole(client, "if_rev");
    if rev > 0 {
        body.set("if_rev", rev);
    }
    body
}
fn send(client: &mut Obj, kind: Protocol, second: bool) {
    let hooks = stock(client).map_or(0, |v| v.1);
    let method = match (kind, second) {
        (Protocol::Dqp, false) => "_send_challenge_request",
        (Protocol::Dqp, true) => "_send_query",
        (Protocol::A2s, false) => "_send_info",
        (Protocol::A2s, true) => "_send_players",
        _ => return,
    };
    let hook = if second { 64 } else { 32 };
    if hooks & hook != 0 {
        client.call(method, &[]);
        return;
    }
    let Some(mut udp) = socket(client) else {
        return;
    };
    deadline(client, if second { 2 } else { 1 });
    let challenge = whole(client, "_challenge");
    let packet = if kind == Protocol::A2s {
        a2s::request(if second { 0x55 } else { 0x54 }, challenge)
    } else {
        let txn = whole(client, "_txn");
        if second {
            client.get("_fragments").call("clear", &[]);
            set(client, "_response_id", -1);
            dqp::request(1, txn, challenge, &request(client), true)
        } else {
            dqp::request(2, txn, 0, &VarDictionary::new(), true)
        }
    };
    udp.put_packet(&packet);
}
fn retries(client: &mut Obj) {
    set(client, "_attempts_left", whole(client, "retries").max(0));
}
fn open(client: &mut Obj, kind: Protocol, ip: GString) -> Option<Obj> {
    if stock(client).is_some_and(|v| v.1 & 8 != 0) {
        return client.call("_open", vslice![ip]).try_to().ok();
    }
    let target = obj(client, "target")?;
    let mut socket = PacketPeerUdp::new_gd();
    client.set("_socket", &socket.to_variant());
    let status = socket.connect_to_host(&ip, target::port(&target) as i32);
    if status != Error::OK {
        return done(
            client,
            fail(
                "network",
                &format!("could not open a socket to {}", key(client)),
                &format!("{status:?}"),
            ),
        );
    }
    if kind == Protocol::Dqp {
        set(
            client,
            "_txn",
            i64::from(godot::global::randi() & 0x7fff_ffff),
        );
    }
    retries(client);
    send(client, kind, false);
    success(client.to_variant())
}
fn page_url(raw: GString, secure: bool) -> GString {
    let address = raw.to_string();
    if !secure || !address.starts_with("ws://") {
        return raw;
    }
    let rest = &address[5..];
    let authority = rest.split('/').next().unwrap_or_default();
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |v| v.0)
        .trim_start_matches('[')
        .trim_end_matches(']');
    if matches!(host, "localhost" | "::1" | "0.0.0.0") || host.starts_with("127.") {
        return GString::new();
    }
    GString::from(format!("wss://{rest}").as_str())
}
fn url(client: &Obj) -> GString {
    if WS.own(client) & 8 != 0 {
        return client.clone().call("url", &[]).to();
    }
    let Some(target) = obj(client, "target") else {
        return GString::new();
    };
    let raw = target.get("websocket_url").stringify();
    let raw = if raw.is_empty() {
        GString::from(format!("ws://{}:{}", address(client), target::port(&target)).as_str())
    } else {
        raw
    };
    page_url(raw, target::location("protocol") == "https:")
}
fn web_begin(client: &mut Obj) -> Option<Obj> {
    if !ClassDb::singleton().class_exists("WebSocketMultiplayerPeer") {
        return done(
            client,
            fail("unsupported", "This platform has no WebSocket.", ""),
        );
    }
    let url = url(client);
    if url.is_empty() {
        return done(
            client,
            fail(
                "invalid",
                "No address to query (or loopback on an HTTPS page).",
                "",
            ),
        );
    }
    let mut peer = WebSocketPeer::new_gd();
    client.set("_peer", &peer.to_variant());
    let status = peer.connect_to_url(&url);
    if status != Error::OK {
        return done(
            client,
            fail(
                "network",
                &format!("could not open {url}"),
                &format!("{status:?}"),
            ),
        );
    }
    deadline(client, 1);
    success(client.to_variant())
}
pub(super) fn begin(client: &mut Obj) -> Option<Obj> {
    let Some((kind, hooks)) = stock(client) else {
        return fail("unsupported", "This query does not know how to start.", "");
    };
    if hooks & 1 != 0 {
        return client.call("begin", &[]).try_to().ok();
    }
    if kind == Protocol::Web {
        return web_begin(client);
    }
    if !udp() {
        let message = if kind == Protocol::Dqp {
            "This platform has no UDP; query over WebSocket instead."
        } else {
            "A2S is UDP only and this platform has none. A browser build cannot speak it at any price."
        };
        return done(client, fail("unsupported", message, ""));
    }
    if address(client).is_empty() {
        return done(client, fail("invalid", "No address to query.", ""));
    }
    let result = lookup_begin(client)?;
    if !flag(&result, "ok") {
        return done(client, Some(result));
    }
    let ip = result.get("_value").stringify();
    if ip.is_empty() {
        success(client.to_variant())
    } else {
        open(client, kind, ip)
    }
}
fn ping(client: &mut Obj, now: i64) {
    set(client, "ping_ms", (now - whole(client, "_sent_at")).max(0));
}
fn web_send(client: &mut Obj, peer: &mut Gd<WebSocketPeer>) {
    if WS.own(client) & 16 != 0 {
        client.call("_send", &[]);
        return;
    }
    client.set("_sent", &true.to_variant());
    set(client, "_sent_at", now());
    peer.send_text(&Json::stringify(&request(client).to_variant()));
}
fn web_poll(client: &mut Obj, now: i64) -> bool {
    if whole(client, "state") == 0 {
        return false;
    }
    let Some(mut ws) = obj(client, "_peer").and_then(|p| p.try_cast::<WebSocketPeer>().ok()) else {
        return false;
    };
    ws.poll();
    match ws.get_ready_state().ord() {
        1 => {
            if !flag(client, "_sent") {
                web_send(client, &mut ws);
            }
            if ws.get_available_packet_count() > 0 {
                let text = ws.get_packet().get_string_from_utf8();
                let Ok(body) = crate::gs_net::query::dqp::json(&text).try_to::<VarDictionary>()
                else {
                    done(
                        client,
                        fail("parse", "The response was not a JSON object.", ""),
                    );
                    return true;
                };
                ping(client, now);
                let result = if body.contains_key("error") {
                    dqp::error(&body)
                } else {
                    success(body.to_variant())
                };
                done(client, result);
                return true;
            }
        }
        3 => {
            done(
                client,
                fail(
                    "network",
                    "The connection closed before an answer arrived.",
                    &format!("code {}", ws.get_close_code()),
                ),
            );
            return true;
        }
        _ => {}
    }
    if now >= whole(client, "_deadline") {
        done(
            client,
            fail(
                "timeout",
                "The server did not answer.",
                &url(client).to_string(),
            ),
        );
        return true;
    }
    false
}
fn dqp_result(client: &mut Obj, packet: &VarDictionary, data: &PackedByteArray) -> bool {
    if DQP.own(client) & 128 != 0 {
        return client
            .call("_handle_result", vslice![*packet, *data])
            .booleanize();
    }
    let total = packet.at("fragment_count").to::<i64>();
    if total <= 1 {
        done(client, success(packet.at("body")));
        return true;
    }
    let id = packet.at("response_id").to::<i64>();
    let current = whole(client, "_response_id");
    if current < 0 {
        set(client, "_response_id", id);
        set(client, "_fragment_total", total);
    } else if current != id {
        return false;
    }
    let mut fragments = client.get("_fragments").to::<Array<PackedByteArray>>();
    if fragments
        .iter_shared()
        .any(|held| held.as_slice().get(16..18) == data.as_slice().get(16..18))
    {
        return false;
    }
    fragments.push(data);
    if (fragments.len() as i64) < whole(client, "_fragment_total") {
        return false;
    }
    done(client, dqp::reassemble(fragments.upcast_any_array()));
    true
}
fn dqp_packet(client: &mut Obj, data: &PackedByteArray, now: i64) -> bool {
    let Ok(packet) = dqp::parse(data) else {
        return false;
    };
    if packet.at("txn").to::<i64>() != whole(client, "_txn") {
        return false;
    }
    match packet.at("type").to::<i64>() {
        0x82 if whole(client, "state") == 1 => {
            ping(client, now);
            set(client, "_challenge", packet.at("challenge").to());
            retries(client);
            send(client, Protocol::Dqp, true);
        }
        0x83 => {
            done(client, dqp::error(&packet.at("body").to()));
            return true;
        }
        0x81 => return dqp_result(client, &packet, data),
        0x84 => {
            ping(client, now);
            done(client, success(VarDictionary::new().to_variant()));
            return true;
        }
        _ => {}
    }
    false
}
fn a2s_done(client: &mut Obj) {
    let body = vdict! {"info"=>&client.get("_info"),"players"=>&client.get("_players")};
    done(client, success(body.to_variant()));
}
fn a2s_single(client: &mut Obj, data: &PackedByteArray, now: i64) -> bool {
    if A2S.own(client) & 512 != 0 {
        return client
            .call("_handle_single", vslice![*data, now])
            .booleanize();
    }
    match a2s::kind(data) {
        0x41 => {
            set(client, "_challenge", a2s::challenge(data));
            retries(client);
            send(client, Protocol::A2s, whole(client, "state") != 1);
            false
        }
        0x49 => {
            if whole(client, "ping_ms") < 0 {
                ping(client, now);
            }
            let parsed = a2s::info(data);
            let Some(res) = parsed.as_ref().filter(|r| flag(r, "ok")) else {
                done(client, parsed);
                return true;
            };
            client.set("_info", &res.get("_value"));
            if flag(client, "want_players") {
                retries(client);
                send(client, Protocol::A2s, true);
                return false;
            }
            a2s_done(client);
            true
        }
        0x44 => {
            if let Some(rows) = a2s::players(data).filter(|v| flag(v, "ok")) {
                client.set("_players", &rows.get("_value"));
            }
            a2s_done(client);
            true
        }
        _ => false,
    }
}
fn a2s_split(client: &mut Obj, data: &PackedByteArray, now: i64) -> bool {
    if A2S.own(client) & 128 != 0 {
        return client
            .call("_handle_split", vslice![*data, now])
            .booleanize();
    }
    let Some((id, total, index)) = a2s::split(data) else {
        return false;
    };
    let current = whole(client, "_split_id");
    if current < 0 {
        set(client, "_split_id", id);
    } else if current != id {
        return false;
    }
    let mut fragments = client.get("_split").to::<Array<PackedByteArray>>();
    if fragments
        .iter_shared()
        .any(|part| a2s::split(&part).is_some_and(|v| v.2 == index))
    {
        return false;
    }
    fragments.push(data);
    if fragments.len() < total {
        return false;
    }
    let joined = a2s::join(fragments.clone().upcast_any_array());
    fragments.clear();
    set(client, "_split_id", -1);
    if let Some(res) = joined.as_ref().filter(|r| flag(r, "ok")) {
        return a2s_single(client, &res.get("_value").to(), now);
    }
    done(client, joined);
    true
}
fn handle(client: &mut Obj, kind: Protocol, data: &PackedByteArray, now: i64) -> bool {
    if stock(client).is_some_and(|v| v.1 & 16 != 0) {
        return client.call("_handle", vslice![*data, now]).booleanize();
    }
    if kind == Protocol::Dqp {
        return dqp_packet(client, data, now);
    }
    if a2s::split(data).is_some() {
        a2s_split(client, data, now)
    } else {
        a2s_single(client, data, now)
    }
}
pub(super) fn poll(client: &mut Obj, now: i64) -> bool {
    let Some((kind, hooks)) = stock(client) else {
        return client.call("poll", vslice![now]).booleanize();
    };
    if hooks & 2 != 0 {
        return client.call("poll", vslice![now]).booleanize();
    }
    if whole(client, "state") == 3 {
        return true;
    }
    if kind == Protocol::Web {
        return web_poll(client, now);
    }
    if whole(client, "_lookup_id") >= 0 {
        let Some(looked) = lookup_poll(client, now) else {
            return false;
        };
        if !flag(&looked, "ok") {
            done(client, Some(looked));
            return true;
        }
        let ip = looked.get("_value").stringify();
        if ip.is_empty() {
            return false;
        }
        open(client, kind, ip);
        return whole(client, "state") == 3;
    }
    if whole(client, "state") == 0 {
        return false;
    }
    let Some(mut udp) = socket(client) else {
        return false;
    };
    while udp.get_available_packet_count() > 0 {
        if handle(client, kind, &udp.get_packet(), now) {
            return true;
        }
    }
    if now < whole(client, "_deadline") {
        return false;
    }
    let left = whole(client, "_attempts_left");
    let second = whole(client, "state") == 2;
    if left > 0 {
        set(client, "_attempts_left", left - 1);
        send(client, kind, second);
        return false;
    }
    if kind == Protocol::A2s && second && !client.get("_info").to::<VarDictionary>().is_empty() {
        a2s_done(client);
    } else {
        done(
            client,
            fail(
                "timeout",
                "The server did not answer.",
                &key(client).to_string(),
            ),
        );
    }
    true
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBrowserQuery {}
#[godot_api]
impl GSSimBrowserQuery {
    #[func(gd_self)]
    fn begin(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "begin");
        begin(&mut this.upcast())
    }
    #[func(gd_self)]
    fn poll(this: Gd<Self>, now_ms: i64) -> bool {
        let _entered = crate::stock::entered(&this, "poll");
        let mut client = this.upcast();
        if stock(&client).is_none() {
            return true;
        }
        poll(&mut client, now_ms)
    }
    #[func(gd_self)]
    fn close(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "close");
        close(&mut this.upcast())
    }
    #[func(gd_self)]
    fn lookup_begin(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "lookup_begin");
        lookup_begin(&mut this.upcast())
    }
    #[func(gd_self)]
    fn lookup_poll(this: Gd<Self>, now_ms: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "lookup_poll");
        lookup_poll(&mut this.upcast(), now_ms)
    }
    #[func(gd_self)]
    fn lookup_pending(this: Gd<Self>) -> bool {
        whole(&this.upcast(), "_lookup_id") >= 0
    }
    #[func(gd_self)]
    fn lookup_cancel(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "lookup_cancel");
        lookup_cancel(&mut this.upcast())
    }
    #[func(gd_self)]
    fn finish(this: Gd<Self>, res: Obj) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "finish");
        finish(&mut this.upcast(), Some(res))
    }
    #[func(gd_self)]
    fn _finish(this: Gd<Self>, res: Obj) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_finish");
        done(&mut this.upcast(), Some(res))
    }
    #[func(gd_self)]
    fn _open(this: Gd<Self>, ip: GString) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_open");
        let mut client = this.upcast();
        let kind = stock(&client)?.0;
        open(&mut client, kind, ip)
    }
    #[func(gd_self)]
    fn _handle(this: Gd<Self>, data: PackedByteArray, now_ms: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_handle");
        let mut client = this.upcast();
        let Some((kind, _)) = stock(&client) else {
            return false;
        };
        handle(&mut client, kind, &data, now_ms)
    }
    #[func(gd_self)]
    fn _handle_result(this: Gd<Self>, packet: VarDictionary, data: PackedByteArray) -> bool {
        let _entered = crate::stock::entered(&this, "_handle_result");
        dqp_result(&mut this.upcast(), &packet, &data)
    }
    #[func(gd_self)]
    fn _handle_single(this: Gd<Self>, data: PackedByteArray, now_ms: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_handle_single");
        a2s_single(&mut this.upcast(), &data, now_ms)
    }
    #[func(gd_self)]
    fn _handle_split(this: Gd<Self>, data: PackedByteArray, now_ms: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_handle_split");
        a2s_split(&mut this.upcast(), &data, now_ms)
    }
    #[func(gd_self)]
    fn _send_challenge_request(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_send_challenge_request");
        send(&mut this.upcast(), Protocol::Dqp, false)
    }
    #[func(gd_self)]
    fn _send_query(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_send_query");
        send(&mut this.upcast(), Protocol::Dqp, true)
    }
    #[func(gd_self)]
    fn _send_info(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_send_info");
        send(&mut this.upcast(), Protocol::A2s, false)
    }
    #[func(gd_self)]
    fn _send_players(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_send_players");
        send(&mut this.upcast(), Protocol::A2s, true)
    }
    #[func(gd_self)]
    fn _send(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_send");
        let mut client = this.upcast();
        if let Some(mut ws) = obj(&client, "_peer").and_then(|p| p.try_cast::<WebSocketPeer>().ok())
        {
            web_send(&mut client, &mut ws);
        }
    }
    #[func(gd_self)]
    fn url(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "url");
        url(&this.upcast())
    }
    #[func]
    fn page_url(raw: GString, https_page: bool) -> GString {
        page_url(raw, https_page)
    }
    #[func]
    fn _prefer_ipv4(addresses: AnyArray) -> GString {
        let mut all = addresses.iter_shared().map(|v| v.stringify());
        let first = all.next().unwrap_or_default();
        if first.to_string().parse::<std::net::Ipv4Addr>().is_ok() {
            return first;
        }
        all.find(|ip| ip.to_string().parse::<std::net::Ipv4Addr>().is_ok())
            .unwrap_or(first)
    }
}
