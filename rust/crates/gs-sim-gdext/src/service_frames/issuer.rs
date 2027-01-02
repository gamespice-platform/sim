//! TCP connection ownership for the issuer. Only a fully received request
//! moves to the existing application dispatcher, which owns the socket thereafter.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, num, obj, whole};
use godot::classes::{StreamPeerTcp, TcpServer, Time, stream_peer_socket::Status};
use godot::global::Error;
use godot::prelude::*;

type Peer = Gd<StreamPeerTcp>;

fn reject(node: &mut Obj, peer: &Peer, status: i64, text: &str) -> bool {
    node.call("_respond", vslice![*peer, status, vdict! {"error" => text}]);
    false
}

fn header<'a>(lines: &'a str, name: &str) -> &'a str {
    lines
        .split("\r\n")
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map_or("", |(_, value)| value.trim())
}

fn request(
    node: &mut Obj,
    conn: &mut VarDictionary,
    peer: &mut Peer,
    buf: &PackedByteArray,
) -> bool {
    let data = buf.as_slice();
    let Some(end) = data.windows(4).position(|s| s == b"\r\n\r\n") else {
        return true;
    };
    let head = String::from_utf8_lossy(&data[..end]);
    let mut parts = head.split("\r\n").next().unwrap_or_default().split(' ');
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return reject(node, peer, 400, "Malformed request.");
    };
    let length = match header(&head, "content-length") {
        "" => 0,
        value => match value.parse::<i64>() {
            Ok(n) if n >= 0 => n,
            _ => return reject(node, peer, 400, "Malformed Content-Length."),
        },
    };
    let start = end + 4;
    if length > whole(node, "max_request_bytes") - start as i64 {
        return reject(node, peer, 413, "Request too large.");
    }
    if !conn.at("continued").booleanize()
        && header(&head, "expect").eq_ignore_ascii_case("100-continue")
    {
        conn.set("continued", true);
        peer.put_data(&PackedByteArray::from(
            &b"HTTP/1.1 100 Continue\r\n\r\n"[..],
        ));
    }
    if data.len() - start < length as usize {
        return true;
    }
    let lines: PackedStringArray = head.split("\r\n").map(GString::from).collect();
    let body =
        GString::from(&String::from_utf8_lossy(&data[start..start + length as usize]).into_owned());
    conn.set("dispatched", true);
    node.call(
        "_dispatch",
        vslice![
            *conn,
            GString::from(method),
            GString::from(path),
            lines,
            body
        ],
    );
    false
}

fn poll(node: &mut Obj, conn: &mut VarDictionary, peer: &mut Peer) -> bool {
    peer.poll();
    if peer.get_status() != Status::CONNECTED {
        return false;
    }
    let available = peer.get_available_bytes();
    let mut data = conn.at("buffer").to::<PackedByteArray>();
    if available > 0 {
        let chunk = peer.get_data(available);
        if chunk.at(0).try_to::<Error>().ok() != Some(Error::OK) {
            return false;
        }
        data.extend_array(&chunk.at(1).to());
        conn.set("buffer", &data);
    }
    if data.len() as i64 > whole(node, "max_request_bytes") {
        return reject(node, peer, 413, "Request too large.");
    }
    let age = Time::singleton().get_ticks_msec() as i64 - conn.at("opened_at").to::<i64>();
    if age > (num(node, "request_timeout_sec") * 1000.0) as i64 {
        if !data.is_empty() {
            reject(node, peer, 408, "Request timed out.");
        }
        return false;
    }
    request(node, conn, peer, &data)
}

fn frame(node: &mut Obj) {
    let Some(mut server) = obj(node, "_tcp").and_then(|s| s.try_cast::<TcpServer>().ok()) else {
        return;
    };
    let mut connections = node.get("_connections").to::<Array<VarDictionary>>();
    while server.is_connection_available() {
        let Some(peer) = server.take_connection() else {
            break;
        };
        // The per-address limit is a GDScript rule asked once per accepted connection.
        let crowded = connections.len() as i64 >= whole(node, "max_connections")
            || obj(node, "_addresses").is_some_and(|mut limits| {
                !limits
                    .call(
                        "has_room",
                        vslice![connections, peer.get_connected_host()],
                    )
                    .booleanize()
            });
        if crowded {
            reject(node, &peer, 503, "Too many connections.");
            continue;
        }
        connections.push(&vdict!{
            "peer" => &peer.clone(),"buffer" => &PackedByteArray::new(),"address" => &peer.get_connected_host(),
            "opened_at" => Time::singleton().get_ticks_msec() as i64,"continued" => false,"dispatched" => false
        });
    }
    static ISSUER: Stock = Stock::new("gs_auth_issuer.gd", &["_poll_connection"]);
    let mut next = Array::<VarDictionary>::new();
    for mut conn in connections.iter_shared() {
        let Ok(mut peer) = conn.at("peer").try_to::<Peer>() else {
            continue;
        };
        let open = if ISSUER.own(node) != 0 {
            node.call("_poll_connection", vslice![conn]).booleanize()
        } else {
            poll(node, &mut conn, &mut peer)
        };
        if open {
            next.push(&conn);
        } else if !conn.at("dispatched").booleanize() {
            peer.disconnect_from_host();
        }
    }
    node.set("_connections", &next.to_variant());
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAuthIssuerNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimAuthIssuerNode {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        frame(&mut node);
    }
}

#[godot_api]
impl GSSimAuthIssuerNode {
    #[func(gd_self)]
    fn _poll_connection(this: Gd<Self>, mut conn: VarDictionary) -> bool {
        let Ok(mut peer) = conn.at("peer").try_to::<Peer>() else {
            return false;
        };
        poll(&mut this.upcast(), &mut conn, &mut peer)
    }
}
