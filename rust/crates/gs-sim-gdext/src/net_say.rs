//! What every message and snapshot asks of a `GSNetMessage`, `GSNetWriter`, `GSNetReader`, `GSNetStats` and
//! `GSNetClock`, read from and written to their fields, with no script call for each.

use std::cell::RefCell;
use std::collections::HashMap;

use godot::prelude::*;
use gs_sim_snapshot::Reader;

use crate::net_bits::stream::{GSSimNetReader, GSSimNetWriter};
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
    if let Ok(obj) = message.try_to::<Gd<Object>>()
        && let Some(kind) = crate::net_packets::stock_name(&obj)
    {
        return kind;
    }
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

/// `GSNetWriter.to_bytes`.
pub(crate) fn to_bytes(writer: &mut Gd<Object>) -> PackedByteArray {
    let Ok(native) = writer.clone().try_cast::<GSSimNetWriter>() else {
        return PackedByteArray::new();
    };
    PackedByteArray::from(native.bind().bits.bytes.as_slice())
}

/// `GSNetMessageRegistry._frame`: the type and exact bit count precede the byte-aligned body.
pub(crate) fn frame(writer: &mut Gd<Object>, id: i64, id_bits: i64, body: &mut Gd<Object>) {
    let (Ok(mut writer), Ok(body)) = (
        writer.clone().try_cast::<GSSimNetWriter>(),
        body.clone().try_cast::<GSSimNetWriter>(),
    ) else {
        return;
    };
    let mut writer = writer.bind_mut();
    let body = body.bind();
    writer.bits.write_bits(id, id_bits);
    writer.bits.write_varint(body.bits.bit_pos as i64);
    writer.bits.align();
    writer.bits.append_aligned(&body.bits.bytes);
}

/// Advances the reader in place. A failed read leaves exhaustion sticky.
pub(crate) fn read<T>(reader: &mut Gd<Object>, read: impl FnOnce(&mut Reader) -> T) -> Option<T> {
    let mut native = reader.clone().try_cast::<GSSimNetReader>().ok()?;
    let mut native = native.bind_mut();
    if native.exhausted {
        return None;
    }
    let value = native.cursor(read);
    (!native.exhausted).then_some(value)
}

pub(crate) fn body_bytes(reader: &mut Gd<Object>, bits: i64) -> Option<PackedByteArray> {
    read(reader, |cursor| {
        cursor.align();
        let start = cursor.bit_pos >> 3;
        if bits < 0 || bits > cursor.end - cursor.bit_pos {
            cursor.exhausted = true;
            return PackedByteArray::new();
        }
        let count = (bits + 7) >> 3;
        cursor.bit_pos = (start + count) << 3;
        PackedByteArray::from(&cursor.bytes[start as usize..(start + count) as usize])
    })
}

/// `GSNetReader.take_bits`: a reader over the next `bits` bits, byte-aligned first. Nil when fewer are there.
pub(crate) fn take_bits(reader: &mut Gd<Object>, bits: i64) -> Variant {
    let Some(taken) = body_bytes(reader, bits) else {
        return Variant::nil();
    };
    let taken = taken.to_variant();
    let body = reader.get_script().to_variant().call("new", &[taken]);
    if let Ok(mut body) = body.try_to::<Gd<Object>>() {
        body.set("_end_bits", &bits.to_variant());
    }
    body
}

/// `GSNetStats.note_rtt`.
pub(crate) fn note_rtt(stats: &Gd<Object>, rtt: f64) {
    if rtt > 0.0
        && let Ok(mut samples) = stats.get("_rtt_samples").try_to::<Array<f64>>()
    {
        samples.push(rtt);
        if samples.len() > 128 {
            samples.pop_front();
        }
    }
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
    let (Some(config), Ok(mut native)) = (
        crate::game_frame::obj(interpolator, "config"),
        interpolator
            .get("_native")
            .try_to::<Gd<crate::interp::GSSimInterpolator>>(),
    ) else {
        return;
    };
    crate::gs_net::batch_calls::match_interpolator(interpolator, &config);
    let moved = match (method, args) {
        ("note_arrival", []) => native.bind_mut().note_arrival(),
        ("note_lateness", [tick, received]) => {
            native.bind_mut().note_lateness(tick.to(), received.to())
        }
        _ => false,
    };
    if moved {
        interpolator.call("_log_moved", &[]);
    }
}
