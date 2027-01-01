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
        "seal",
        "_compute_schema_hash",
        "explain",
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
            list.push(&GString::from(&name.to::<StringName>().to_string()));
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
    ensure_sealed(registry);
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

fn required(registry: &mut Obj) -> PackedStringArray {
    if SCHEMA.own(registry) & 8 != 0 {
        return registry.call("required_names", &[]).to();
    }
    names(registry, true)
}
fn hash(registry: &mut Obj) -> GString {
    if SCHEMA.own(registry) & 32 != 0 {
        return registry.call("_compute_schema_hash", &[]).stringify();
    }
    let list = required(registry);
    let text = list
        .as_slice()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("|");
    GString::from(&text)
        .to_variant()
        .call("sha256_text", &[])
        .stringify()
}
pub(crate) fn ensure_sealed(registry: &mut Obj) {
    if flag(registry, "_sealed") {
        return;
    }
    if SCHEMA.own(registry) & 16 != 0 {
        registry.call("seal", &[]);
        return;
    }
    registry.set("_sealed", &true.to_variant());
    let value = hash(registry);
    registry.set("_schema_hash", &value.to_variant());
    if let Some(mut logger) = obj(registry, "_registry_log") {
        let count = crate::net_glue::len(&registry.get("_by_name"));
        let needed = required(registry).len() as i64;
        let short = value.to_string().chars().take(12).collect::<String>();
        logger.call(
            "info",
            vslice![
                "net.msg",
                "message schema sealed",
                vdict! {"types"=>count,"required"=>needed,"hash"=>short}
            ],
        );
    }
}
fn explain(
    there: &PackedStringArray,
    here: &PackedStringArray,
    conflicts: &PackedStringArray,
    server: bool,
) -> Option<Obj> {
    let join = |list: &PackedStringArray| {
        list.as_slice()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut parts = Vec::new();
    let mut message = "";
    if !there.is_empty() {
        message = if server {
            "This server's game needs a newer game client."
        } else {
            "This server is running an older version of this game."
        };
        let other = if server { "client" } else { "server" };
        parts.push(format!(
            "the {other} does not know the required message types: {}",
            join(there)
        ));
    }
    if !here.is_empty() {
        if message.is_empty() {
            message = if server {
                "This game client is newer than the server's game."
            } else {
                "This server's game needs a newer game client."
            };
        }
        let local = if server { "server" } else { "client" };
        parts.push(format!(
            "this {local} does not know the required message types: {}",
            join(here)
        ));
    }
    if !conflicts.is_empty() {
        if message.is_empty() {
            message = "This server and this game client cannot tell two of their messages apart.";
        }
        parts.push(format!("these types share a wire id: {}", join(conflicts)));
    }
    if parts.is_empty() {
        return None;
    }
    let result = crate::gs_net::moderation::fail("version", message, &parts.join("; "))?;
    obj(&result, "error")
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
            conflicts.push(&GString::from(&format!(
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
    let info = vdict! {"names"=>&names,"blocked"=>&blocked,"features"=>features};
    registry
        .get("_peers")
        .call("set", &[peer.to_variant(), info.to_variant()]);
    add(registry, "peers_version", 1);
    let refused = registry.get("_refused");
    if !here.is_empty() || !there.is_empty() || !conflicts.is_empty() {
        let error = if SCHEMA.own(registry) & 64 != 0 {
            registry.call("explain", vslice![there, here, conflicts, server])
        } else {
            explain(&there, &here, &conflicts, server).to_variant()
        };
        if !error.is_nil() {
            refused.call("set", &[peer.to_variant(), error.clone()]);
            if let Some(mut logger) = obj(registry, "_registry_log") {
                let why = error.call("get", &["message".to_variant()]);
                let detail = error.call("get", &["detail".to_variant()]);
                logger.call(
                    "warn",
                    vslice![
                        "net.msg",
                        "peer's message schema refused",
                        vdict! {"peer"=>peer,"why"=>&why,"detail"=>&detail}
                    ],
                );
            }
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
            &vdict! {"required"=>required,"direction"=>direction,"delivery"=>delivery},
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
    #[func]
    fn wire_id_for(type_name: StringName) -> i64 {
        wire_id(&GString::from(&type_name))
    }
    #[func(gd_self)]
    fn on(this: Gd<Self>, type_name: StringName, handler: Callable) -> Option<Obj> {
        let registry = this.upcast::<Object>();
        let table = registry.get("_by_name").to::<VarDictionary>();
        let Some(mut row) = table
            .get(&type_name)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            return crate::gs_net::moderation::fail(
                "invalid",
                &format!("Unknown message type '{type_name}'."),
                "",
            );
        };
        row.set("handler", &handler);
        crate::gs_net::moderation::success(type_name.to_variant())
    }
    #[func(gd_self)]
    fn seal(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "seal");
        ensure_sealed(&mut this.upcast());
    }
    #[func(gd_self)]
    fn is_sealed(this: Gd<Self>) -> bool {
        flag(&this.upcast(), "_sealed")
    }
    #[func(gd_self)]
    fn schema_hash(this: Gd<Self>) -> GString {
        let mut registry = this.upcast::<Object>();
        ensure_sealed(&mut registry);
        let digest = registry.get("_schema_hash").stringify();
        if !digest.is_empty() {
            return digest;
        }
        let digest = hash(&mut registry);
        registry.set("_schema_hash", &digest.to_variant());
        digest
    }
    #[func(gd_self)]
    fn _compute_schema_hash(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "_compute_schema_hash");
        hash(&mut this.upcast())
    }
    #[func]
    fn explain(
        missing_there: PackedStringArray,
        missing_here: PackedStringArray,
        conflicts: PackedStringArray,
        is_server: bool,
    ) -> Option<Obj> {
        explain(&missing_there, &missing_here, &conflicts, is_server)
    }
    #[func(gd_self)]
    fn refusal_of(this: Gd<Self>, peer_id: i64) -> Option<Obj> {
        this.upcast::<Object>()
            .get("_refused")
            .to::<VarDictionary>()
            .get(peer_id)?
            .try_to()
            .ok()
    }
    #[func]
    fn _frame(mut writer: Obj, id: i64, mut body: Obj) {
        crate::net_say::frame(&mut writer, id, ID_BITS, &mut body);
    }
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
