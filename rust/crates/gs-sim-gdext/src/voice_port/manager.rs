//! Voice capture, playout and packet admission on the engine thread.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::stock::Stock;
use godot::classes::{
    AudioEffectCapture, AudioStreamGeneratorPlayback, Engine, INode, Node, Node3D,
};
type Obj = Gd<Object>;
static MIC: Stock = Stock::new(
    "gs_voice_source_microphone.gd",
    &["is_running", "has_frame", "read_frame"],
);
static BUFFER: Stock = Stock::new(
    "gs_voice_source_buffer.gd",
    &["is_running", "has_frame", "read_frame"],
);
static PLAYER: Stock = Stock::new("gs_voice_sink_player.gd", &["write_frame", "set_position"]);
static RECORD: Stock = Stock::new("gs_voice_sink_buffer.gd", &["write_frame"]);
static ADPCM: Stock = Stock::new("gs_voice_codec_adpcm.gd", &["encode", "reset"]);
static PCM: Stock = Stock::new("gs_voice_codec_pcm16.gd", &["encode", "reset"]);
pub(super) static MANAGER: Stock = Stock::new(
    "gs_voice_manager.gd",
    &[
        "_pump_capture",
        "_pump_playback",
        "_ensure_speaker",
        "is_gagged",
        "receive",
        "set_talking",
        "update_talk",
        "start_capture",
    ],
);
fn stock(hook: &Stock, actor: &Obj, mask: u32) -> bool {
    hook.extends(actor) && hook.own(actor) & mask == 0
}
fn running(source: &mut Obj) -> bool {
    if stock(&MIC, source, 1) || stock(&BUFFER, source, 1) {
        return source.get("_running").booleanize();
    }
    source.call("is_running", &[]).booleanize()
}
fn samples(source: &Obj, key: &str) -> PackedFloat32Array {
    source.get(key).try_to().unwrap_or_default()
}
/// Whether a stock source holds a frame, no hook asked: what `has_frame` of either script forwards to.
pub(super) fn stock_has_frame(source: &Obj, count: i64) -> bool {
    if BUFFER.extends(source) {
        return samples(source, "_pending").len() as i64 >= count
            || (source.get("loop").booleanize() && !samples(source, "_loop_source").is_empty());
    }
    let Ok(capture) = source.get("_capture").try_to::<Gd<AudioEffectCapture>>() else {
        return false;
    };
    if !source.get("_running").booleanize() {
        return false;
    }
    let available = f64::from(capture.get_frames_available()) * real(source, "sample_rate")
        / real(source, "_mix_rate");
    samples(source, "_spill").len() as i64 + available as i64 >= count
}
pub(super) fn has_frame(source: &mut Obj, count: i64) -> bool {
    if stock(&MIC, source, 2) || stock(&BUFFER, source, 2) {
        return stock_has_frame(source, count);
    }
    source.call("has_frame", &[count.to_variant()]).booleanize()
}
fn take(source: &mut Obj, key: &str, all: PackedFloat32Array, count: i64) -> PackedFloat32Array {
    let n = count.max(0) as usize;
    if all.len() < n {
        source.set(key, &all.to_variant());
        return PackedFloat32Array::new();
    }
    let (out, rest) = all.as_slice().split_at(n);
    source.set(key, &PackedFloat32Array::from(rest).to_variant());
    PackedFloat32Array::from(out)
}
/// A stock source's next frame, no hook asked: what `read_frame` of either script forwards to.
pub(super) fn stock_read(source: &mut Obj, count: i64) -> PackedFloat32Array {
    if BUFFER.extends(source) {
        let mut pending = samples(source, "_pending");
        if source.get("loop").booleanize() && (pending.len() as i64) < count {
            pending.extend(samples(source, "_loop_source").as_slice().iter().copied());
        }
        return take(source, "_pending", pending, count);
    }
    let Ok(capture) = source.get("_capture").try_to::<Gd<AudioEffectCapture>>() else {
        return PackedFloat32Array::new();
    };
    if !source.get("_running").booleanize() {
        return PackedFloat32Array::new();
    }
    let mut spill = samples(source, "_spill");
    let available = capture.get_frames_available();
    if available > 0 {
        let frames = capture.get_buffer(available);
        if !frames.is_empty() && !source.get("_native").is_nil() {
            let mono = voice::to_mono(frames.as_slice().iter().map(|v| (v.x, v.y)));
            let wire = voice::resample(
                &mono,
                real(source, "_mix_rate") as i64,
                real(source, "sample_rate") as i64,
            )
            .unwrap_or(mono);
            spill.extend(wire);
        }
    }
    let out = take(source, "_spill", spill, count);
    let gain = real(source, "gain");
    if (gain - 1.0).abs() < 0.00001 || source.get("_native").is_nil() {
        return out;
    }
    PackedFloat32Array::from(voice::gained(out.as_slice(), gain))
}
pub(super) fn read(source: &mut Obj, count: i64) -> PackedFloat32Array {
    if stock(&MIC, source, 4) || stock(&BUFFER, source, 4) {
        return stock_read(source, count);
    }
    source
        .call("read_frame", &[count.to_variant()])
        .try_to()
        .unwrap_or_default()
}
pub(super) fn reset(codec: &mut Obj) {
    if stock(&ADPCM, codec, 2) {
        #[cfg(feature = "audio")]
        if let Ok(mut native) = codec
            .get("_native")
            .try_to::<Gd<crate::voice::GSSimVoice>>()
        {
            native.bind_mut().reset();
        }
    } else if !stock(&PCM, codec, 2) {
        codec.call("reset", &[]);
    }
}
pub(super) fn encode(codec: &mut Obj, frame: PackedFloat32Array) -> PackedByteArray {
    if stock(&PCM, codec, 1) {
        if codec.get("_native").is_nil() {
            return PackedByteArray::new();
        }
        return PackedByteArray::from(voice::pcm_encode(frame.as_slice()));
    }
    #[cfg(feature = "audio")]
    if stock(&ADPCM, codec, 1) {
        let Ok(mut native) = codec
            .get("_native")
            .try_to::<Gd<crate::voice::GSSimVoice>>()
        else {
            return PackedByteArray::new();
        };
        return native.bind_mut().adpcm_encode(frame);
    }
    codec
        .call("encode", &[frame.to_variant()])
        .try_to()
        .unwrap_or_default()
}
/// Moves a stock player sink, no hook asked: what its `set_position` forwards to.
pub(super) fn stock_position(sink: &Obj, at: Vector3) {
    if let Ok(mut player) = sink.get("_player").try_to::<Gd<Node3D>>() {
        player.set_global_position(at);
    }
}
pub(super) fn position(sink: &mut Obj, at: Vector3) {
    if stock(&PLAYER, sink, 2) {
        stock_position(sink, at);
    } else {
        sink.call("set_position", &[at.to_variant()]);
    }
}
/// Writes a frame to a stock sink, no hook asked: what `write_frame` of either script forwards to.
pub(super) fn stock_write(sink: &mut Obj, frame: &PackedFloat32Array) {
    if RECORD.extends(sink) {
        let mut all = samples(sink, "samples");
        all.extend(frame.as_slice().iter().copied());
        let max = real(sink, "max_samples") as usize;
        if max > 0 && all.len() > max {
            all = PackedFloat32Array::from(&all.as_slice()[all.len() - max..]);
        }
        sink.set("samples", &all.to_variant());
        bump(sink, "frames_written", 1);
        return;
    }
    let Ok(mut player) = sink
        .get("_playback")
        .try_to::<Gd<AudioStreamGeneratorPlayback>>()
    else {
        return;
    };
    // push_buffer drops what does not fit and says nothing, so the room is checked first.
    if !sink.get("_running").booleanize()
        || player.get_frames_available() < frame.len() as i32
        || sink.get("_native").is_nil()
    {
        return;
    }
    // Mono to both channels: panning is the 3D player's business.
    let mixed: PackedVector2Array = voice::gained(frame.as_slice(), real(sink, "gain"))
        .into_iter()
        .map(|v| Vector2::new(v, v))
        .collect();
    player.push_buffer(&mixed);
}
pub(super) fn write(sink: &mut Obj, frame: PackedFloat32Array) {
    if stock(&PLAYER, sink, 1) || stock(&RECORD, sink, 1) {
        stock_write(sink, &frame);
    } else {
        sink.call("write_frame", &[frame.to_variant()]);
    }
}
pub(super) fn speakers(manager: &Obj) -> VarDictionary {
    manager.get("_speakers").try_to().unwrap_or_default()
}
fn entry(manager: &Obj, speaker: i64) -> VarDictionary {
    speakers(manager)
        .get(speaker)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn buffer(row: &VarDictionary) -> Option<Gd<GSSimVoiceJitter>> {
    row.get("buffer")?.try_to().ok()
}
pub(super) fn discard(manager: &Obj, peer: i64) {
    if let Some(mut jitter) = buffer(&entry(manager, peer)) {
        jitter.bind_mut().reset();
    }
}
pub(super) fn mark(manager: &Obj, key: &str, peer: i64, on: bool) {
    let set = manager.get(key);
    if on {
        set.call("set", &[peer.to_variant(), true.to_variant()]);
    } else {
        set.call("erase", &[peer.to_variant()]);
    }
}
pub(super) fn has(manager: &Obj, key: &str, peer: i64) -> bool {
    manager
        .get(key)
        .try_to::<godot::builtin::AnyDictionary>()
        .is_ok_and(|set| set.contains_key(peer))
}
pub(crate) fn mute(manager: &Obj, peer: i64, on: bool) {
    mark(manager, "local_mutes", peer, on);
    if on {
        discard(manager, peer);
    }
}
pub(super) fn gag(manager: &Obj, peer: i64, on: bool) {
    mark(manager, "gagged", peer, on);
    mark(manager, "ungagged", peer, !on);
    if on {
        discard(manager, peer);
    }
}
pub(super) fn gagged(manager: &Obj, peer: i64) -> bool {
    has(manager, "gagged", peer)
        || (manager.get("gag_default").booleanize() && !has(manager, "ungagged", peer))
}
fn ensure(manager: &Obj, peer: i64, codec: StringName) -> VarDictionary {
    if let Ok(playback) = manager.get("_playback").try_to::<Gd<GSSimVoicePlayback>>() {
        return playback.bind().ensure_speaker(manager.clone(), peer, codec);
    }
    VarDictionary::new()
}
pub(crate) fn receive(manager: &mut Obj, bytes: PackedByteArray) -> bool {
    if !stock(&MANAGER, manager, 16) {
        return manager.call("receive", &[bytes.to_variant()]).booleanize();
    }
    admit(manager, bytes)
}
fn admit(manager: &mut Obj, bytes: PackedByteArray) -> bool {
    let Some(config) = object(&manager.get("config")) else {
        return false;
    };
    let raw = bytes.as_slice();
    let Some(head) = Header::read(raw, frame_samples(&config) * 4) else {
        return false;
    };
    bump(manager, "frames_received", 1);
    bump(manager, "bytes_received", raw.len() as i64);
    if !manager.get("server_enabled").booleanize() {
        return true;
    }
    let peer = i64::from(u32::from_le_bytes(
        raw[OFFSET_SPEAKER..OFFSET_SPEAKER + 4].try_into().unwrap(),
    ));
    if has(manager, "local_mutes", peer) {
        return true;
    }
    let blocked = if MANAGER.own(manager) & 8 == 0 {
        gagged(manager, peer)
    } else {
        manager.call("is_gagged", &[peer.to_variant()]).booleanize()
    };
    if blocked {
        return true;
    }
    let (codec, at) = codec_of(raw);
    let mut row = if MANAGER.own(manager) & 4 == 0 {
        ensure(manager, peer, codec)
    } else {
        manager
            .call("_ensure_speaker", &[peer.to_variant(), codec.to_variant()])
            .try_to()
            .unwrap_or_default()
    };
    if row.is_empty() {
        return false;
    }
    let flags = raw[OFFSET_FLAGS];
    row.set("gain", gain_of(flags));
    if let Some(mut jitter) = buffer(&row) {
        let sequence = i64::from(u16::from_le_bytes([
            raw[OFFSET_SEQUENCE],
            raw[OFFSET_SEQUENCE + 1],
        ]));
        let starts = flags & 1 != 0;
        if starts
            && let Some(j) = row.get("jitter").and_then(|v| object(&v))
            && let Some(mut codec) = object(&j.get("codec"))
        {
            reset(&mut codec);
        }
        jitter.bind_mut().push(
            sequence,
            head.samples,
            starts,
            PackedByteArray::from(&raw[at..]),
        );
    }
    true
}
fn capture(manager: &Obj) {
    if !manager.get("_capturing").booleanize() {
        return;
    }
    if let Some(mut source) = object(&manager.get("source"))
        && running(&mut source)
        && let Ok(pump) = manager.get("_capture").try_to::<Gd<GSSimVoiceCapture>>()
    {
        pump.bind().pump(manager.clone());
    }
}
fn playback(manager: &mut Obj, delta: f64) {
    let rows = speakers(manager);
    if rows.is_empty() {
        return;
    }
    let Some(config) = object(&manager.get("config")) else {
        return;
    };
    let Ok(mut pump) = manager.get("_playback").try_to::<Gd<GSSimVoicePlayback>>() else {
        return;
    };
    let position = if manager.get("positional_playback").booleanize() {
        manager
            .get("speaker_position_fn")
            .try_to()
            .unwrap_or_else(|_| Callable::invalid())
    } else {
        Callable::invalid()
    };
    let changes = pump
        .bind_mut()
        .pump(rows, position, delta, real(&config, "frame_ms"));
    for v in changes.iter_shared() {
        let row = v.to::<VarArray>();
        manager.emit_signal("speaker_changed", &[row.at(0), row.at(1)]);
    }
}
pub(crate) fn talk(manager: &mut Obj, pressed: bool) {
    if !stock(&MANAGER, manager, 32) {
        manager.call("set_talking", &[pressed.to_variant()]);
    } else {
        pressed_key(manager, pressed);
    }
}
fn pressed_key(manager: &Obj, pressed: bool) {
    if let Some(mut gate) = object(&manager.get("gate")) {
        let held = pressed && manager.get("server_enabled").booleanize();
        gate.set("_pressed", &held.to_variant());
    }
}
pub(crate) fn update(manager: &mut Obj, held: bool) -> Variant {
    if !stock(&MANAGER, manager, 64) {
        return manager.call("update_talk", &[held.to_variant()]);
    }
    refused(manager, held)
}
/// `update_talk` for a script, which is given a result to read.
fn update_talk(manager: &mut Obj, held: bool) -> Variant {
    let Some(mut result) = object(&manager.get("_result_script")) else {
        return Variant::nil();
    };
    let refused = refused(manager, held);
    if !refused.is_nil() {
        return refused;
    }
    let on = held && manager.get("server_enabled").booleanize();
    result.call("success", &[on.to_variant()])
}
/// Follows the key. Answers what the microphone said when it did not start, else null.
fn refused(manager: &mut Obj, held: bool) -> Variant {
    if !manager.get("server_enabled").booleanize() {
        if object(&manager.get("gate")).is_some_and(|gate| gate.get("_open").booleanize()) {
            talk(manager, false);
        }
        return Variant::nil();
    }
    if held
        && !manager.get("_capturing").booleanize()
        && !manager.get("_capture_refused").booleanize()
    {
        // Opening the microphone is a consent and device setup event.
        let started = manager.call("start_capture", &[]);
        if object(&started).is_some_and(|status| !status.get("ok").booleanize()) {
            manager.set("_capture_refused", &true.to_variant());
            return started;
        }
    }
    if !held {
        manager.set("_capture_refused", &false.to_variant());
    }
    talk(manager, held);
    Variant::nil()
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimVoiceManager {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimVoiceManager {
    fn process(&mut self, delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let mut manager = self.to_gd().upcast::<Object>();
        let hooks = MANAGER.own(&manager);
        if hooks & 1 == 0 {
            capture(&manager);
        } else {
            manager.call("_pump_capture", &[delta.to_variant()]);
        }
        if hooks & 2 == 0 {
            playback(&mut manager, delta);
        } else {
            manager.call("_pump_playback", &[delta.to_variant()]);
        }
    }
}
#[godot_api]
impl GSSimVoiceManager {
    #[func(gd_self)]
    fn _pump_capture(this: Gd<Self>, _delta: f64) {
        capture(&this.upcast());
    }
    #[func(gd_self)]
    fn _pump_playback(this: Gd<Self>, delta: f64) {
        playback(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn _ensure_speaker(this: Gd<Self>, speaker: i64, codec_id: StringName) -> VarDictionary {
        ensure(&this.upcast(), speaker, codec_id)
    }
    #[func(gd_self)]
    fn receive(this: Gd<Self>, bytes: PackedByteArray) -> bool {
        admit(&mut this.upcast(), bytes)
    }
    #[func(gd_self)]
    fn set_local_mute(this: Gd<Self>, speaker: i64, muted: bool) {
        mute(&this.upcast(), speaker, muted);
    }
    #[func(gd_self)]
    fn set_gag(this: Gd<Self>, speaker: i64, on: bool) {
        gag(&this.upcast(), speaker, on);
    }
    #[func(gd_self)]
    fn is_gagged(this: Gd<Self>, speaker: i64) -> bool {
        gagged(&this.upcast(), speaker)
    }
    #[func(gd_self)]
    fn is_locally_muted(this: Gd<Self>, speaker: i64) -> bool {
        has(&this.upcast(), "local_mutes", speaker)
    }
    #[func(gd_self)]
    fn set_speaker_position(this: Gd<Self>, speaker: i64, at: Vector3) {
        if let Some(mut sink) = entry(&this.upcast(), speaker)
            .get("sink")
            .and_then(|v| object(&v))
            && PLAYER.extends(&sink)
        {
            position(&mut sink, at);
        }
    }
    #[func(gd_self)]
    fn active_speakers(this: Gd<Self>) -> PackedInt64Array {
        speakers(&this.upcast())
            .iter_shared()
            .filter_map(|(k, v)| flag(&v.to(), "speaking").then(|| k.to::<i64>()))
            .collect()
    }
    #[func(gd_self)]
    fn is_talking(this: Gd<Self>) -> bool {
        object(&this.upcast::<Object>().get("gate"))
            .is_some_and(|gate| gate.get("_open").booleanize())
    }
    #[func(gd_self)]
    fn is_capturing(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("_capturing").booleanize()
    }
    #[func(gd_self)]
    fn input_level(this: Gd<Self>) -> f64 {
        object(&this.upcast::<Object>().get("gate")).map_or(0.0, |gate| real(&gate, "last_rms"))
    }
    #[func(gd_self)]
    fn update_talk(this: Gd<Self>, held: bool) -> Variant {
        update_talk(&mut this.upcast(), held)
    }
    #[func(gd_self)]
    fn set_talking(this: Gd<Self>, pressed: bool) {
        pressed_key(&this.upcast(), pressed);
    }
}
