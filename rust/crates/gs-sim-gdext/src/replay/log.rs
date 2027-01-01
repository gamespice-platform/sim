//! `GSSimReplayLog`: the records a replay has not sealed yet. Takes a record, says when a chunk is due, and
//! encodes and compresses it; and unpacks a chunk's records for playback.

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::classes::Script;
use godot::global::var_to_bytes;
use godot::prelude::*;

const KEYFRAME_CHANNEL: &str = "keyframe";
const FLAG_VARIANT: i64 = 1 << 0;
const FLAG_KEYFRAME: i64 = 1 << 1;
const CHUNK_KEYFRAME: i64 = 1 << 0;
const COMPRESSION_NONE: i64 = 255;

/// What a record call did: the same numbers `GSReplayRecorder` reads.
const TAKEN: i64 = 0;
const SEALED: i64 = 1;
const BAD_CHANNEL: i64 = 2;
const BACKWARDS: i64 = 3;
const TOO_BIG: i64 = 4;
const HOLDS_OBJECT: i64 = 5;

struct Record {
    tick: i64,
    channel: StringName,
    data: PackedByteArray,
    flags: i64,
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimReplayLog {
    pending: Vec<Record>,
    pending_bytes: i64,
    #[init(val = -1)]
    last_tick: i64,
    records: i64,
    record_bytes: i64,
    /// Sealed chunks not yet taken: `[first, last, count, flags, compression, raw_size, stored]`.
    sealed: Vec<VarArray>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimReplayLog {
    /// Forgets the pending records and the tick order, for a new recording.
    #[func]
    fn clear(&mut self) {
        self.pending.clear();
        self.sealed.clear();
        self.pending_bytes = 0;
        self.last_tick = -1;
    }

    /// One record of opaque bytes. `limits` is (chunk ticks, chunk bytes, largest record).
    #[func]
    pub(super) fn record(
        &mut self,
        tick: i64,
        channel: StringName,
        data: PackedByteArray,
        limits: Vector3i,
        compression: i64,
    ) -> i64 {
        crate::calls::hit("GSSimReplayLog.record");
        self.take(
            Record {
                tick,
                channel,
                data,
                flags: 0,
            },
            limits,
            compression,
        )
    }

    /// One record of a plain-data Variant.
    #[func]
    fn record_value(
        &mut self,
        tick: i64,
        channel: StringName,
        value: Variant,
        limits: Vector3i,
        compression: i64,
    ) -> i64 {
        crate::calls::hit("GSSimReplayLog.record_value");
        self.put_value(tick, channel, &value, limits, compression)
    }

    /// The whole state at `tick`: seals what is pending and begins the next chunk with it.
    #[func]
    pub(super) fn keyframe(
        &mut self,
        tick: i64,
        state: Variant,
        max_record_bytes: i64,
        compression: i64,
    ) -> i64 {
        crate::calls::hit("GSSimReplayLog.keyframe");
        if tick < self.last_tick {
            return BACKWARDS;
        }
        if holds_object(&state, 0) {
            return HOLDS_OBJECT;
        }
        let data = var_to_bytes(&state);
        if data.len() as i64 > max_record_bytes {
            return TOO_BIG;
        }
        let sealed = self.seal(compression);
        self.pending_bytes += data.len() as i64;
        let channel = StringName::from(KEYFRAME_CHANNEL);
        self.pending.push(Record {
            tick,
            channel,
            data,
            flags: FLAG_VARIANT | FLAG_KEYFRAME,
        });
        self.last_tick = tick;
        if sealed { SEALED } else { TAKEN }
    }

    /// The top of a server tick: seals a chunk that has run `chunk_ticks` long.
    #[func]
    pub(super) fn advance(&mut self, tick: i64, chunk_ticks: i64, compression: i64) -> i64 {
        crate::calls::hit("GSSimReplayLog.advance");
        if tick < self.last_tick {
            return BACKWARDS;
        }
        if self
            .pending
            .first()
            .is_some_and(|first| tick - first.tick >= chunk_ticks)
            && self.seal(compression)
        {
            return SEALED;
        }
        TAKEN
    }

    /// Seals the pending records into a chunk; false when there are none.
    #[func]
    pub(super) fn seal(&mut self, compression: i64) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        let chunk = encode_records(&self.pending, compression);
        self.sealed.push(chunk);
        self.pending.clear();
        self.pending_bytes = 0;
        true
    }

    /// The oldest sealed chunk's parts, or an empty array.
    #[func]
    pub(super) fn take_chunk(&mut self) -> VarArray {
        if self.sealed.is_empty() {
            VarArray::new()
        } else {
            self.sealed.remove(0)
        }
    }

    #[func]
    fn pending_count(&self) -> i64 {
        self.pending.len() as i64
    }

    #[func]
    pub(super) fn last_tick(&self) -> i64 {
        self.last_tick
    }

    /// (records, record bytes) taken since the object was made.
    #[func]
    fn totals(&self) -> Vector2i {
        Vector2i::new(self.records as i32, self.record_bytes as i32)
    }

    /// The parts of a chunk holding `records` (`GSReplayRecord`s, tick order, not empty).
    #[func]
    fn encode(records: AnyArray, compression: i64) -> VarArray {
        let records: Vec<Record> = records
            .iter_shared()
            .filter_map(|held| held.try_to::<Gd<RefCounted>>().ok())
            .map(|r| Record {
                tick: r.get("tick").try_to_relaxed().unwrap_or_default(),
                channel: r.get("channel").try_to_relaxed().unwrap_or_default(),
                data: r.get("data").try_to().unwrap_or_default(),
                flags: r.get("flags").try_to().unwrap_or_default(),
            })
            .collect();
        encode_records(&records, compression)
    }

    /// Unpacks a chunk: an array of `record_script` objects, or a String saying what is wrong with it.
    #[func]
    pub(super) fn decode(
        stored: PackedByteArray,
        compression: i64,
        raw_size: i64,
        count: i64,
        first_tick: i64,
        record_script: Gd<Script>,
    ) -> Variant {
        crate::calls::hit("GSSimReplayLog.decode");
        let raw = if compression == COMPRESSION_NONE {
            stored
        } else {
            stored
                .to_variant()
                .call(
                    "decompress",
                    &[raw_size.to_variant(), compression.to_variant()],
                )
                .try_to::<PackedByteArray>()
                .unwrap_or_default()
        };
        if raw.len() as i64 != raw_size {
            return GString::from("did not decompress to the size it declared").to_variant();
        }
        match parse(raw.as_slice(), count, first_tick) {
            Ok(records) => {
                let mut out = VarArray::new();
                for record in records {
                    let mut object = RefCounted::new_gd();
                    object.set_script(&record_script);
                    object.set("tick", &record.tick.to_variant());
                    object.set("channel", &record.channel.to_variant());
                    object.set("data", &record.data.to_variant());
                    object.set("flags", &record.flags.to_variant());
                    out.push(&object.to_variant());
                }
                out.to_variant()
            }
            Err(what) => GString::from(&what).to_variant(),
        }
    }
}

impl GSSimReplayLog {
    /// `record_value` for the taps.
    pub(super) fn put_value(
        &mut self,
        tick: i64,
        channel: StringName,
        value: &Variant,
        limits: Vector3i,
        compression: i64,
    ) -> i64 {
        if holds_object(value, 0) {
            return HOLDS_OBJECT;
        }
        let data = var_to_bytes(value);
        self.take(
            Record {
                tick,
                channel,
                data,
                flags: FLAG_VARIANT,
            },
            limits,
            compression,
        )
    }

    fn take(&mut self, record: Record, limits: Vector3i, compression: i64) -> i64 {
        if record.channel.is_empty() || record.channel == KEYFRAME_CHANNEL {
            return BAD_CHANNEL;
        }
        if record.tick < self.last_tick {
            return BACKWARDS;
        }
        let size = record.data.len() as i64;
        if size > limits.z as i64 {
            return TOO_BIG;
        }
        let full = self.pending.first().is_some_and(|first| {
            record.tick - first.tick >= limits.x as i64
                || self.pending_bytes + size > limits.y as i64
        });
        let sealed = full && self.seal(compression);
        self.last_tick = record.tick;
        self.pending_bytes += size;
        self.records += 1;
        self.record_bytes += size;
        self.pending.push(record);
        if sealed { SEALED } else { TAKEN }
    }
}

/// An Object, Callable, Signal or RID at any depth, which `var_to_bytes` would write as a meaningless id.
pub(super) fn holds_object(value: &Variant, depth: u32) -> bool {
    if depth > 64 {
        return true;
    }
    match value.get_type() {
        VariantType::OBJECT | VariantType::CALLABLE | VariantType::SIGNAL | VariantType::RID => {
            true
        }
        VariantType::ARRAY => value
            .try_to::<AnyArray>()
            .is_ok_and(|a| a.iter_shared().any(|v| holds_object(&v, depth + 1))),
        VariantType::DICTIONARY => value.try_to::<AnyDictionary>().is_ok_and(|d| {
            d.iter_shared()
                .any(|(k, v)| holds_object(&k, depth + 1) || holds_object(&v, depth + 1))
        }),
        _ => false,
    }
}

/// Channel table then records, little-endian as `StreamPeerBuffer` writes them; stored raw when compression
/// does not shrink it.
fn encode_records(records: &[Record], compression: i64) -> VarArray {
    let first_tick = records.first().map_or(0, |r| r.tick);
    let last_tick = records.last().map_or(0, |r| r.tick);
    let flags = match records.first() {
        Some(r) if r.flags & FLAG_KEYFRAME != 0 => CHUNK_KEYFRAME,
        _ => 0,
    };
    let mut names: Vec<&StringName> = Vec::new();
    let mut indices: Vec<u16> = Vec::with_capacity(records.len());
    for r in records {
        let at = names
            .iter()
            .position(|n| **n == r.channel)
            .unwrap_or_else(|| {
                names.push(&r.channel);
                names.len() - 1
            });
        indices.push(at as u16);
    }
    let mut raw: Vec<u8> = Vec::new();
    raw.extend_from_slice(&(names.len() as u16).to_le_bytes());
    for name in names {
        let text = name.to_string();
        raw.extend_from_slice(&(text.len() as u32).to_le_bytes());
        raw.extend_from_slice(text.as_bytes());
    }
    for (r, index) in records.iter().zip(indices) {
        raw.extend_from_slice(&((r.tick - first_tick) as u32).to_le_bytes());
        raw.extend_from_slice(&index.to_le_bytes());
        raw.push(r.flags as u8);
        raw.extend_from_slice(&(r.data.len() as u32).to_le_bytes());
        raw.extend_from_slice(r.data.as_slice());
    }
    let raw = PackedByteArray::from(raw.as_slice());
    let raw_size = raw.len() as i64;
    let mut stored = raw.clone();
    let mut used = COMPRESSION_NONE;
    if compression != COMPRESSION_NONE && !raw.is_empty() {
        let packed = raw
            .to_variant()
            .call("compress", &[compression.to_variant()])
            .try_to::<PackedByteArray>()
            .unwrap_or_default();
        if !packed.is_empty() && packed.len() < raw.len() {
            used = compression;
            stored = packed;
        }
    }
    let mut out = VarArray::new();
    for part in [
        first_tick,
        last_tick,
        records.len() as i64,
        flags,
        used,
        raw_size,
    ] {
        out.push(&part.to_variant());
    }
    out.push(&stored.to_variant());
    out
}

fn read<'a>(bytes: &'a [u8], at: &mut usize, n: usize) -> Option<&'a [u8]> {
    let part = bytes.get(*at..at.checked_add(n)?)?;
    *at += n;
    Some(part)
}

fn number(bytes: &[u8], at: &mut usize, n: usize) -> Option<u64> {
    Some(
        read(bytes, at, n)?
            .iter()
            .rev()
            .fold(0, |value, b| (value << 8) | u64::from(*b)),
    )
}

fn parse(raw: &[u8], count: i64, first_tick: i64) -> Result<Vec<Record>, String> {
    let at = &mut 0;
    let name_count = number(raw, at, 2).ok_or("no channel table")?;
    let mut names: Vec<StringName> = Vec::new();
    for _ in 0..name_count {
        let length = number(raw, at, 4).ok_or("channel table cut short")? as usize;
        let text = read(raw, at, length).ok_or("channel name longer than the chunk")?;
        names.push(StringName::from(&*String::from_utf8_lossy(text)));
    }
    let mut out = Vec::new();
    for i in 0..count {
        let cut = || format!("record {i} cut short");
        let delta = number(raw, at, 4).ok_or_else(cut)? as i64;
        let index = number(raw, at, 2).ok_or_else(cut)? as usize;
        let flags = number(raw, at, 1).ok_or_else(cut)? as i64;
        let size = number(raw, at, 4).ok_or_else(cut)? as usize;
        let channel = names
            .get(index)
            .ok_or_else(|| format!("record {i} names channel {index} of {}", names.len()))?;
        let data =
            read(raw, at, size).ok_or_else(|| format!("record {i} is longer than the chunk"))?;
        out.push(Record {
            tick: first_tick + delta,
            channel: channel.clone(),
            data: PackedByteArray::from(data),
            flags,
        });
    }
    Ok(out)
}
