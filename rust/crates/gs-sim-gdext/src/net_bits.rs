//! `GSSimNetBits`: gs-net's `GSNetWriter` packing in one call. With its native pack on, a writer
//! queues each `write_bits` as a `(value, bits)` pair and this packs the queue into its bytes when
//! something reads them (`to_bytes`, a byte-aligned append). `unpack` is the other way: a whole
//! message body read by its layout, `GSNetReader.read_fields`. The script stays the fallback and
//! the specification; the bytes and values are the same to the bit. Stateless.

use godot::prelude::*;
use gs_sim_snapshot::fields::{self, FieldValue};
use gs_sim_snapshot::{Reader, Writer};

/// Packs queued `GSNetWriter` writes.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetBits {}

#[godot_api]
impl GSSimNetBits {
    /// [param bytes] (a writer's, holding [param bit_pos] bits) with [param fields] written after
    /// them: `(value, bits)` pairs, each as `GSNetWriter.write_bits`.
    #[func]
    fn pack(
        &self,
        bytes: PackedByteArray,
        bit_pos: i64,
        fields: PackedInt64Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimNetBits.pack");
        let mut w = Writer {
            bytes: bytes.to_vec(),
            bit_pos: bit_pos.max(0) as usize,
            overflowed: false,
        };
        w.bytes.resize(w.bit_pos.div_ceil(8), 0);
        w.write_fields(fields.as_slice());
        PackedByteArray::from(w.bytes.as_slice())
    }

    /// The fields of [param layout] (`(kind, bits, min, max)` rows, `GSNetReader.Field`) read from
    /// [param bytes] at [param bit_pos], ending at [param end_bits] (negative: the whole buffer),
    /// into a dictionary by [param names] (one per row) with `ok`, and `bit_pos` where it stopped.
    /// Empty for a layout this library does not know.
    #[func]
    fn unpack(
        &self,
        bytes: PackedByteArray,
        bit_pos: i64,
        end_bits: i64,
        layout: PackedFloat64Array,
        names: PackedStringArray,
    ) -> VarDictionary {
        crate::calls::hit("GSSimNetBits.unpack");
        let mut out = VarDictionary::new();
        let Some(rows) = fields::parse(layout.as_slice()) else {
            return out;
        };
        if names.len() != rows.len() {
            return out;
        }
        let mut reader = Reader::at(bytes.as_slice(), bit_pos, end_bits);
        let mut values = Vec::with_capacity(rows.len());
        let ok = fields::read(&mut reader, &rows, &mut values);
        fill(&mut out, values, names.as_slice());
        out.set("ok", ok);
        out.set("bit_pos", reader.bit_pos);
        out
    }
}

fn fill(out: &mut VarDictionary, values: Vec<(usize, FieldValue)>, names: &[GString]) {
    for (row, value) in values {
        // A row with no name is read and dropped: a flag that only says whether rows follow.
        if !names[row].is_empty() {
            out.set(&names[row], &to_variant(value, names));
        }
    }
}

pub(crate) fn to_variant(value: FieldValue, names: &[GString]) -> Variant {
    match value {
        FieldValue::Int(v) => v.to_variant(),
        FieldValue::Bool(v) => v.to_variant(),
        FieldValue::Float(v) => v.to_variant(),
        FieldValue::Vec2([x, y]) => Vector2::new(x, y).to_variant(),
        FieldValue::Vec3([x, y, z]) => Vector3::new(x, y, z).to_variant(),
        FieldValue::Quat([x, y, z, w]) => Quaternion::new(x, y, z, w).to_variant(),
        // The engine's own decoder, so bytes that are not UTF-8 give the script's string.
        FieldValue::Str(bytes) => PackedByteArray::from(bytes.as_slice())
            .get_string_from_utf8()
            .to_variant(),
        FieldValue::List(items) => {
            let mut list = VarArray::new();
            for item in items {
                let mut entry = VarDictionary::new();
                fill(&mut entry, item, names);
                list.push(&entry.to_variant());
            }
            list.to_variant()
        }
        FieldValue::Map(pairs) => {
            let mut map = VarDictionary::new();
            for (key, value) in pairs {
                map.set(&to_variant(key, names), &to_variant(value, names));
            }
            map.to_variant()
        }
        FieldValue::Tuples(items) => {
            let mut list = VarArray::new();
            for item in items {
                let entry: VarArray = item.into_iter().map(|v| to_variant(v, names)).collect();
                list.push(&entry.to_variant());
            }
            list.to_variant()
        }
    }
}
