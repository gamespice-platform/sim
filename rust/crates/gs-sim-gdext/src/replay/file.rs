//! `GSSimReplayFile`: a sealed chunk's way into the file and the ring. The 38-byte prefix, the hash chain, the frame,
//! the writer's append and the ring's eviction, on the objects gs-replay's scripts own.

use crate::names::{held, names, read, read_array, write};
use crate::stock::Stock;
use godot::builtin::{vdict, vslice};
use godot::classes::hashing_context::HashType;
use godot::classes::{ClassDb, HashingContext, Script};
use godot::prelude::*;

/// `GSReplayFormat`'s sizes.
const PREFIX: usize = 38;
const HASH: usize = 32;
const INDEX_ENTRY: i64 = 61;
const FOOTER: i64 = 60;
const KEYFRAME: i64 = 1;

static WRITER: Stock = Stock::new(
    "gs_replay_writer.gd",
    &["is_open", "write_chunk", "_store"],
);
static RING: Stock = Stock::new("gs_replay_ring.gd", &["push"]);

thread_local! {
    static RESULT: Option<Gd<Script>> =
        try_load::<Script>("res://addons/gs_core/core/gs_result.gd").ok();
    static LOG: Option<Gd<Script>> =
        try_load::<Script>("res://addons/gs_core/core/gs_log.gd").ok();
    static WEB: Option<Gd<Script>> =
        try_load::<Script>("res://addons/gs_core/core/gs_web.gd").ok();
}

names!(ChunkKeys {
    seq,
    first_tick,
    last_tick,
    count,
    flags,
    compression,
    raw_size,
    stored,
    chain_hash,
});

names!(WriterKeys {
    file = "_file",
    finished = "_finished",
    path,
    max_file_bytes,
    bytes_written = "_bytes_written",
    entries = "_entries",
    prev_hash = "_prev_hash",
    key = "_key",
    first_tick = "_first_tick",
    last_tick = "_last_tick",
    web_sync = "_web_sync",
});

names!(RingKeys {
    chunks = "_chunks",
    bytes = "_bytes",
    dropped = "_dropped_for_bytes",
    window_ticks,
    max_bytes,
});

fn success(value: Variant) -> Variant {
    RESULT.with(|s| {
        s.clone()
            .map_or(Variant::nil(), |mut r| r.call("success", &[value]))
    })
}

/// `code` is one of `GSError.CODE_*`, which are strings.
fn fail(code: &str, message: &str, detail: &str) -> Variant {
    RESULT.with(|s| {
        s.clone().map_or(Variant::nil(), |mut r| {
            r.call("fail", vslice![code, message, detail])
        })
    })
}

/// `GSReplayFormat.digest`: SHA-256, or HMAC-SHA256 under a key, over the joined parts.
fn hash(key: &PackedByteArray, parts: &[&[u8]]) -> PackedByteArray {
    let joined = PackedByteArray::from(parts.concat());
    if !key.is_empty() {
        // By name: a build without the crypto module has no such class.
        return ClassDb::singleton()
            .instantiate("Crypto")
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|mut crypto| {
                crypto
                    .call(
                        "hmac_digest",
                        vslice![HashType::SHA256.ord(), *key, joined],
                    )
                    .try_to()
                    .ok()
            })
            .unwrap_or_default();
    }
    let mut ctx = HashingContext::new_gd();
    let _ = ctx.start(HashType::SHA256);
    if !joined.is_empty() {
        let _ = ctx.update(&joined);
    }
    ctx.finish()
}

/// The bytes before the stored payload, little-endian.
fn prefix(chunk: &Gd<Object>, k: &ChunkKeys, stored: usize) -> Vec<u8> {
    let number = |name: &StringName| read::<i64>(chunk, name);
    let mut out = Vec::with_capacity(PREFIX + stored + HASH);
    out.extend_from_slice(b"CHNK");
    out.extend_from_slice(&(number(&k.seq) as u32).to_le_bytes());
    out.extend_from_slice(&number(&k.first_tick).to_le_bytes());
    out.extend_from_slice(&number(&k.last_tick).to_le_bytes());
    out.extend_from_slice(&(number(&k.count) as u32).to_le_bytes());
    out.push(number(&k.flags) as u8);
    out.push(number(&k.compression) as u8);
    out.extend_from_slice(&(number(&k.raw_size) as u32).to_le_bytes());
    out.extend_from_slice(&(stored as u32).to_le_bytes());
    out
}

fn stored_size(chunk: &Gd<Object>, k: &ChunkKeys) -> i64 {
    read::<PackedByteArray>(chunk, &k.stored).len() as i64
}

fn frame_size(chunk: &Gd<Object>, k: &ChunkKeys) -> i64 {
    (PREFIX + HASH) as i64 + stored_size(chunk, k)
}

/// The chunk as it goes into a file at `seq` after the link `previous`; both, and the new link, land in the chunk.
fn framed(
    chunk: &mut Gd<Object>,
    k: &ChunkKeys,
    seq: i64,
    previous: &PackedByteArray,
    key: &PackedByteArray,
) -> (PackedByteArray, PackedByteArray) {
    write(chunk, &k.seq, seq);
    let stored: PackedByteArray = read(chunk, &k.stored);
    let mut out = prefix(chunk, k, stored.len());
    let link = hash(key, &[previous.as_slice(), &out, stored.as_slice()]);
    write(chunk, &k.chain_hash, link.clone());
    out.extend_from_slice(stored.as_slice());
    out.extend_from_slice(link.as_slice());
    (PackedByteArray::from(out), link)
}

/// Whether `writer` is the script's own class, so its append can run here.
pub(super) fn is_stock_writer(writer: &Gd<Object>) -> bool {
    WRITER.extends(writer) && WRITER.own(writer) == 0
}

pub(super) fn is_stock_ring(ring: &Gd<Object>) -> bool {
    RING.extends(ring) && RING.own(ring) == 0
}

pub(super) fn is_open(writer: &Gd<Object>) -> bool {
    let k = WriterKeys::default();
    held::<Object>(writer, &k.file).is_some() && !read::<bool>(writer, &k.finished)
}

/// `GSReplayWriter.write_chunk`.
pub(super) fn append(writer: &mut Gd<Object>, chunk: &mut Gd<Object>) -> Variant {
    let (k, c) = (WriterKeys::default(), ChunkKeys::default());
    let file = held::<Object>(writer, &k.file).filter(|_| !read::<bool>(writer, &k.finished));
    let Some(mut file) = file else {
        return fail("state", "No replay file is open.", "");
    };
    let entries = read_array(writer, &k.entries);
    let offset = read::<i64>(writer, &k.bytes_written);
    let most = read::<i64>(writer, &k.max_file_bytes);
    if most > 0 {
        let tail = 8 + (entries.len() as i64 + 1) * INDEX_ENTRY + FOOTER;
        if offset + frame_size(chunk, &c) + tail > most {
            let path = writer.get(&k.path).stringify();
            return fail(
                "quota",
                "The replay reached its size limit; the file is finished rather than grown.",
                &format!("{path}: {offset} bytes of {most}"),
            );
        }
    }
    let previous: PackedByteArray = read(writer, &k.prev_hash);
    let key: PackedByteArray = read(writer, &k.key);
    let (bytes, link) = framed(chunk, &c, entries.len() as i64, &previous, &key);
    if !file.call("store_buffer", vslice![bytes]).booleanize() {
        let path = writer.get(&k.path).stringify().to_string();
        return fail("io", "The replay file could not be written.", &path);
    }
    file.call("flush", &[]);
    write(writer, &k.bytes_written, offset + bytes.len() as i64);
    if read::<bool>(writer, &k.web_sync) {
        WEB.with(|s| {
            if let Some(mut web) = s.clone() {
                web.call("sync_filesystem", &[]);
            }
        });
    }
    let first = read::<i64>(chunk, &c.first_tick);
    let last = read::<i64>(chunk, &c.last_tick);
    let entry = vdict! {
        "offset" => offset,
        "first" => first,
        "last" => last,
        "count" => read::<i64>(chunk, &c.count),
        "flags" => read::<i64>(chunk, &c.flags),
        "hash" => &link,
    };
    // The array is the writer's own; the engine's `append` keeps its element type.
    entries.to_variant().call("append", &[entry.to_variant()]);
    write(writer, &k.prev_hash, link);
    if read::<i64>(writer, &k.first_tick) < 0 {
        write(writer, &k.first_tick, first);
    }
    write(writer, &k.last_tick, last);
    success(offset.to_variant())
}

/// `GSReplayRing.push`: keeps `chunk`, then drops what lies before the keyframe that covers the window's start, then
/// what is over the byte ceiling.
pub(super) fn keep(ring: &mut Gd<Object>, chunk: &Gd<Object>) {
    let (k, c) = (RingKeys::default(), ChunkKeys::default());
    let mut chunks = read_array(ring, &k.chunks);
    chunks.to_variant().call("append", &[chunk.to_variant()]);
    let mut bytes = read::<i64>(ring, &k.bytes) + frame_size(chunk, &c);
    let window = read::<i64>(ring, &k.window_ticks);
    let start = read::<i64>(chunk, &c.last_tick) - window;

    let count = chunks.len();
    let mut covering = None;
    // The chunks that begin at or before the window's start.
    let mut before = 0;
    while before < count {
        let Ok(held) = chunks.at(before).try_to::<Gd<Object>>() else {
            break;
        };
        if read::<i64>(&held, &c.first_tick) > start {
            break;
        }
        if read::<i64>(&held, &c.flags) & KEYFRAME != 0 {
            covering = Some(before);
        }
        before += 1;
    }
    // With no keyframe over the window's start, only what the window needs stays.
    let drop = covering.unwrap_or(before.saturating_sub(1));
    let mut drop_front = |bytes: &mut i64| {
        if let Some(gone) = chunks.pop_front().and_then(|v| v.try_to::<Gd<Object>>().ok()) {
            *bytes -= frame_size(&gone, &c);
        }
        chunks.len()
    };
    let mut left = count;
    for _ in 0..drop {
        left = drop_front(&mut bytes);
    }
    let most = read::<i64>(ring, &k.max_bytes);
    let mut dropped = read::<i64>(ring, &k.dropped);
    let before_bytes = dropped;
    while bytes > most && left > 1 {
        left = drop_front(&mut bytes);
        // Said once, then counted: a ring at its ceiling stays there.
        if dropped == 0 {
            debug(
                "replay",
                "ring reached its byte ceiling; the oldest chunks now go first",
                &vdict! { "max_bytes" => most, "window_ticks" => window },
            );
        }
        dropped += 1;
    }
    write(ring, &k.bytes, bytes);
    if dropped != before_bytes {
        write(ring, &k.dropped, dropped);
    }
}

/// `GSLog.debug`, for a rare event.
pub(crate) fn debug(channel: &str, message: &str, fields: &VarDictionary) {
    LOG.with(|s| {
        if let Some(mut log) = s.clone() {
            log.call("debug", vslice![StringName::from(channel), message, *fields]);
        }
    });
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimReplayFile {}

#[godot_api]
impl GSSimReplayFile {
    /// `GSReplayFormat.digest`.
    #[func]
    fn digest(key: PackedByteArray, parts: Array<PackedByteArray>) -> PackedByteArray {
        crate::calls::hit("GSSimReplayFile.digest");
        let parts: Vec<PackedByteArray> = parts.iter_shared().collect();
        let parts: Vec<&[u8]> = parts.iter().map(PackedByteArray::as_slice).collect();
        hash(&key, &parts)
    }

    /// `GSReplayChunk.compute_hash`: the chunk's link after `previous`.
    #[func]
    fn link(chunk: Gd<Object>, previous: PackedByteArray, key: PackedByteArray) -> PackedByteArray {
        crate::calls::hit("GSSimReplayFile.link");
        let k = ChunkKeys::default();
        let stored: PackedByteArray = read(&chunk, &k.stored);
        let head = prefix(&chunk, &k, stored.len());
        hash(&key, &[previous.as_slice(), &head, stored.as_slice()])
    }

    /// `GSReplayWriter.write_chunk`, for a caller in script; the recorder's chunks arrive through the glue.
    #[func]
    fn write_chunk(mut writer: Gd<Object>, mut chunk: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimReplayFile.write_chunk");
        append(&mut writer, &mut chunk)
    }

    /// `GSReplayRing.push`, for a caller in script.
    #[func]
    fn push(mut ring: Gd<Object>, chunk: Gd<Object>) {
        crate::calls::hit("GSSimReplayFile.push");
        keep(&mut ring, &chunk);
    }
}
