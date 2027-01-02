//! The two discovery protocols use the same cache, bounded per-address admission and
//! challenge service. Their public endpoints are also the callbacks for a shared UDP port.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::classes::{Engine, Node, PacketPeerUdp, Time};
use godot::prelude::*;

mod a2s;
mod admission;
pub(super) mod dqp;
mod source;
mod web;
type Obj = Gd<Object>;
type Packets = Array<PackedByteArray>;

fn number(host: &Obj, name: &str) -> i64 {
    host.get(name).try_to().unwrap_or_default()
}
fn bump(host: &mut Obj, name: &str) -> i64 {
    let old = number(host, name);
    host.set(name, &(old + 1).to_variant());
    old
}
fn millis() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}
fn answering(host: &Obj, key: &str) -> bool {
    let Some(mut console) = obj(host, "server").and_then(|s| obj(&s, "console")) else {
        return true;
    };
    console.call("get_bool", vslice![key, true]).booleanize()
}
const MAX_PACKETS_PER_POLL: usize = 128;
fn poll(host: &mut Obj, dispatch: fn(&mut Obj, PackedByteArray, GString, i64) -> Packets) {
    let Some(mut udp) = obj(host, "_udp").and_then(|o| o.try_cast::<PacketPeerUdp>().ok()) else {
        return;
    };
    // What is left waits for the next frame, so a flood cannot hold this one.
    for _ in 0..MAX_PACKETS_PER_POLL {
        if udp.get_available_packet_count() <= 0 {
            break;
        }
        let frame = udp.get_packet();
        let address = udp.get_packet_ip();
        let port = udp.get_packet_port();
        let replies = dispatch(host, frame, address.clone(), i64::from(port));
        for reply in replies.iter_shared() {
            udp.set_dest_address(&address, port);
            udp.put_packet(&reply);
        }
    }
}
fn credits(host: &mut Obj, address: &GString) -> bool {
    let Some(mut limiter) = obj(host, "_limiter") else {
        return false;
    };
    if admission::allow(&mut limiter, normalise(address).to_variant(), 1.) {
        return true;
    }
    bump(host, "_refused");
    false
}

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimQueryServer {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimQueryServer {
    fn process(&mut self, _delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let mut host = self.to_gd().upcast::<Object>();
        poll(&mut host, dqp::handle);
        web::poll(&mut host);
    }
}
#[godot_api]
impl GSSimQueryServer {
    #[func(gd_self)]
    fn is_answering(this: Gd<Self>) -> bool {
        answering(&this.upcast(), "sv_query")
    }
    #[func(gd_self)]
    fn _claims(_this: Gd<Self>, data: PackedByteArray) -> bool {
        dqp::claims(&data) || a2s::claims(&data)
    }
    #[func(gd_self)]
    fn _poll_udp(this: Gd<Self>) {
        poll(&mut this.upcast(), dqp::handle);
    }
    #[func(gd_self)]
    fn handle_datagram(
        this: Gd<Self>,
        data: PackedByteArray,
        address: GString,
        port: i64,
    ) -> Packets {
        dqp::request(&mut this.upcast(), data, address, port)
    }
    #[func(gd_self)]
    fn _poll_websocket(this: Gd<Self>) {
        web::poll(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _poll_ws_client(this: Gd<Self>, client: VarDictionary) -> bool {
        web::step(&mut this.upcast(), client)
    }
    #[func(gd_self)]
    fn _answer_websocket(this: Gd<Self>, client: VarDictionary, text: GString) {
        web::answer(&mut this.upcast(), &client, text);
    }
    #[func]
    fn _send_websocket(client: VarDictionary, body: VarDictionary) {
        web::send(&client, body);
    }
    #[func]
    fn _close_ws_client(client: VarDictionary) {
        web::close(&client);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimA2sServer {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimA2sServer {
    fn process(&mut self, _delta: f64) {
        if !Engine::singleton().is_editor_hint() {
            poll(&mut self.to_gd().upcast(), a2s::handle);
        }
    }
}
#[godot_api]
impl GSSimA2sServer {
    #[func(gd_self)]
    fn is_answering(this: Gd<Self>) -> bool {
        answering(&this.upcast(), "sv_a2s")
    }
    #[func]
    fn looks_like_a2s(data: PackedByteArray) -> bool {
        a2s::claims(&data)
    }
    #[func(gd_self)]
    fn handle_datagram(
        this: Gd<Self>,
        data: PackedByteArray,
        address: GString,
        port: i64,
    ) -> Packets {
        let _entered = crate::stock::entered(&this, "handle_datagram");
        a2s::handle(&mut this.upcast(), data, address, port)
    }
}

pub(crate) fn normalise(raw: &GString) -> GString {
    let address = raw.to_string();
    let mut host = address.trim();
    if let Some((scheme, rest)) = host.split_once("://")
        && !scheme.is_empty()
    {
        host = rest;
    }
    if let Some((name, _)) = host.split_once('/') {
        host = name;
    }
    if host.starts_with('[') {
        if let Some((name, _)) = host[1..].split_once(']') {
            host = name;
        }
    } else if host.matches(':').count() == 1
        && let Some((name, _)) = host.split_once(':')
    {
        host = name;
    }
    if host.is_empty() {
        raw.clone()
    } else {
        GString::from(host)
    }
}

/// None is an extension handler. Some(None) is a stock protocol that declined the packet.
pub(crate) fn shared(
    claim: &Callable,
    handle: &Callable,
    data: &PackedByteArray,
    ip: &GString,
    port: i64,
) -> Option<Option<Packets>> {
    static DQP: Stock = Stock::new("gs_query_server.gd", &["_claims"]);
    static A2S: Stock = Stock::new("gs_a2s_server.gd", &["looks_like_a2s"]);
    let mut host = handle.object()?;
    if claim.get_bound_arguments_count() != 0
        || handle.get_bound_arguments_count() != 0
        || handle
            .method_name()
            .is_none_or(|name| name != "handle_datagram")
    {
        return None;
    }
    let method = claim.method_name()?;
    if DQP.extends(&host)
        && DQP.own(&host) == 0
        && method == "_claims"
        && claim.object().is_some_and(|owner| owner == host)
    {
        return Some(
            (dqp::claims(data) || a2s::claims(data))
                .then(|| dqp::handle(&mut host, data.clone(), ip.clone(), port)),
        );
    }
    if A2S.extends(&host) && A2S.own(&host) == 0 && method == "looks_like_a2s" {
        return Some(
            a2s::claims(data).then(|| a2s::handle(&mut host, data.clone(), ip.clone(), port)),
        );
    }
    None
}
