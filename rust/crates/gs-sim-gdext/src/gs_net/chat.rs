//! The bounded chat line shared by Zombie Zone and Playlot.
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;

fn text(r: &mut Reader, size: i64) -> GString {
    PackedByteArray::from(r.read_bytes(size)).get_string_from_utf8()
}

pub(crate) fn read(bridge: &Obj, r: &mut Reader) -> VarDictionary {
    let mut wire = VarDictionary::new();
    wire.set("n", r.read_varint());
    wire.set("t", r.read_bits(32));
    wire.set("c", text(r, 24));
    let kind = r.read_bits(4);
    let names = bridge.get("CHAT_KINDS");
    let value = if kind < crate::net_glue::len(&names) {
        names.call("get", &[kind.to_variant()])
    } else {
        "say".to_variant()
    };
    wire.set("k", value);
    for (field, limit) in [("s", 48), ("d", 64), ("w", 48), ("m", 200)] {
        wire.set(field, text(r, limit));
    }
    let player = r.read_varint();
    if player > 0 {
        let mut meta = VarDictionary::new();
        meta.set("p", player);
        wire.set("x", meta);
    }
    wire.set("ok", !r.exhausted);
    wire
}

pub(crate) fn write(bridge: &Obj, wire: &VarDictionary) -> PackedByteArray {
    let field = |name: &str| wire.get(name).unwrap_or_default();
    let mut w = Writer::new();
    w.write_varint(int(&field("n")));
    w.write_bits(int(&field("t")), 32);
    write_text(
        &mut w,
        &wire
            .get("c")
            .map(|v| v.stringify())
            .unwrap_or_default()
            .to_string(),
        24,
    );
    let names = bridge.get("CHAT_KINDS");
    let kind = wire
        .get("k")
        .map(|v| v.stringify())
        .unwrap_or_else(|| GString::from("say"));
    w.write_bits(int(&names.call("find", &[kind.to_variant()])).max(0), 4);
    for (field, limit) in [("s", 48), ("d", 64), ("w", 48), ("m", 200)] {
        write_text(
            &mut w,
            &wire
                .get(field)
                .map(|v| v.stringify())
                .unwrap_or_default()
                .to_string(),
            limit,
        );
    }
    let id = field("x")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|meta| meta.get("p"))
        .map_or(0, |id| int(&id));
    w.write_varint(id.max(0));
    PackedByteArray::from(w.bytes)
}
