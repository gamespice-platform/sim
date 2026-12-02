//! `GSSimNetBits`: gs-net's `GSNetWriter` packing in one call. With its native pack on, a writer
//! queues each `write_bits` as a `(value, bits)` pair and this packs the queue into its bytes when
//! something reads them (`to_bytes`, a byte-aligned append). The script loop stays the fallback
//! and the specification; the bytes are the same to the bit. Stateless.

use godot::prelude::*;
use gs_sim_snapshot::Writer;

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
}
