//! Reliable batch framing and fragment assembly, independent of the snapshot MTU.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GSSimNetGlue, GSSimNetPackets, GSSimNetReader, GSSimNetWriter, REGISTRY, object};
use crate::gs_net::moderation::{fail, success};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::Time;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
const MAX_MESSAGES: usize = 1023;
const MAX_FRAGMENTS: usize = 255;
static ASSEMBLY: Stock = Stock::new("gs_net_packet.gd", &["_expire", "_oldest_id"]);
fn encode(batch: &Obj, registry: &mut Obj) -> Option<Obj> {
    let rows = batch.get("messages").to::<AnyArray>();
    if rows.len() > MAX_MESSAGES {
        return fail(
            "invalid",
            "Too many messages in one batch.",
            &format!("{}, limit {MAX_MESSAGES}", rows.len()),
        );
    }
    let custom = REGISTRY.own(registry) & 1 != 0;
    let mut factory = object(registry, "_registry_writer")?;
    let mut writer = if custom {
        factory
            .call("new", &[])
            .try_to::<Gd<GSSimNetWriter>>()
            .ok()?
    } else {
        GSSimNetWriter::new_gd()
    };
    {
        let mut body = writer.bind_mut();
        body.bits.write_bits(batch.get("tick").to(), 32);
        body.bits.write_bits(rows.len() as i64, 10);
    }
    let result = object(registry, "_registry_result")?;
    for item in rows.iter_shared() {
        let message = item.try_to::<Obj>().ok()?;
        let encoded = if custom {
            registry.call("encode", vslice![message, writer])
        } else {
            GSSimNetGlue::default().encode(
                registry.clone(),
                message,
                writer.clone().upcast(),
                factory.clone(),
                result.clone(),
                "invalid".to_variant(),
            )
        };
        let encoded = encoded.try_to::<Obj>().ok()?;
        if !encoded.get("ok").booleanize() {
            return Some(encoded);
        }
    }
    let body = writer.bind();
    if body.bits.overflowed {
        return fail("invalid", "The batch exceeded the buffer limit.", "");
    }
    success(PackedByteArray::from(body.bits.bytes.as_slice()).to_variant())
}
fn decode(payload: PackedByteArray, registry: &mut Obj, from: i64, server: bool) -> Option<Obj> {
    let custom = REGISTRY.own(registry) & 2 != 0;
    let mut reader = if custom {
        object(registry, "_reader_type")?
            .call("new", &[])
            .try_to::<Gd<GSSimNetReader>>()
            .ok()?
    } else {
        GSSimNetReader::new_gd()
    };
    let (tick, count) = {
        let mut reader = reader.bind_mut();
        reader._bytes = payload;
        reader.cursor(|r| (r.read_bits(32), r.read_bits(10)))
    };
    if reader.bind().exhausted {
        return fail(
            "parse",
            "Truncated batch header.",
            &format!("from peer {from}"),
        );
    }
    let result = object(registry, "_registry_result")?;
    let rows = crate::net_glue::empty_like(&registry.get("_registry_messages"));
    let mut count_decoded = 0i64;
    for _ in 0..count {
        let decoded = if custom {
            registry.call("decode", vslice![reader, from, server])
        } else {
            GSSimNetPackets {}.decode(
                registry.clone(),
                reader.clone().upcast(),
                from,
                server,
                result.clone(),
            )
        };
        let decoded = decoded.try_to::<Obj>().ok()?;
        if !decoded.get("ok").booleanize() {
            let mut error = object(&decoded, "error")?;
            error.set(
                "context",
                &vdict! {"decoded"=>count_decoded,"expected"=>count,"tick"=>tick}.to_variant(),
            );
            return Some(decoded);
        }
        let Some(mut message) = object(&decoded, "_value") else {
            continue;
        };
        message.set("tick", &tick.to_variant());
        rows.call("append", vslice![message]);
        count_decoded += 1;
    }
    success(vdict! {"tick"=>tick,"messages"=>&rows}.to_variant())
}
fn fragment(chunk: &[u8], id: i64, index: i64, total: i64) -> PackedByteArray {
    let mut body = Writer::new();
    body.write_bits(id, 16);
    body.write_bits(index, 8);
    body.write_bits(total, 8);
    body.write_bytes(chunk);
    PackedByteArray::from(body.bytes)
}
fn fragments(payload: &PackedByteArray, id: i64, mtu: i64) -> Option<Obj> {
    let usable = mtu.saturating_sub(8);
    if usable <= 0 {
        return fail(
            "invalid",
            "MTU is too small to carry a fragment header.",
            "",
        );
    }
    let count = payload.len().div_ceil(usable as usize).max(1);
    if count > MAX_FRAGMENTS {
        return fail(
            "invalid",
            "Payload needs too many fragments.",
            &format!(
                "{count} fragments of {usable} bytes; limit is {MAX_FRAGMENTS} — send less per tick"
            ),
        );
    }
    let mut out = VarArray::new();
    if payload.is_empty() {
        out.push(&fragment(&[], id, 0, 1).to_variant());
    }
    for (i, chunk) in payload.as_slice().chunks(usable as usize).enumerate() {
        out.push(&fragment(chunk, id, i as i64, count as i64).to_variant());
    }
    success(out.to_variant())
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetPacket {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimNetPacket {
    #[func]
    fn encode_batch(batch: Obj, mut registry: Obj) -> Option<Obj> {
        encode(&batch, &mut registry)
    }
    #[func]
    fn decode_batch(
        payload: PackedByteArray,
        mut registry: Obj,
        from_peer_id: i64,
        is_server: bool,
    ) -> Option<Obj> {
        decode(payload, &mut registry, from_peer_id, is_server)
    }
    #[func]
    fn fragment(
        payload: PackedByteArray,
        fragment_id: i64,
        #[opt(default = 1200)] mtu: i64,
    ) -> Option<Obj> {
        fragments(&payload, fragment_id, mtu)
    }
    #[func]
    fn _write_fragment(
        chunk: PackedByteArray,
        fragment_id: i64,
        index: i64,
        total: i64,
    ) -> PackedByteArray {
        fragment(chunk.as_slice(), fragment_id, index, total)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetPacketBatch {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimNetPacketBatch {
    #[func(gd_self)]
    fn would_overflow(this: Gd<Self>, size_bytes: i64, mtu: i64) -> bool {
        let batch = this.upcast::<Object>();
        batch.get("_estimated_bytes").to::<i64>() + size_bytes > mtu
            || batch.get("messages").to::<AnyArray>().len() >= MAX_MESSAGES
    }
    #[func(gd_self)]
    fn add(this: Gd<Self>, message: Obj, size_bytes: i64) {
        let mut batch = this.upcast::<Object>();
        batch.get("messages").call("append", vslice![message]);
        let bytes = batch.get("_estimated_bytes").to::<i64>() + size_bytes;
        batch.set("_estimated_bytes", &bytes.to_variant());
    }
    #[func(gd_self)]
    fn is_empty(this: Gd<Self>) -> bool {
        this.upcast::<Object>()
            .get("messages")
            .to::<AnyArray>()
            .is_empty()
    }
    #[func(gd_self)]
    fn estimated_bytes(this: Gd<Self>) -> i64 {
        this.upcast::<Object>().get("_estimated_bytes").to()
    }
}
fn pending(owner: &Obj) -> VarDictionary {
    owner.get("_pending").to()
}
fn expire(owner: &Obj, rows: &mut VarDictionary) {
    let cutoff = Time::singleton().get_ticks_msec() as i64
        - (owner.get("timeout_sec").to::<f64>() * 1000.) as i64;
    for id in rows.keys_array().iter_shared() {
        if rows.at(&id).to::<VarDictionary>().at("at_ms").to::<i64>() < cutoff {
            rows.remove(&id);
        }
    }
}
fn oldest(rows: &VarDictionary) -> i64 {
    rows.iter_shared()
        .min_by_key(|(_, v)| v.to::<VarDictionary>().at("at_ms").to::<i64>())
        .map_or(-1, |(k, _)| k.to())
}
fn feed(owner: &mut Obj, data: &PackedByteArray) -> Option<Obj> {
    let mut reader = Reader::new(data.as_slice());
    let id = reader.read_bits(16);
    let index = reader.read_bits(8);
    let total = reader.read_bits(8);
    let chunk = reader.read_bytes(1 << 20);
    if reader.exhausted {
        return fail("parse", "Truncated fragment.", "");
    }
    if total == 0 || index >= total {
        return fail(
            "invalid",
            "Fragment index out of range.",
            &format!("index {index} of {total}"),
        );
    }
    if total == 1 {
        return success(PackedByteArray::from(chunk).to_variant());
    }
    let mut rows = pending(owner);
    let hooks = ASSEMBLY.own(owner);
    if hooks & 1 != 0 {
        owner.call("_expire", &[]);
    } else {
        expire(owner, &mut rows);
    }
    if !rows.contains_key(id) {
        if rows.len() as i64 >= owner.get("max_pending").to::<i64>() {
            let first: i64 = if hooks & 2 != 0 {
                owner.call("_oldest_id", &[]).to()
            } else {
                oldest(&rows)
            };
            if first >= 0 {
                rows.remove(first);
            }
        }
        rows.set(id,&vdict!{"total"=>total,"received"=>&VarDictionary::new(),"at_ms"=>Time::singleton().get_ticks_msec() as i64});
    }
    let mut entry = rows.at(id).to::<VarDictionary>();
    if entry.at("total").to::<i64>() != total {
        entry.set("total", total);
        entry.set("received", &VarDictionary::new());
    }
    let mut chunks = entry.at("received").to::<VarDictionary>();
    chunks.set(index, &PackedByteArray::from(chunk));
    if chunks.len() < total as usize {
        return success(Variant::nil());
    }
    let mut assembled = Vec::new();
    for i in 0..total {
        assembled.extend_from_slice(chunks.at(i).to::<PackedByteArray>().as_slice());
    }
    rows.remove(id);
    success(PackedByteArray::from(assembled).to_variant())
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetReassembler {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimNetReassembler {
    #[func(gd_self)]
    fn feed(this: Gd<Self>, data: PackedByteArray) -> Option<Obj> {
        feed(&mut this.upcast(), &data)
    }
    #[func(gd_self)]
    fn _expire(this: Gd<Self>) {
        let owner = this.upcast::<Object>();
        expire(&owner, &mut pending(&owner));
    }
    #[func(gd_self)]
    fn _oldest_id(this: Gd<Self>) -> i64 {
        oldest(&pending(&this.upcast()))
    }
    #[func(gd_self)]
    fn pending_count(this: Gd<Self>) -> i64 {
        pending(&this.upcast()).len() as i64
    }
    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        pending(&this.upcast()).clear();
    }
}
