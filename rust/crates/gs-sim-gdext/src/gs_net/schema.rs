//! The schema occupies reserved wire id zero. Keep the table sorted and the feature word
//! trailing so an older peer reads the same entries and can stop before the new field.
use crate::game_frame::obj;
use crate::net_bits::stream::write_text;
use crate::net_glue::{add, fail_with, flag, int, success, whole};
use crate::net_packets::{GSSimNetMessageRegistry, ID_BITS};
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

type Obj = Gd<Object>;
static SCHEMA: Stock = Stock::new(
    "gs_net_message_registry.gd",
    &[
        "adopt_peer_schema",
        "schema_payload",
        "type_names",
        "required_names",
    ],
);
const MAX_NAME: i64 = 128;
const MAX_TYPES: i64 = 4096;

pub(crate) fn custom(registry: &Obj) -> bool {
    SCHEMA.own(registry) & 1 != 0
}

fn names(registry: &Obj, required: bool) -> PackedStringArray {
    let mut list = PackedStringArray::new();
    let table = registry.get("_by_name");
    let Ok(entries) = table.try_to::<VarDictionary>() else {
        return list;
    };
    for (name, entry) in entries.iter_shared() {
        if !required || entry.call("get", &["required".to_variant()]).booleanize() {
            list.push(&GString::from(name.to::<StringName>().to_string()));
        }
    }
    list.sort();
    list
}

pub(crate) fn payload(registry: &mut Obj) -> PackedByteArray {
    if SCHEMA.own(registry) & 2 != 0 {
        return registry.call("schema_payload", &[]).to();
    }
    encode(registry)
}

fn encode(registry: &mut Obj) -> PackedByteArray {
    if !flag(registry, "_sealed") {
        registry.call("seal", &[]);
    }
    let list = if SCHEMA.own(registry) & 4 != 0 {
        registry.call("type_names", &[]).to::<PackedStringArray>()
    } else {
        names(registry, false)
    };
    let table = registry.get("_by_name");
    let mut body = Writer::new();
    body.write_varint(list.len() as i64);
    for name in list.as_slice() {
        let entry = table.call("get", &[StringName::from(name).to_variant()]);
        write_text(&mut body, &name.to_string(), MAX_NAME);
        body.write_bits(
            entry.call("get", &["required".to_variant()]).booleanize() as i64,
            1,
        );
        for field in ["direction", "delivery"] {
            body.write_bits(int(&entry.call("get", &[field.to_variant()])), 2);
        }
    }
    body.write_varint(whole(registry, "features"));
    let mut packet = Writer::new();
    packet.write_bits(0, ID_BITS);
    packet.write_varint(body.bit_pos as i64);
    packet.align();
    packet.append_aligned(&body.bytes);
    PackedByteArray::from(packet.bytes)
}

fn wire_id(name: &GString) -> i64 {
    let hex = name.to_variant().call("sha256_text", &[]);
    int(&hex
        .call("substr", &[0.to_variant(), 8.to_variant()])
        .call("hex_to_int", &[]))
}

fn compare(
    registry: &mut Obj,
    peer: i64,
    names: VarDictionary,
    features: i64,
    server: bool,
    result: &mut Obj,
) -> Variant {
    let ids = registry.get("_by_id");
    let local = registry.get("_by_name");
    let mut blocked = VarDictionary::new();
    let mut conflicts = PackedStringArray::new();
    let mut here = PackedStringArray::new();
    let mut there = PackedStringArray::new();
    for (key, entry) in names.iter_shared() {
        let name = key.to::<GString>();
        let id = wire_id(&name);
        let known = ids.call("get", &[id.to_variant()]);
        if !known.is_nil() && known.to::<StringName>().to_string() != name.to_string() {
            blocked.set(id, true);
            conflicts.push(&GString::from(format!(
                "{name}/{}",
                known.to::<StringName>()
            )));
        }
        if entry.call("get", &["required".to_variant()]).booleanize()
            && !local
                .call("has", &[StringName::from(&name).to_variant()])
                .booleanize()
        {
            here.push(&name);
        }
    }
    here.sort();
    let required = if SCHEMA.own(registry) & 8 != 0 {
        registry
            .call("required_names", &[])
            .to::<PackedStringArray>()
    } else {
        self::names(registry, true)
    };
    for name in required.as_slice() {
        if !names.contains_key(name) {
            there.push(name);
        }
    }
    let info = vdict! {"names"=>names,"blocked"=>blocked,"features"=>features};
    registry
        .get("_peers")
        .call("set", &[peer.to_variant(), info.to_variant()]);
    add(registry, "peers_version", 1);
    let refused = registry.get("_refused");
    if !here.is_empty() || !there.is_empty() || !conflicts.is_empty() {
        let error = registry.call(
            "explain",
            &[
                there.to_variant(),
                here.to_variant(),
                conflicts.to_variant(),
                server.to_variant(),
            ],
        );
        if !error.is_nil() {
            refused.call("set", &[peer.to_variant(), error.clone()]);
            registry.emit_signal("peer_refused", &[peer.to_variant(), error.clone()]);
            return result.call("failure", &[error]);
        }
    }
    refused.call("erase", &[peer.to_variant()]);
    registry.emit_signal("peer_adopted", &[peer.to_variant()]);
    success(result, &peer.to_variant())
}

pub(crate) fn adopt(registry: &mut Obj, peer: i64, reader: &mut Reader, server: bool) -> Variant {
    let Some(mut result) = obj(registry, "_registry_result") else {
        return Variant::nil();
    };
    let count = reader.read_varint();
    if reader.exhausted || !(0..=MAX_TYPES).contains(&count) {
        return fail_with(
            &mut result,
            &"parse".to_variant(),
            "A malformed message schema.",
            &format!("peer {peer} announced {count} types"),
        );
    }
    let mut names = VarDictionary::new();
    for _ in 0..count {
        let name = PackedByteArray::from(reader.read_bytes(MAX_NAME)).get_string_from_utf8();
        let required = reader.read_bits(1) != 0;
        let direction = reader.read_bits(2);
        let delivery = reader.read_bits(2);
        if reader.exhausted || name.is_empty() {
            return fail_with(
                &mut result,
                &"parse".to_variant(),
                "A truncated message schema.",
                &format!("peer {peer}"),
            );
        }
        names.set(
            &name,
            vdict! {"required"=>required,"direction"=>direction,"delivery"=>delivery},
        );
    }
    let mut features = 0;
    if reader.bit_pos < reader.end {
        let offered = reader.read_varint();
        if !reader.exhausted {
            features = offered.max(0);
        }
    }
    compare(registry, peer, names, features, server, &mut result)
}

pub(crate) fn forget(registry: &mut Obj, id: i64) {
    for name in ["_peers", "_refused", "_skipped_noted"] {
        registry.get(name).call("erase", &[id.to_variant()]);
    }
    add(registry, "peers_version", 1);
}

#[godot_api(secondary)]
impl GSSimNetMessageRegistry {
    #[func(gd_self)]
    fn type_names(this: Gd<Self>) -> PackedStringArray {
        names(&this.upcast(), false)
    }
    #[func(gd_self)]
    fn required_names(this: Gd<Self>) -> PackedStringArray {
        names(&this.upcast(), true)
    }
    #[func(gd_self)]
    fn is_required(this: Gd<Self>, type_name: StringName) -> bool {
        let entry = this
            .upcast::<Object>()
            .get("_by_name")
            .call("get", &[type_name.to_variant()]);
        !entry.is_nil() && entry.call("get", &["required".to_variant()]).booleanize()
    }
    #[func(gd_self)]
    fn schema_payload(this: Gd<Self>) -> PackedByteArray {
        encode(&mut this.upcast())
    }
    #[func(gd_self)]
    fn adopt_peer_schema(
        this: Gd<Self>,
        peer_id: i64,
        mut reader: Gd<crate::net_bits::stream::GSSimNetReader>,
        is_server: bool,
    ) -> Variant {
        let mut registry = this.upcast();
        reader
            .bind_mut()
            .cursor(|r| adopt(&mut registry, peer_id, r, is_server))
    }
    #[func(gd_self)]
    fn forget_peer(this: Gd<Self>, peer_id: i64) {
        forget(&mut this.upcast(), peer_id)
    }
}
