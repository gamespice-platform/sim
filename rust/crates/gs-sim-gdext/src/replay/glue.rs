//! `GSSimReplayGlue`: what `GSReplayRecorder` does around the log for every tick and every record, and
//! how a sealed chunk's parts and records become the script's objects. The scripts whose static
//! functions are needed are handed in, so no path into gs-replay is spelled here.

use super::file;
use super::log::GSSimReplayLog;
use crate::names::{held, names, read, write};
use godot::builtin::{VarArray, vdict};
use godot::prelude::*;

const SEALED: i64 = 1;
const BAD_CHANNEL: i64 = 2;
const BACKWARDS: i64 = 3;
const TOO_BIG: i64 = 4;
const HOLDS_OBJECT: i64 = 5;

names!(Keys {
    recording = "_recording",
    log = "_log",
    chunk_ticks,
    chunk_bytes,
    max_record_bytes,
    compression,
    keyframe_fn,
    keyframe_interval_ticks,
    last_keyframe_tick = "_last_keyframe_tick",
    keyframes = "_keyframes",
    refused = "_refused",
    chunks = "_chunks",
    oversize_warned = "_oversize_warned",
    writer,
    ring,
    ok,
    error,
    path,
    success,
    fail,
    create = "new",
    is_open,
    write_chunk,
    finish,
    push,
    file_stopped,
    chunk_sealed,
});

fn fill(mut chunk: Gd<Object>, parts: &VarArray) -> Gd<Object> {
    const FIELDS: [&str; 7] = [
        "first_tick",
        "last_tick",
        "count",
        "flags",
        "compression",
        "raw_size",
        "stored",
    ];
    for (i, field) in FIELDS.iter().enumerate() {
        chunk.set(&StringName::from(*field), &parts.at(i));
    }
    chunk
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimReplayGlue {
    k: Keys,
    recorder: i64,
    results: Option<Gd<Object>>,
    chunk_script: Option<Gd<Object>>,
    warn: Option<Callable>,
}

impl GSSimReplayGlue {
    fn recorder(&self) -> Option<Gd<Object>> {
        Gd::try_from_instance_id(InstanceId::try_from_i64(self.recorder)?).ok()
    }

    fn success(&self, value: &Variant) -> Variant {
        self.results.clone().map_or(Variant::nil(), |mut r| {
            r.call(&self.k.success, std::slice::from_ref(value))
        })
    }

    fn failed(&self, code: &str, message: &str, detail: &str) -> Variant {
        self.results.clone().map_or(Variant::nil(), |mut r| {
            r.call(
                &self.k.fail,
                &[code.to_variant(), message.to_variant(), detail.to_variant()],
            )
        })
    }

    fn not_recording(&self) -> Variant {
        self.failed("state", "Not recording.", "")
    }

    fn add(&self, of: &mut Gd<Object>, name: &StringName) {
        let now = read::<i64>(of, name);
        write(of, name, now + 1);
    }

    fn refuse(&self, of: &mut Gd<Object>, code: &str, message: &str, detail: &str) -> Variant {
        self.add(of, &self.k.refused);
        self.failed(code, message, detail)
    }

    fn backwards(&self, of: &mut Gd<Object>, tick: i64) -> Variant {
        let last = held::<GSSimReplayLog>(of, &self.k.log).map_or(-1, |log| log.bind().last_tick());
        let detail = format!("tick {tick} after {last}");
        self.refuse(of, "invalid", "Replay ticks only move forward.", &detail)
    }

    /// Whether the writer still has its file open.
    fn takes(&self, writer: &mut Gd<Object>) -> bool {
        if file::is_stock_writer(writer) {
            file::is_open(writer)
        } else {
            writer.call(&self.k.is_open, &[]).booleanize()
        }
    }

    /// Hands a freshly sealed chunk to the file and the ring; a class of the game's own is called instead. The log is not borrowed while the
    /// script is called.
    fn deliver(&self, of: &mut Gd<Object>) -> Variant {
        let k = &self.k;
        let parts = held::<GSSimReplayLog>(of, &k.log).map(|mut log| log.bind_mut().take_chunk());
        let (Some(parts), Some(mut script)) = (parts, self.chunk_script.clone()) else {
            return self.success(&Variant::nil());
        };
        if parts.is_empty() {
            return self.success(&Variant::nil());
        }
        let made = script.call(&k.create, &[]).to::<Gd<Object>>();
        let mut sealed = fill(made, &parts);
        let chunk = sealed.to_variant();
        self.add(of, &k.chunks);
        let mut result = self.success(&chunk);
        if let Some(mut writer) = held::<Object>(of, &k.writer)
            && self.takes(&mut writer)
        {
            let wrote = if file::is_stock_writer(&writer) {
                file::append(&mut writer, &mut sealed)
            } else {
                writer.call(&k.write_chunk, std::slice::from_ref(&chunk))
            };
            if !wrote.call("get", &[k.ok.to_variant()]).booleanize() {
                // Finish what is there so the file on disk is complete and verifiable rather
                // than a truncated one that reads like a crash.
                let finished = writer.call(&k.finish, &[]);
                if let Some(warn) = &self.warn {
                    let fields = vdict! {
                        "path" => &writer.get(&k.path),
                        "why" => &wrote.call("get", &[k.error.to_variant()]).stringify(),
                        "finished" => finished.call("get", &[k.ok.to_variant()]).booleanize(),
                    };
                    warn.call(&[
                        StringName::from("replay").to_variant(),
                        "replay file stopped".to_variant(),
                        fields.to_variant(),
                    ]);
                }
                of.emit_signal(&k.file_stopped, std::slice::from_ref(&wrote));
                result = wrote;
            }
        }
        if let Some(mut ring) = held::<Object>(of, &k.ring) {
            if file::is_stock_ring(&ring) {
                file::keep(&mut ring, &sealed);
            } else {
                ring.call(&k.push, std::slice::from_ref(&chunk));
            }
        }
        of.emit_signal(&k.chunk_sealed, &[chunk]);
        result
    }

    /// What a tap's record came to: a sealed chunk is delivered, a refused record counted and explained.
    pub(super) fn taken(
        of: &mut Gd<Object>,
        status: i64,
        tick: i64,
        channel: &StringName,
    ) -> Option<Variant> {
        let glue = of.get("_glue").try_to::<Gd<Self>>().ok()?;
        let result = glue.bind().settle(of, status, tick, channel);
        Some(result)
    }

    fn settle(&self, of: &mut Gd<Object>, status: i64, tick: i64, channel: &StringName) -> Variant {
        let (quota, invalid) = ("quota", "invalid");
        match status {
            SEALED => self.deliver(of),
            BAD_CHANNEL => self.refuse(
                of,
                invalid,
                "That channel name is not available.",
                &format!("'{channel}'"),
            ),
            BACKWARDS => self.backwards(of, tick),
            TOO_BIG => {
                let limit = read::<i64>(of, &self.k.max_record_bytes);
                self.refuse(
                    of,
                    quota,
                    "A replay record is larger than the limit.",
                    &format!("channel {channel} at tick {tick}: limit {limit}"),
                )
            }
            HOLDS_OBJECT => self.refuse(
                of,
                invalid,
                "A replay record holds plain data only.",
                &format!("channel {channel} at tick {tick} carried an object"),
            ),
            _ => self.success(&Variant::nil()),
        }
    }

    fn snapshot(&self, of: &mut Gd<Object>, tick: i64, state: Variant) -> Variant {
        let k = &self.k;
        let Some(mut log) = held::<GSSimReplayLog>(of, &k.log) else {
            return self.success(&Variant::nil());
        };
        let limit = read::<i64>(of, &k.max_record_bytes);
        let compression = read::<i64>(of, &k.compression);
        let status = log.bind_mut().keyframe(tick, state, limit, compression);
        match status {
            BACKWARDS => return self.backwards(of, tick),
            HOLDS_OBJECT => {
                return self.refuse(
                    of,
                    "invalid",
                    "A keyframe holds plain data only.",
                    &format!("tick {tick}"),
                );
            }
            TOO_BIG => {
                // No point trying again every tick: the next one is due a whole interval on.
                write(of, &k.last_keyframe_tick, tick);
                let why = format!("keyframe at tick {tick}: over the limit of {limit} bytes");
                if !read::<bool>(of, &k.oversize_warned) {
                    write(of, &k.oversize_warned, true);
                    if let Some(warn) = &self.warn {
                        let fields = vdict! { "why" => &why.to_variant() };
                        warn.call(&[
                            StringName::from("replay").to_variant(),
                            "keyframe over the record limit; seeking replays from the one before"
                                .to_variant(),
                            fields.to_variant(),
                        ]);
                    }
                }
                return self.refuse(
                    of,
                    "quota",
                    "A replay record is larger than the limit.",
                    &why,
                );
            }
            _ => {}
        }
        write(of, &k.last_keyframe_tick, tick);
        self.add(of, &k.keyframes);
        if status == SEALED {
            self.deliver(of)
        } else {
            self.success(&Variant::nil())
        }
    }

    /// The recorder while it records.
    fn recording(&self) -> Option<Gd<Object>> {
        self.recorder().filter(|r| read(r, &self.k.recording))
    }

    fn put(&self, tick: i64, channel: StringName, value: &Variant, opaque: bool) -> Variant {
        let k = &self.k;
        let Some(mut of) = self.recording() else {
            return self.not_recording();
        };
        let limits = Vector3i::new(
            read::<i64>(&of, &k.chunk_ticks) as i32,
            read::<i64>(&of, &k.chunk_bytes) as i32,
            read::<i64>(&of, &k.max_record_bytes) as i32,
        );
        let compression = read::<i64>(&of, &k.compression);
        let Some(mut log) = held::<GSSimReplayLog>(&of, &k.log) else {
            return self.not_recording();
        };
        let status = if opaque {
            let data = value.try_to::<PackedByteArray>().unwrap_or_default();
            log.bind_mut()
                .record(tick, channel.clone(), data, limits, compression)
        } else {
            log.bind_mut()
                .put_value(tick, channel.clone(), value, limits, compression)
        };
        self.settle(&mut of, status, tick, &channel)
    }
}

#[godot_api]
impl GSSimReplayGlue {
    /// The recorder is not kept alive from here.
    #[func]
    fn serve(
        &mut self,
        recorder: Gd<Object>,
        results: Gd<Object>,
        chunk_script: Gd<Object>,
        warn: Callable,
    ) {
        self.recorder = recorder.instance_id().to_i64();
        self.results = Some(results);
        self.chunk_script = Some(chunk_script);
        self.warn = Some(warn);
    }

    /// `GSReplayRecorder.advance`.
    #[func]
    pub(crate) fn advance(&self, tick: i64) -> Variant {
        crate::calls::hit("GSSimReplayGlue.advance");
        let k = &self.k;
        let Some(mut of) = self.recording() else {
            return self.not_recording();
        };
        let chunk_ticks = read::<i64>(&of, &k.chunk_ticks);
        let compression = read::<i64>(&of, &k.compression);
        let Some(mut log) = held::<GSSimReplayLog>(&of, &k.log) else {
            return self.not_recording();
        };
        let status = log.bind_mut().advance(tick, chunk_ticks, compression);
        if status == BACKWARDS {
            return self.backwards(&mut of, tick);
        }
        let sealed = if status == SEALED {
            self.deliver(&mut of)
        } else {
            self.success(&Variant::nil())
        };
        let interval = read::<i64>(&of, &k.keyframe_interval_ticks);
        let last = read::<i64>(&of, &k.last_keyframe_tick);
        let ask = of
            .get(&k.keyframe_fn)
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid);
        if let Some(ask) = ask
            && interval > 0
            && (last < 0 || tick - last >= interval)
        {
            let state = ask.call(&[tick.to_variant()]);
            let kept = self.snapshot(&mut of, tick, state);
            if !kept.call("get", &[k.ok.to_variant()]).booleanize() {
                return kept;
            }
        }
        sealed
    }

    /// `GSReplayRecorder.record`.
    #[func]
    fn record(&self, tick: i64, channel: StringName, data: PackedByteArray) -> Variant {
        crate::calls::hit("GSSimReplayGlue.record");
        self.put(tick, channel, &data.to_variant(), true)
    }

    /// `GSReplayRecorder.record_value`.
    #[func]
    fn record_value(&self, tick: i64, channel: StringName, value: Variant) -> Variant {
        crate::calls::hit("GSSimReplayGlue.record_value");
        self.put(tick, channel, &value, false)
    }

    /// `GSReplayRecorder.keyframe`.
    #[func]
    fn keyframe(&self, tick: i64, state: Variant) -> Variant {
        crate::calls::hit("GSSimReplayGlue.keyframe");
        match self.recording() {
            Some(mut of) => self.snapshot(&mut of, tick, state),
            None => self.not_recording(),
        }
    }

    /// Seals what is pending and delivers it.
    #[func]
    fn seal(&self) -> Variant {
        crate::calls::hit("GSSimReplayGlue.seal");
        let k = &self.k;
        let Some(mut of) = self.recorder() else {
            return self.success(&Variant::nil());
        };
        let compression = read::<i64>(&of, &k.compression);
        let sealed = held::<GSSimReplayLog>(&of, &k.log)
            .is_some_and(|mut log| log.bind_mut().seal(compression));
        if sealed {
            self.deliver(&mut of)
        } else {
            self.success(&Variant::nil())
        }
    }

    /// `GSReplayChunk.from_parts`: `chunk` with the log's parts written into it.
    #[func]
    fn fill_chunk(chunk: Gd<Object>, parts: VarArray) -> Gd<Object> {
        crate::calls::hit("GSSimReplayGlue.fill_chunk");
        fill(chunk, &parts)
    }

    /// `GSReplayChunk.decode_records` as a `GSResult`; `known` is whether this build reads the chunk's compression.
    #[func]
    fn decode_chunk(
        chunk: Gd<Object>,
        max_raw_bytes: i64,
        known: bool,
        mut results: Gd<Object>,
        record_script: Gd<godot::classes::Script>,
    ) -> Variant {
        crate::calls::hit("GSSimReplayGlue.decode_chunk");
        let number = |name: &str| read::<i64>(&chunk, &StringName::from(name));
        let (seq, raw_size, compression) =
            (number("seq"), number("raw_size"), number("compression"));
        let mut fail = |code: &str, message: &str, detail: String| {
            results.call(
                "fail",
                &[code.to_variant(), message.to_variant(), detail.to_variant()],
            )
        };
        if raw_size > max_raw_bytes {
            return fail(
                "quota",
                "A chunk declares more data than this reader will unpack.",
                format!("chunk {seq}: {raw_size} bytes, limit {max_raw_bytes}"),
            );
        }
        if !known {
            return fail(
                "version",
                "A chunk uses a compression this build does not know.",
                format!("chunk {seq}: mode {compression}"),
            );
        }
        let stored: PackedByteArray = read(&chunk, &StringName::from("stored"));
        let decoded = GSSimReplayLog::decode(
            stored,
            compression,
            raw_size,
            number("count"),
            number("first_tick"),
            record_script,
        );
        if decoded.get_type() == VariantType::STRING {
            return fail(
                "parse",
                "A chunk's records are malformed.",
                format!("chunk {seq}: {decoded}"),
            );
        }
        results.call("success", &[decoded])
    }
}
