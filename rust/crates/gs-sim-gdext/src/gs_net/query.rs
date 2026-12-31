//! The two discovery protocols use the same cache, bounded per-address admission and
//! challenge service. Their public endpoints are also the callbacks for a shared UDP port.
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::classes::{Engine, Node, PacketPeerUdp, Time};
use godot::prelude::*;

mod a2s;
mod admission;
mod dqp;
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
fn poll(host: &mut Obj, dispatch: fn(&mut Obj, PackedByteArray, GString, i64) -> Packets) {
    let Some(mut udp) = obj(host, "_udp").and_then(|o| o.try_cast::<PacketPeerUdp>().ok()) else {
        return;
    };
    while udp.get_available_packet_count() > 0 {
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
    if admission::allow(&mut limiter, address.to_variant(), 1.) {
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
    #[func]
    fn _claims(data: PackedByteArray) -> bool {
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
        a2s::handle(&mut this.upcast(), data, address, port)
    }
}
