//! The solo host's console request and reply. A public server leaves the callback invalid.
use super::dispatch::GSSimFcTransportNode;
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
static BRIDGE: Stock = Stock::new("fc_net_bridge.gd", &["_on_host_ask", "_apply_host_reply"]);
fn line(seq: i64, line: GString) -> PackedByteArray {
    let mut writer = Writer::new();
    writer.write_bits(seq, 8);
    write_text(&mut writer, &line.to_string(), 256);
    PackedByteArray::from(writer.bytes)
}
fn read_line(reader: &mut Reader) -> VarDictionary {
    let seq = reader.read_bits(8);
    let text = PackedByteArray::from(reader.read_bytes(256)).get_string_from_utf8();
    vdict! {"seq"=>seq,"line"=>&text,"ok"=>!reader.exhausted}
}
fn answer(seq: i64, done: bool, good: bool, text: GString) -> PackedByteArray {
    let mut writer = Writer::new();
    writer.write_varint(1);
    writer.write_bits(seq, 8);
    writer.write_bits(done as i64, 1);
    writer.write_bits(good as i64, 1);
    let text = text.to_string().chars().take(1000).collect::<String>();
    write_text(&mut writer, &text, 2000);
    PackedByteArray::from(writer.bytes)
}
fn read_reply(reader: &mut Reader) -> VarDictionary {
    let seq = reader.read_bits(8);
    let done = reader.read_bits(1) != 0;
    let good = reader.read_bits(1) != 0;
    let text = PackedByteArray::from(reader.read_bytes(2000)).get_string_from_utf8();
    vdict! {"seq"=>seq,"done"=>done,"good"=>good,"text"=>&text,"ok"=>!reader.exhausted}
}
fn ask(bridge: &Obj, peer: i64, mut reader: Gd<GSSimNetReader>) {
    let Ok(handler) = bridge.get("host_line_fn").try_to::<Callable>() else {
        return;
    };
    if !handler.is_valid() {
        return;
    }
    let row = reader.bind_mut().cursor(read_line);
    if row.at("ok").booleanize() {
        handler.call(&[peer.to_variant(), row.at("seq"), row.at("line")]);
    }
}
fn emit(bridge: &mut Obj, mut reader: Gd<GSSimNetReader>) {
    let row = reader.bind_mut().cursor(read_reply);
    if row.at("ok").booleanize() {
        bridge.emit_signal(
            "host_replied",
            &[
                row.at("seq"),
                row.at("done"),
                row.at("good"),
                row.at("text"),
            ],
        );
    }
}
pub(crate) fn asked(bridge: &mut Obj, peer: i64, reader: Gd<GSSimNetReader>) {
    if BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("_on_host_ask", vslice![peer, reader]);
    } else {
        ask(bridge, peer, reader);
    }
}
pub(crate) fn reply(bridge: &mut Obj, reader: Gd<GSSimNetReader>) {
    if BRIDGE.own(bridge) & 2 != 0 {
        bridge.call("_apply_host_reply", vslice![reader]);
    } else {
        emit(bridge, reader);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcHostWire {}
#[godot_api]
impl GSSimFcHostWire {
    #[func]
    fn write_line(seq: i64, text: GString) -> PackedByteArray {
        line(seq, text)
    }
    #[func]
    fn read_line(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(read_line)
    }
    #[func]
    fn write_reply(seq: i64, done: bool, ok: bool, text: GString) -> PackedByteArray {
        answer(seq, done, ok, text)
    }
    #[func]
    fn read_reply(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(read_reply)
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn _on_host_ask(this: Gd<Self>, peer_id: i64, reader: Gd<GSSimNetReader>) {
        ask(&this.upcast(), peer_id, reader);
    }
    #[func(gd_self)]
    fn _apply_host_reply(this: Gd<Self>, reader: Gd<GSSimNetReader>) {
        emit(&mut this.upcast(), reader);
    }
    #[func(gd_self)]
    fn send_host_reply(
        this: Gd<Self>,
        peer_id: i64,
        seq: i64,
        done: bool,
        good: bool,
        text: GString,
    ) {
        crate::fatal_contact::send::event(
            &mut this.upcast(),
            peer_id,
            31,
            answer(seq, done, good, text),
        );
    }
}
