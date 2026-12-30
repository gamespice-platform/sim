//! What every message and snapshot asks of a `GSNetMessage`, `GSNetWriter`, `GSNetReader`, `GSNetStats` and
//! `GSNetClock`, read from and written to their fields, with no script call for each.

use std::cell::RefCell;
use std::collections::HashMap;

use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

use crate::net_glue::{add, flag, int, whole};

thread_local! {
    /// By a message class's script: what its `_type_name()` said. It names the class, so it is asked once.
    static TYPE_NAMES: RefCell<HashMap<i64, Variant>> = RefCell::new(HashMap::new());
}

/// `GSNetMessage.type_name`.
pub(crate) fn type_name(message: &Variant) -> Variant {
    let script = message
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|message| message.get_script());
    let Some(script) = script else {
        return message.call("type_name", &[]);
    };
    let id = script.instance_id().to_i64();
    if let Some(known) = TYPE_NAMES.with(|names| names.borrow().get(&id).cloned()) {
        return known;
    }
    let said = message.call("type_name", &[]);
    TYPE_NAMES.with(|names| names.borrow_mut().insert(id, said.clone()));
    said
}

/// A `GSNetWriter`'s bits with its queued fields packed, leaving the script as its `_flush()` does.
fn flushed(writer: &mut Gd<Object>) -> Writer {
    let bytes = writer
        .get("_bytes")
        .try_to::<PackedByteArray>()
        .unwrap_or_default();
    let queued = writer
        .get("_pending")
        .try_to::<PackedInt64Array>()
        .unwrap_or_default();
    let mut out = Writer {
        bytes: bytes.to_vec(),
        bit_pos: whole(writer, "_packed_bits").max(0) as usize,
        overflowed: flag(writer, "overflowed"),
    };
    if queued.is_empty() {
        return out;
    }
    out.write_fields(queued.as_slice());
    keep(writer, &out);
    out
}

fn keep(writer: &mut Gd<Object>, bits: &Writer) {
    let at = (bits.bit_pos as i64).to_variant();
    writer.set(
        "_bytes",
        &PackedByteArray::from(bits.bytes.as_slice()).to_variant(),
    );
    writer.set("_pending", &PackedInt64Array::new().to_variant());
    writer.set("_bit_pos", &at);
    writer.set("_packed_bits", &at);
    writer.set("overflowed", &bits.overflowed.to_variant());
}

/// `GSNetWriter.to_bytes`.
pub(crate) fn to_bytes(writer: &mut Gd<Object>) -> PackedByteArray {
    PackedByteArray::from(flushed(writer).bytes.as_slice())
}

/// `GSNetMessageRegistry._frame`: `body`'s bits after the type's id and their count.
pub(crate) fn frame(writer: &mut Gd<Object>, id: i64, id_bits: i64, body: &mut Gd<Object>) {
    let body = flushed(body);
    let mut out = flushed(writer);
    out.write_bits(id, id_bits);
    out.write_varint(body.bit_pos as i64);
    // Aligned, so the body's own byte alignment means the same to the reader as it did to the writer.
    out.align();
    out.append_aligned(&body.bytes);
    keep(writer, &out);
}

/// Runs `read` where a `GSNetReader` stands and leaves the script behind it. None once a read ran past the end.
pub(crate) fn read<T>(reader: &mut Gd<Object>, read: impl FnOnce(&mut Reader) -> T) -> Option<T> {
    if flag(reader, "exhausted") {
        return None;
    }
    let bytes = reader.get("_bytes").try_to::<PackedByteArray>().ok()?;
    let mut cursor = Reader::at(
        bytes.as_slice(),
        whole(reader, "_bit_pos"),
        whole(reader, "_end_bits"),
    );
    let out = read(&mut cursor);
    let (at, exhausted) = (cursor.bit_pos, cursor.exhausted);
    reader.set("_bit_pos", &at.to_variant());
    if exhausted {
        reader.set("exhausted", &true.to_variant());
        return None;
    }
    Some(out)
}

/// `GSNetReader.take_bits`: a reader over the next `bits` bits, byte-aligned first. Nil when fewer are there.
pub(crate) fn take_bits(reader: &mut Gd<Object>, bits: i64) -> Variant {
    let taken = read(reader, |cursor| {
        cursor.align();
        let start = cursor.bit_pos >> 3;
        let count = (bits + 7) >> 3;
        if bits < 0 || cursor.bit_pos + bits > cursor.end {
            cursor.exhausted = true;
            return Vec::new();
        }
        cursor.bit_pos = (start + count) << 3;
        cursor.bytes[start as usize..(start + count) as usize].to_vec()
    });
    let Some(taken) = taken else {
        return Variant::nil();
    };
    let taken = PackedByteArray::from(taken.as_slice()).to_variant();
    let body = reader.get_script().to_variant().call("new", &[taken]);
    if let Ok(mut body) = body.try_to::<Gd<Object>>() {
        body.set("_end_bits", &bits.to_variant());
    }
    body
}

/// `GSNetStats.note_snapshot`.
pub(crate) fn note_snapshot(stats: &mut Gd<Object>, tick: i64) {
    add(stats, "snapshots_received", 1);
    let last = whole(stats, "_last_snapshot_tick");
    if last >= 0 && tick <= last {
        add(stats, "out_of_order", 1);
        // An older one was counted as lost when the gap it left was measured: reordered, not dropped.
        if tick < last && whole(stats, "snapshots_lost") > 0 {
            add(stats, "snapshots_lost", -1);
        }
        return;
    }
    if last >= 0 {
        // Rounded, so a period that does not divide the tick evenly is not a fraction of a loss.
        let every = whole(stats, "snapshot_interval_ticks").max(1);
        let missing = ((tick - last) as f64 / every as f64).round() as i64 - 1;
        if missing > 0 {
            add(stats, "snapshots_lost", missing);
        }
    }
    stats.set("_last_snapshot_tick", &tick.to_variant());
}

/// `GSNetStats.rtt_percentile`.
pub(crate) fn rtt_percentile(stats: &Gd<Object>, percentile: f64) -> f64 {
    let Ok(samples) = stats.get("_rtt_samples").try_to::<Array<f64>>() else {
        return 0.0;
    };
    let mut sorted: Vec<f64> = samples.iter_shared().collect();
    if sorted.is_empty() {
        return 0.0;
    }
    sorted.sort_by(f64::total_cmp);
    let last = sorted.len() - 1;
    let index = (last as f64 * percentile.clamp(0.0, 1.0)) as usize;
    sorted[index.min(last)]
}

/// `GSNetClock.received_tick`.
pub(crate) fn received_tick(clock: &Gd<Object>) -> i64 {
    let field = if flag(clock, "is_authority") {
        "tick"
    } else {
        "_received_tick"
    };
    int(&clock.get(field))
}

/// `GSNetInterpolator.note_arrival`, or `note_lateness` of `[tick, received]`.
pub(crate) fn note_timing(interpolator: &mut Gd<Object>, method: &str, args: &[Variant]) {
    let config = interpolator.get("config");
    let native = interpolator.get("_native");
    if native.try_to::<Gd<Object>>().is_err() {
        return;
    }
    interpolator
        .get("_config_glue")
        .call("match_config", &[native.clone(), config]);
    if native.call(method, args).booleanize() {
        interpolator.call("_log_moved", &[]);
    }
}
