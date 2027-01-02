//! GameSpice Voice's jitter buffer (`GSVoiceJitter`), playback pump (`GSVoiceManager._pump_playback`) and the
//! router's relay (`GSVoiceRouter.relay`) and the capture pump (`GSVoiceManager._pump_capture`).

pub(crate) mod game;
mod look;
pub(crate) mod manager;
pub(crate) mod route;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use crate::any_dict;
use godot::prelude::*;
use gs_sim_audio::voice::{self, Adpcm};

/// Where a jitter buffer's payloads are decoded.
enum Decoder {
    None,
    Adpcm(Adpcm),
    Pcm16,
    /// A codec a game registered: its own `decode` is asked.
    Custom(Gd<Object>),
}

const CHANNEL_ALL: i64 = 0;
const CHANNEL_TEAM: i64 = 1;
const CHANNEL_PROXIMITY: i64 = 2;
const CHANNEL_CUSTOM: i64 = 3;

/// `GSVoiceRouter`'s flags byte, and where the listener's gain sits in it.
const OFFSET_FLAGS: usize = 1;
const OFFSET_SPEAKER: usize = 2;
const OFFSET_SEQUENCE: usize = 6;
const OFFSET_SAMPLE_COUNT: usize = 8;
const OFFSET_CHANNEL: usize = 10;
const OFFSET_CODEC: usize = 11;
const HEADER_BYTES: usize = 12;
const VERSION: u8 = 2;
/// `GSVoicePacket.CODEC_IDS`, their count, and the byte that says a name follows.
const CODEC_IDS: [&str; 2] = ["pcm16", "adpcm"];
const CODEC_COUNT: u8 = 2;
const CODEC_EXTENDED: u8 = 255;
const GAIN_SHIFT: u32 = 1;
const GAIN_STEPS: f64 = 127.0;

/// `GSVoicePacket.sequence_delta`: the signed 16-bit distance.
fn sequence_delta(later: i64, earlier: i64) -> i64 {
    let d = (later - earlier) & 0xFFFF;
    if d > 32767 { d - 65536 } else { d }
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimVoiceJitter {
    #[var]
    target_frames: i64,
    #[var]
    max_frames: i64,
    #[var]
    frame_samples: i64,
    frames: HashMap<i64, PackedByteArray>,
    next: i64,
    highest: i64,
    playing: bool,
    last: Vec<f32>,
    decoder: Decoder,
    /// received, played, late, duplicate, overflow, concealed, reorders.
    stats: [i64; 7],
}

#[godot_api]
impl IRefCounted for GSSimVoiceJitter {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            target_frames: 3,
            max_frames: 20,
            frame_samples: 480,
            frames: HashMap::new(),
            next: -1,
            highest: -1,
            playing: false,
            last: Vec::new(),
            decoder: Decoder::None,
            stats: [0; 7],
        }
    }
}

#[godot_api]
impl GSSimVoiceJitter {
    /// "adpcm" and "pcm16" decode here; anything else is `codec`, asked per frame.
    #[func]
    fn set_decoder(&mut self, stock: StringName, codec: Option<Gd<Object>>) {
        crate::calls::hit("GSSimVoiceJitter.set_decoder");
        self.decoder = match stock.to_string().as_str() {
            "adpcm" => Decoder::Adpcm(Adpcm::default()),
            "pcm16" => Decoder::Pcm16,
            _ => codec.map_or(Decoder::None, Decoder::Custom),
        };
    }

    /// The buffer's decoder for `codec`: the stock ones are decoded here, any other is asked per frame.
    #[func]
    fn set_codec(&mut self, codec: Option<Gd<Object>>) {
        let stock = codec
            .as_ref()
            .and_then(|c| c.get_script())
            .map(
                |script| match script.get_global_name().to_string().as_str() {
                    "GSVoiceCodecAdpcm" => "adpcm",
                    "GSVoiceCodecPcm16" => "pcm16",
                    _ => "",
                },
            )
            .unwrap_or("");
        self.set_decoder(StringName::from(stock), codec);
    }

    /// Takes one packet in. Returns whether it was kept.
    #[func]
    fn push(
        &mut self,
        sequence: i64,
        sample_count: i64,
        starts_talk_spurt: bool,
        payload: PackedByteArray,
    ) -> bool {
        crate::calls::hit("GSSimVoiceJitter.push");
        if sample_count != self.frame_samples {
            return false;
        }
        self.stats[0] += 1;

        // A talk spurt starts a new timeline, or a resumed speaker is all "late".
        if starts_talk_spurt {
            self.reset();
            self.next = sequence;
        }
        if self.next < 0 {
            self.next = sequence;
        }
        if sequence_delta(sequence, self.next) < 0 {
            self.stats[2] += 1;
            return false;
        }
        if self.frames.contains_key(&sequence) {
            self.stats[3] += 1;
            return false;
        }
        if self.highest >= 0 && sequence_delta(sequence, self.highest) < 0 {
            self.stats[6] += 1;
        } else {
            self.highest = sequence;
        }
        self.frames.insert(sequence, payload);

        while self.frames.len() as i64 > self.max_frames {
            // The oldest goes, and the play head passes it: dropping the newest would keep the delay.
            let Some(oldest) = self.oldest() else { break };
            self.frames.remove(&oldest);
            self.stats[4] += 1;
            if sequence_delta(oldest, self.next) >= 0 {
                self.next = (oldest + 1) & 0xFFFF;
            }
        }
        true
    }

    /// Starting takes `target_frames`, continuing takes one.
    #[func]
    fn is_ready(&self) -> bool {
        if self.playing {
            !self.frames.is_empty()
        } else {
            self.frames.len() as i64 >= self.target_frames
        }
    }

    /// The next frame of samples, or empty when there is nothing to play.
    #[func]
    pub(crate) fn pop(&mut self) -> PackedFloat32Array {
        crate::calls::hit("GSSimVoiceJitter.pop");
        if !self.is_ready() {
            if self.playing && self.frames.is_empty() {
                self.playing = false;
            }
            return PackedFloat32Array::new();
        }
        self.playing = true;

        let payload = self.frames.remove(&self.next);
        self.next = (self.next + 1) & 0xFFFF;
        let count = self.frame_samples.max(0) as usize;

        let Some(payload) = payload else {
            // Lost, with later ones here: advance and fade the last frame out.
            self.stats[5] += 1;
            self.last = voice::conceal(&self.last, count);
            return PackedFloat32Array::from(self.last.as_slice());
        };
        self.stats[1] += 1;

        let samples = match &mut self.decoder {
            Decoder::None => return PackedFloat32Array::new(),
            Decoder::Adpcm(adpcm) => adpcm.decode(payload.as_slice(), count),
            Decoder::Pcm16 => voice::pcm_decode(payload.as_slice(), count),
            Decoder::Custom(codec) => codec
                .call(
                    "decode",
                    &[payload.to_variant(), self.frame_samples.to_variant()],
                )
                .try_to::<PackedFloat32Array>()
                .map(|s| s.as_slice().to_vec())
                .unwrap_or_default(),
        };
        let out = PackedFloat32Array::from(samples.as_slice());
        self.last = samples;
        out
    }

    #[func]
    pub(crate) fn reset(&mut self) {
        self.frames.clear();
        self.next = -1;
        self.highest = -1;
        self.playing = false;
        self.last.clear();
        if let Decoder::Adpcm(adpcm) = &mut self.decoder {
            adpcm.reset();
        }
    }

    #[func]
    fn buffered_frames(&self) -> i64 {
        self.frames.len() as i64
    }

    #[func]
    fn is_playing(&self) -> bool {
        self.playing
    }

    #[func]
    fn stat(&self, index: i64) -> i64 {
        self.stats.get(index as usize).copied().unwrap_or(0)
    }
}

impl GSSimVoiceJitter {
    fn oldest(&self) -> Option<i64> {
        self.frames
            .keys()
            .copied()
            .fold(None, |best, seq| match best {
                Some(b) if sequence_delta(seq, b) >= 0 => Some(b),
                _ => Some(seq),
            })
    }
}

/// One manager's playback clock.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVoicePlayback {
    accumulated_ms: f64,
    /// Codec names already refused. A packet names its codec, so without this one client's made-up name costs a
    /// script lookup and a log line per packet.
    refused: RefCell<HashSet<String>>,
}

/// Refused codec names remembered: they come off the wire, so their number is bounded.
const MAX_REFUSED: usize = 64;

#[godot_api]
impl GSSimVoicePlayback {
    /// `GSVoiceManager._pump_playback`: one frame per speaker to their sink, at the rate the frames represent.
    /// `speakers` is the manager's own table. Returns `[[speaker, speaking], ...]` for its signal.
    #[func]
    fn pump(
        &mut self,
        speakers: VarDictionary,
        position_fn: Callable,
        delta: f64,
        frame_ms: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimVoicePlayback.pump");
        let mut changes = VarArray::new();
        let entries: Vec<(i64, VarDictionary)> = speakers
            .iter_shared()
            .filter_map(|(k, v)| Some((k.try_to::<i64>().ok()?, v.try_to::<VarDictionary>().ok()?)))
            .collect();
        if entries.is_empty() || frame_ms <= 0.0 {
            return changes;
        }

        if position_fn.is_valid() {
            for (speaker, entry) in &entries {
                if !flag(entry, "placed") {
                    continue;
                }
                let at = game::speaker(&position_fn, *speaker);
                if at.get_type() == VariantType::VECTOR3
                    && let Some(Ok(mut sink)) = entry.get("sink").map(|s| s.try_to::<Gd<Object>>())
                {
                    manager::position(&mut sink, at.to());
                }
            }
        }

        self.accumulated_ms += delta * 1000.0;
        let mut guard = 0;
        while self.accumulated_ms >= frame_ms && guard < 8 {
            self.accumulated_ms -= frame_ms;
            guard += 1;
            for (speaker, entry) in &entries {
                let mut entry = entry.clone();
                let Some(Ok(mut jitter)) = entry
                    .get("buffer")
                    .map(|j| j.try_to::<Gd<GSSimVoiceJitter>>())
                else {
                    continue;
                };
                let frame = jitter.bind_mut().pop();
                if frame.is_empty() {
                    if flag(&entry, "speaking") {
                        let quiet = number(&entry, "quiet_ms", 0.0) + frame_ms;
                        entry.set("quiet_ms", quiet);
                        // A short gap is a lost packet, not a speaker who stopped.
                        if quiet >= 200.0 {
                            entry.set("speaking", false);
                            changes.push(&varray![*speaker, false].to_variant());
                        }
                    }
                    continue;
                }
                entry.set("quiet_ms", 0.0);
                if !flag(&entry, "speaking") {
                    entry.set("speaking", true);
                    changes.push(&varray![*speaker, true].to_variant());
                }
                let gain = number(&entry, "gain", 1.0);
                let out = if (gain - 1.0).abs() < 0.00001 {
                    frame
                } else {
                    PackedFloat32Array::from(voice::scaled(frame.as_slice(), gain))
                };
                if let Some(Ok(mut sink)) = entry.get("sink").map(|s| s.try_to::<Gd<Object>>()) {
                    manager::write(&mut sink, out);
                }
            }
        }
        // A client that stalled must not then play it all as fast as it can.
        if self.accumulated_ms > frame_ms * 8.0 {
            self.accumulated_ms = 0.0;
        }
        changes
    }
}

#[godot_api(secondary)]
impl GSSimVoicePlayback {
    /// `GSVoiceManager._ensure_speaker`: the speaker's entry in the manager's table, made on first hearing.
    /// Empty when the codec or the playback cannot be had.
    #[func]
    fn ensure_speaker(
        &self,
        mut manager: Gd<Object>,
        speaker: i64,
        codec_id: StringName,
    ) -> VarDictionary {
        crate::calls::hit("GSSimVoicePlayback.ensure_speaker");
        let none = VarDictionary::new();
        let Ok(mut speakers) = manager.get("_speakers").try_to::<VarDictionary>() else {
            return none;
        };
        if let Some(found) = speakers.get(speaker) {
            return found.try_to::<VarDictionary>().unwrap_or(none);
        }
        let name = codec_id.to_string();
        if self.refused.borrow().contains(&name) {
            // Registered since, perhaps: a game may add its codec late.
            let known = object(&manager.get("_codec_script"))
                .is_some_and(|s| any_dict::element(&s.get("_registry")).contains_key(&codec_id));
            if !known {
                return none;
            }
            self.refused.borrow_mut().remove(&name);
        }
        // A codec instance of its own: speakers sharing a stateful decoder both come out as noise.
        let codec = object(&manager.get("_codec_script"))
            .map(|mut s| s.call("instance_for", &[codec_id.to_variant()]))
            .unwrap_or_default();
        if object(&codec).is_none() {
            {
                let mut refused = self.refused.borrow_mut();
                if refused.len() >= MAX_REFUSED {
                    refused.clear();
                }
                refused.insert(name.clone());
            }
            warn(
                &manager,
                "voice.manager",
                "a speaker is using a codec this build does not have",
                speaker,
                "codec",
                name.to_variant(),
            );
            return none;
        }
        let (Some(config), Some(mut jitter_script)) = (
            object(&manager.get("config")),
            object(&manager.get("_jitter_script")),
        ) else {
            return none;
        };
        let frame_samples = frame_samples(&config).to_variant();
        let Some(mut jitter) = object(&jitter_script.call("new", &[frame_samples, codec.clone()]))
        else {
            return none;
        };
        let frame_ms = real(&config, "frame_ms");
        let target = ((real(&config, "jitter_ms") / frame_ms) as i64).max(1);
        jitter.set("target_frames", &target.to_variant());
        let most = ((real(&config, "jitter_max_ms") / frame_ms) as i64).max(target + 1);
        jitter.set("max_frames", &most.to_variant());

        let Some(player_script) = manager
            .get("_sink_player_script")
            .try_to::<Gd<godot::classes::Script>>()
            .ok()
        else {
            return none;
        };
        let factory = manager
            .get("sink_factory")
            .try_to::<Callable>()
            .ok()
            .filter(|c| c.is_valid());
        let sink = if let Some(factory) = factory {
            object(&factory.call(&[speaker.to_variant()]))
        } else {
            let mut root = manager.get("_playback_root");
            if object(&root).is_none()
                && let Some(mut node_ref) = object(&manager.get("playback_root_ref"))
            {
                root = node_ref.call(
                    "resolve_or_null",
                    &[manager.to_variant(), "voice.manager".to_variant()],
                );
                manager.set("_playback_root", &root);
            }
            let mut script = player_script.clone();
            let made = script.call("new", &[root, config.get("sample_rate")]);
            object(&made).map(|mut player| {
                let positional = manager.get("positional_playback").booleanize()
                    && manager
                        .get("speaker_position_fn")
                        .try_to::<Callable>()
                        .is_ok_and(|c| c.is_valid());
                player.set("positional", &positional.to_variant());
                player.set("bus", &manager.get("playback_bus"));
                player.set("max_distance", &config.get("proximity_range"));
                player.set("gain", &config.get("output_gain"));
                player
            })
        };
        let Some(mut sink) = sink else {
            return none;
        };
        let started = sink.call("start", &[]);
        if let Some(started) = object(&started)
            && !started.get("ok").booleanize()
        {
            let why = object(&started.get("error"))
                .map(|e| e.get("message"))
                .unwrap_or_default();
            warn(
                &manager,
                "voice.manager",
                "could not start playback for a speaker",
                speaker,
                "why",
                why,
            );
            return none;
        }
        let mut placed = false;
        let mut at = sink.get_script();
        while let Some(script) = at {
            placed = placed || script.instance_id() == player_script.instance_id();
            at = script.get_base_script();
        }
        let mut entry = VarDictionary::new();
        entry.set("jitter", &jitter);
        entry.set("sink", &sink);
        entry.set("speaking", false);
        entry.set("quiet_ms", 0.0);
        entry.set("buffer", &jitter.get("native"));
        entry.set("placed", placed);
        speakers.set(speaker, &entry);
        entry
    }
}

fn object(value: &Variant) -> Option<Gd<Object>> {
    value.try_to::<Gd<Object>>().ok()
}

/// An int or float property as a float.
/// `GSVoiceConfig.frame_samples`: the samples one frame of speech holds.
fn frame_samples(config: &Gd<Object>) -> i64 {
    (real(config, "sample_rate") * real(config, "frame_ms") / 1000.0).round() as i64
}

fn real(of: &Gd<Object>, name: &str) -> f64 {
    let v = of.get(name);
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
        .unwrap_or(0.0)
}

/// `GSLog.warn` through the owner's `_log_script`, with the speaker and one more field.
fn warn(of: &Gd<Object>, channel: &str, message: &str, speaker: i64, key: &str, value: Variant) {
    let mut fields = VarDictionary::new();
    fields.set("speaker", speaker);
    fields.set(key, &value);
    if let Some(mut log) = object(&of.get("_log_script")) {
        log.call(
            "warn",
            &[
                channel.to_variant(),
                message.to_variant(),
                fields.to_variant(),
            ],
        );
    }
}

#[godot_api(secondary)]
impl GSSimVoiceRouter {
    /// The whole of `GSVoiceRouter.relay`: its counters, signals and `GSResult`.
    #[func]
    fn relay_packet(
        &self,
        mut router: Gd<Object>,
        from_peer: i64,
        bytes: PackedByteArray,
    ) -> Variant {
        crate::calls::hit("GSSimVoiceRouter.relay_packet");
        let Some(mut result) = object(&router.get("_result_script")) else {
            return Variant::nil();
        };
        let refuse = |router: &mut Gd<Object>, counter: &str, why: &str| {
            if !counter.is_empty() {
                bump(router, counter, 1);
            }
            router.emit_signal(
                "speech_refused",
                &[from_peer.to_variant(), why.to_variant()],
            );
        };
        if !router.get("enabled").booleanize() {
            refuse(&mut router, "refused_disabled", "disabled");
            return result.call("success", &[0.to_variant()]);
        }
        let frame = object(&router.get("config")).map(|config| frame_samples(&config));
        let max_samples = frame.map_or(4096, |f| f * 4);
        let out = self.relay(
            router.clone(),
            from_peer,
            bytes.clone(),
            max_samples,
            frame.unwrap_or(-1),
        );
        let at = |i: usize| {
            out.get(i)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0)
        };
        match at(0) {
            1 => {
                refuse(&mut router, "refused_format", "format");
                let Err(why) = Header::check(bytes.as_slice(), max_samples) else {
                    return Variant::nil();
                };
                return result.call(
                    "fail",
                    &[
                        why.code.to_variant(),
                        why.message.to_variant(),
                        why.detail.to_variant(),
                    ],
                );
            }
            2 => {
                refuse(&mut router, "refused_format", "format");
                let detail = format!("{} samples, expected {}", at(1), frame.unwrap_or(-1));
                return result.call(
                    "fail",
                    &[
                        "invalid".to_variant(),
                        "A voice packet is not this server's frame length.".to_variant(),
                        detail.to_variant(),
                    ],
                );
            }
            // A muted sender is not told: it would be told fifty times a second, and could time the mute.
            3 => {
                refuse(&mut router, "refused_muted", "muted");
                return result.call("success", &[0.to_variant()]);
            }
            4 => {
                refuse(&mut router, "refused_rate", "rate");
                return result.call(
                    "fail",
                    &[
                        "forbidden".to_variant(),
                        "A client is sending voice faster than the server relays it.".to_variant(),
                        format!("peer {from_peer}").to_variant(),
                    ],
                );
            }
            _ => {}
        }
        let unset = |name: &str| {
            !router
                .get(name)
                .try_to::<Callable>()
                .is_ok_and(|c| c.is_valid())
        };
        let missing = if at(3) == CHANNEL_TEAM && unset("team_fn") {
            Some("a team packet arrived with no team_fn set")
        } else if at(3) == CHANNEL_PROXIMITY && unset("position_fn") {
            Some("a proximity packet arrived with no position_fn set")
        } else {
            None
        };
        if let Some(message) = missing
            && let Some(mut log) = object(&router.get("_log_script"))
        {
            log.call("warn", &["voice.router".to_variant(), message.to_variant()]);
        }
        let listeners = at(1);
        bump(&mut router, "relayed_packets", 1);
        bump(&mut router, "relayed_bytes", at(2) * listeners);
        router.emit_signal(
            "speech_relayed",
            &[from_peer.to_variant(), listeners.to_variant()],
        );
        result.call("success", &[listeners.to_variant()])
    }
}

fn flag(entry: &VarDictionary, key: &str) -> bool {
    entry.get(key).is_some_and(|v| v.booleanize())
}

fn number(entry: &VarDictionary, key: &str, or: f64) -> f64 {
    // An int Variant does not convert to f64 by itself.
    entry
        .get(key)
        .and_then(|v| {
            v.try_to::<f64>()
                .ok()
                .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
        })
        .unwrap_or(or)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVoiceRouter {}

#[godot_api]
impl GSSimVoiceRouter {
    /// `GSVoiceProximity.gain`: 1 inside `min_distance`, 0 at `radius`, along the falloff curve.
    #[func]
    fn proximity_gain(distance: f64, radius: f64, min_distance: f64, falloff: i64) -> f64 {
        if radius <= 0.0 {
            return 1.0;
        }
        if distance >= radius {
            return 0.0;
        }
        let near = min_distance.clamp(0.0, radius * 0.99);
        if distance <= near {
            return 1.0;
        }
        let t = (distance - near) / (radius - near);
        match falloff {
            1 => {
                // near/d, less its value at the radius, so it lands on zero there.
                let edge = near / radius;
                ((near / distance - edge) / (1.0 - edge)).clamp(0.0, 1.0)
            }
            2 => (1.0 - t) * (1.0 - t),
            _ => 1.0 - t,
        }
    }

    /// `GSVoiceRouter.relay` up to its counters and signals: parse, stamp, mute, rate, resequence, deliver.
    /// Returns `[status, a, b]`: 0 relayed (listeners, payload bytes, channel), 1 malformed, 2 wrong frame
    /// length (its sample count), 3 muted, 4 over rate.
    #[func]
    fn relay(
        &self,
        mut router: Gd<Object>,
        from_peer: i64,
        bytes: PackedByteArray,
        max_samples: i64,
        frame_samples: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimVoiceRouter.relay");
        let Some(head) = Header::read(bytes.as_slice(), max_samples) else {
            return varray![1, 0, 0];
        };
        let channel = stamped_channel(&router, head.channel);
        if let Ok(mut gains) = router.get("_gains").try_to::<VarDictionary>() {
            gains.clear();
        }
        if frame_samples >= 0 && head.samples != frame_samples {
            return varray![2, head.samples, 0];
        }
        if route::muted(&mut router, from_peer) {
            return varray![3, 0, 0];
        }
        if !within_rate(&router, from_peer, bytes.len() as i64) {
            return varray![4, 0, 0];
        }

        // Re-sequenced so a listener sees contiguous numbering per speaker.
        let mut sequences = router
            .get("_sequences")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        let sequence = sequences
            .get(from_peer)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        sequences.set(from_peer, (sequence + 1) & 0xFFFF);

        // The speaker, gain and channel are the server's: whatever the client put there is replaced.
        let mut out = bytes.clone();
        {
            let out = out.as_mut_slice();
            out[OFFSET_FLAGS] &= 1;
            out[OFFSET_SPEAKER..OFFSET_SPEAKER + 4]
                .copy_from_slice(&(from_peer as u32).to_le_bytes());
            out[OFFSET_SEQUENCE..OFFSET_SEQUENCE + 2]
                .copy_from_slice(&(sequence as u16).to_le_bytes());
            out[OFFSET_CHANNEL] = (channel & 0xFF) as u8;
        }

        let listeners = self.listeners(router.clone(), from_peer, channel);
        let send_fn = router
            .get("send_fn")
            .try_to::<Callable>()
            .ok()
            .filter(|c| c.is_valid());
        if let Some(send_fn) = send_fn {
            let gains = router
                .get("_gains")
                .try_to::<VarDictionary>()
                .unwrap_or_default();
            send(&send_fn, &listeners, &gains, &out);
        }
        varray![0, listeners.len() as i64, out.len() as i64, channel]
    }
}

impl GSSimVoiceRouter {
    /// Who hears `speaker` on `channel`, from the router's own properties and hooks. Quieter listeners are
    /// written into its `_gains`.
    fn listeners(&self, router: Gd<Object>, speaker: i64, channel: i64) -> PackedInt64Array {
        let hook = |name: &str| {
            router
                .get(name)
                .try_to::<Callable>()
                .ok()
                .filter(|c| c.is_valid())
        };
        let peers = router
            .get("peers")
            .try_to::<PackedInt64Array>()
            .unwrap_or_default();
        let mut out = PackedInt64Array::new();
        match channel {
            CHANNEL_CUSTOM => {
                let Some(filter) = hook("listener_filter") else {
                    return out;
                };
                let named = filter.call(&[speaker.to_variant()]);
                if let Ok(packed) = named.try_to::<PackedInt64Array>() {
                    return packed;
                }
                if let Ok(list) = named.try_to::<AnyArray>() {
                    for peer in list.iter_shared() {
                        out.push(peer.try_to_relaxed::<i64>().unwrap_or(0));
                    }
                }
            }
            CHANNEL_TEAM => {
                // No way to tell teams apart reaches nobody, never the other team.
                let Some(team) = hook("team_fn") else {
                    return out;
                };
                let own = game::team(&team, speaker);
                for &peer in peers.as_slice() {
                    if peer != speaker && game::team(&team, peer) == own {
                        out.push(peer);
                    }
                }
            }
            CHANNEL_PROXIMITY => {
                let Some(position) = hook("position_fn") else {
                    return out;
                };
                let origin = route::position(&position, speaker);
                let Ok(from) = origin.try_to::<Vector3>() else {
                    return out;
                };
                let value = |name: &str| router.get(name).try_to_relaxed::<f64>().unwrap_or(0.0);
                let range = value("proximity_range");
                let min_distance = value("proximity_min_distance");
                let falloff = router
                    .get("proximity_falloff")
                    .try_to_relaxed::<i64>()
                    .unwrap_or(0);
                let occlusion_gain = value("occlusion_gain");
                let can_hear = hook("can_hear_fn");
                let occlusion =
                    hook("occlusion_fn").filter(|_| router.get("proximity_occlusion").booleanize());
                let mut gains = router
                    .get("_gains")
                    .try_to::<VarDictionary>()
                    .unwrap_or_default();
                for &peer in peers.as_slice() {
                    if peer == speaker {
                        continue;
                    }
                    let at = route::position(&position, peer);
                    let Ok(to) = at.try_to::<Vector3>() else {
                        continue;
                    };
                    let distance = f64::from(to.distance_to(from));
                    if distance > range {
                        continue;
                    }
                    if let Some(hears) = &can_hear {
                        let asked = [
                            peer.to_variant(),
                            speaker.to_variant(),
                            at.clone(),
                            origin.clone(),
                        ];
                        if !route::can_hear(&hears, &asked) {
                            continue;
                        }
                    }
                    let mut level = Self::proximity_gain(distance, range, min_distance, falloff);
                    if let Some(wall) = &occlusion
                        && wall.call(&[at.clone(), origin.clone()]).booleanize()
                    {
                        level *= occlusion_gain;
                    }
                    // Silent after falloff or a wall: not sent.
                    if level <= 0.0 {
                        continue;
                    }
                    if level < 1.0 {
                        gains.set(peer, level);
                    }
                    out.push(peer);
                }
            }
            _ => {
                for &peer in peers.as_slice() {
                    if peer != speaker {
                        out.push(peer);
                    }
                }
            }
        }
        out
    }
}

/// Sends `payload` to each listener, quieter ones patched in a copy.
fn send(
    send_fn: &Callable,
    listeners: &PackedInt64Array,
    gains: &VarDictionary,
    payload: &PackedByteArray,
) {
    for &listener in listeners.as_slice() {
        let gain = gains
            .get(listener)
            .and_then(|g| g.try_to_relaxed::<f64>().ok())
            .unwrap_or(1.0);
        let mut out = payload.clone();
        if gain < 1.0 && out.len() > OFFSET_FLAGS {
            out[OFFSET_FLAGS] |= gain_bits(gain);
        }
        route::send(send_fn, listener, out);
    }
}

/// `GSVoicePacket.gain_bits`.
fn gain_bits(gain: f64) -> u8 {
    if gain >= 1.0 {
        return 0;
    }
    (((gain * GAIN_STEPS).round() as i64).clamp(1, GAIN_STEPS as i64) << GAIN_SHIFT) as u8
}

/// What the router reads of `GSVoicePacket`'s wire header.
struct Header {
    samples: i64,
    channel: i64,
}

/// Why a packet is refused: a `GSError` code, the message and its detail.
struct Refusal {
    code: &'static str,
    message: &'static str,
    detail: String,
}

impl Header {
    /// None for anything `GSVoicePacket.from_bytes` refuses.
    fn read(bytes: &[u8], max_samples: i64) -> Option<Self> {
        Self::check(bytes, max_samples).ok()
    }

    /// Every field bounds-checked: this is attacker-controlled, and a declared sample count must not drive an
    /// allocation. Refused rather than clamped: a clamp would decode it as something.
    fn check(bytes: &[u8], max_samples: i64) -> Result<Self, Refusal> {
        let refuse = |code, message, detail| {
            Err(Refusal {
                code,
                message,
                detail,
            })
        };
        if bytes.len() < HEADER_BYTES {
            return refuse(
                "invalid",
                "A voice packet is shorter than its header.",
                format!("{} bytes", bytes.len()),
            );
        }
        if bytes[0] != VERSION {
            return refuse(
                "unsupported",
                "This voice packet is a format this build does not read.",
                format!("got version {}, expected {VERSION}", bytes[0]),
            );
        }
        let at = OFFSET_SAMPLE_COUNT;
        let samples = i64::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        if samples <= 0 || samples > max_samples {
            return refuse(
                "invalid",
                "A voice packet declares an unreasonable frame length.",
                format!("{samples} samples, limit {max_samples}"),
            );
        }
        let codec = bytes[OFFSET_CODEC];
        if codec == CODEC_EXTENDED {
            let named = bytes
                .get(HEADER_BYTES)
                .is_some_and(|&n| bytes.len() > HEADER_BYTES + usize::from(n));
            if !named {
                return refuse(
                    "invalid",
                    "A voice packet's codec name is truncated.",
                    String::new(),
                );
            }
        } else if codec >= CODEC_COUNT {
            return refuse(
                "invalid",
                "A voice packet names a codec slot that does not exist.",
                format!("slot {codec}"),
            );
        }
        Ok(Self {
            samples,
            channel: i64::from(bytes[OFFSET_CHANNEL]),
        })
    }
}

/// The codec a checked packet names, and where its payload starts.
fn codec_of(raw: &[u8]) -> (StringName, usize) {
    if raw[OFFSET_CODEC] != CODEC_EXTENDED {
        return (
            StringName::from(CODEC_IDS[usize::from(raw[OFFSET_CODEC])]),
            HEADER_BYTES,
        );
    }
    let from = HEADER_BYTES + 1;
    let to = from + usize::from(raw[HEADER_BYTES]);
    let name = String::from_utf8_lossy(&raw[from..to]);
    (StringName::from(name.as_ref()), to)
}

/// The listener's gain in a flags byte.
fn gain_of(flags: u8) -> f64 {
    match flags >> GAIN_SHIFT {
        0 => 1.0,
        steps => f64::from(steps) / GAIN_STEPS,
    }
}

/// The server's channel policy over the one a packet asked for.
fn stamped_channel(router: &Gd<Object>, asked: i64) -> i64 {
    let number = |name: &str| router.get(name).try_to_relaxed::<i64>().unwrap_or(0);
    let flag = |name: &str| router.get(name).booleanize();
    let forced = number("forced_channel");
    if forced >= 0 {
        return forced;
    }
    let default = number("default_channel");
    if !flag("honour_packet_channel") {
        return default;
    }
    // Proximity is the game's mode, and a team or global channel may opt out of it.
    if default == CHANNEL_PROXIMITY
        && ((asked == CHANNEL_TEAM && !flag("team_bypasses_proximity"))
            || (asked == CHANNEL_ALL && !flag("global_bypasses_proximity")))
    {
        return CHANNEL_PROXIMITY;
    }
    asked
}

/// Whether `peer` is within its byte budget, counting this packet. The windows stay on the router.
fn within_rate(router: &Gd<Object>, peer: i64, size: i64) -> bool {
    let per_second = router
        .get("max_bytes_per_second")
        .try_to_relaxed::<i64>()
        .unwrap_or(0);
    if per_second <= 0 {
        return true;
    }
    let window_sec = router
        .get("rate_window_sec")
        .try_to_relaxed::<f64>()
        .unwrap_or(0.0);
    let now = godot::classes::Time::singleton().get_ticks_msec() as i64;
    let mut rates = router
        .get("_rates")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    let window = rates
        .get(peer)
        .and_then(|w| w.try_to::<VarDictionary>().ok());
    let (used, start) = match &window {
        Some(w) => (
            number(w, "bytes", 0.0) as i64,
            number(w, "start", 0.0) as i64,
        ),
        None => (0, now),
    };
    let (used, start) = if now - start >= (window_sec * 1000.0) as i64 {
        (size, now)
    } else {
        (used + size, start)
    };
    let window = vdict! { "bytes" => used, "start" => start };
    rates.set(peer, &window.to_variant());
    used <= (per_second as f64 * window_sec) as i64
}

/// `GSVoiceManager._pump_capture`: the microphone's frames through the gate and the encoder onto the wire.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVoiceCapture {}

#[godot_api]
impl GSSimVoiceCapture {
    #[func]
    fn pump(&self, mut manager: Gd<Object>) {
        crate::calls::hit("GSSimVoiceCapture.pump");
        let object = |of: &Gd<Object>, name: &str| of.get(name).try_to::<Gd<Object>>().ok();
        let (Some(mut source), Some(mut gate), Some(config)) = (
            object(&manager, "source"),
            object(&manager, "gate"),
            object(&manager, "config"),
        ) else {
            return;
        };
        let mut encoder = object(&manager, "_encoder");
        let frame_samples = frame_samples(&config);
        let frame_ms = config
            .get("frame_ms")
            .try_to_relaxed::<f64>()
            .unwrap_or(0.0);
        let codec_id = config.get("codec_id").to_string();

        let mut guard = 0;
        while guard < 16 && manager::has_frame(&mut source, frame_samples) {
            guard += 1;
            let samples = manager::read(&mut source, frame_samples);
            if (samples.len() as i64) < frame_samples {
                break;
            }
            bump(&mut manager, "frames_captured", 1);

            let was_open = gate.get("_open").booleanize();
            let open = evaluate(&mut gate, &samples, frame_ms);
            if open != was_open {
                manager.emit_signal("talking_changed", &[open.to_variant()]);
            }
            if !open {
                // A stateful codec resumed mid-stream after a pause opens with a burst.
                if was_open && let Some(encoder) = encoder.as_mut() {
                    manager::reset(encoder);
                }
                continue;
            }
            let Some(encoder) = encoder.as_mut() else {
                continue;
            };
            let payload = manager::encode(encoder, samples);
            let sequence = manager
                .get("_sequence")
                .try_to_relaxed::<i64>()
                .unwrap_or(0);
            let channel = manager.get("channel").try_to_relaxed::<i64>().unwrap_or(0);
            let spurt = gate.get("_spurt_start").booleanize();
            let bytes = packet(&codec_id, sequence, frame_samples, channel, spurt, &payload);
            manager.set("_sequence", &((sequence + 1) & 0xFFFF).to_variant());

            if let Ok(send_fn) = manager.get("send_fn").try_to::<Callable>()
                && send_fn.is_valid()
            {
                route::capture(&send_fn, bytes.clone());
            }
            bump(&mut manager, "frames_sent", 1);
            bump(&mut manager, "bytes_sent", bytes.len() as i64);
            manager.emit_signal("frame_sent", &[(bytes.len() as i64).to_variant()]);
        }
    }

    /// `GSVoiceGate.evaluate`.
    #[func]
    fn gate(mut gate: Gd<Object>, samples: PackedFloat32Array, delta_ms: f64) -> bool {
        crate::calls::hit("GSSimVoiceCapture.gate");
        evaluate(&mut gate, &samples, delta_ms)
    }

    /// `GSVoicePacket.from_bytes`: fills `packet`. Empty when it parsed, else `[code, message, detail]`.
    #[func]
    fn parse(mut packet: Gd<Object>, bytes: PackedByteArray, max_samples: i64) -> VarArray {
        crate::calls::hit("GSSimVoiceCapture.parse");
        let raw = bytes.as_slice();
        let head = match Header::check(raw, max_samples) {
            Ok(head) => head,
            Err(why) => return varray![why.code, why.message, why.detail.as_str()],
        };
        let flags = raw[OFFSET_FLAGS];
        let speaker = &raw[OFFSET_SPEAKER..OFFSET_SPEAKER + 4];
        let speaker = u32::from_le_bytes([speaker[0], speaker[1], speaker[2], speaker[3]]);
        let sequence = u16::from_le_bytes([raw[OFFSET_SEQUENCE], raw[OFFSET_SEQUENCE + 1]]);
        let (codec, at) = codec_of(raw);
        packet.set("starts_talk_spurt", &(flags & 1 != 0).to_variant());
        packet.set("gain", &gain_of(flags).to_variant());
        packet.set("speaker", &i64::from(speaker).to_variant());
        packet.set("sequence", &i64::from(sequence).to_variant());
        packet.set("sample_count", &head.samples.to_variant());
        packet.set("channel", &head.channel.to_variant());
        packet.set("codec_id", &codec.to_variant());
        packet.set("payload", &PackedByteArray::from(&raw[at..]).to_variant());
        VarArray::new()
    }

    /// `has_frame` of the microphone and the buffer source.
    #[func]
    fn source_has(source: Gd<Object>, count: i64) -> bool {
        manager::stock_has_frame(&source, count)
    }

    /// `read_frame` of the microphone and the buffer source.
    #[func]
    fn source_read(mut source: Gd<Object>, count: i64) -> PackedFloat32Array {
        manager::stock_read(&mut source, count)
    }

    /// `write_frame` of the player and the buffer sink.
    #[func]
    fn sink_write(mut sink: Gd<Object>, frame: PackedFloat32Array) {
        manager::stock_write(&mut sink, &frame);
    }

    /// `GSVoiceSinkPlayer.set_position`.
    #[func]
    fn sink_place(sink: Gd<Object>, at: Vector3) {
        manager::stock_position(&sink, at);
    }
}

/// The push-to-talk or voice-activation state machine, on the gate's own fields.
fn evaluate(gate: &mut Gd<Object>, samples: &PackedFloat32Array, delta_ms: f64) -> bool {
    let level = voice::rms(samples.as_slice());
    gate.set("last_rms", &level.to_variant());
    let was_open = gate.get("_open").booleanize();
    let value = |name: &str| gate.get(name).try_to_relaxed::<f64>().unwrap_or(0.0);
    let threshold = value("activation_rms");
    let ratio = value("release_ratio");
    let hangover = value("hangover_ms");
    let mut left = value("_hangover_left_ms");
    let open = if gate.get("push_to_talk").booleanize() {
        gate.get("_pressed").booleanize()
    } else if was_open {
        // Hysteresis: a lower bar to stay open than to open.
        if level >= threshold * ratio {
            left = hangover;
            true
        } else {
            left -= delta_ms;
            left > 0.0
        }
    } else {
        let open = level >= threshold;
        if open {
            left = hangover;
        }
        open
    };
    gate.set("_hangover_left_ms", &left.to_variant());
    gate.set("_open", &open.to_variant());
    let spurt = open && !was_open;
    gate.set("_spurt_start", &spurt.to_variant());
    if spurt {
        bump(gate, "opened_count", 1);
    }
    open
}

fn bump(object: &mut Gd<Object>, name: &str, by: i64) {
    let now = object.get(name).try_to_relaxed::<i64>().unwrap_or(0);
    object.set(name, &(now + by).to_variant());
}

/// `GSVoicePacket.to_bytes` for a frame this client captured.
fn packet(
    codec: &str,
    sequence: i64,
    samples: i64,
    channel: i64,
    starts: bool,
    payload: &PackedByteArray,
) -> PackedByteArray {
    let index = CODEC_IDS.iter().position(|c| *c == codec);
    let mut out = vec![0u8; HEADER_BYTES];
    out[0] = VERSION;
    out[OFFSET_FLAGS] = u8::from(starts);
    out[OFFSET_SEQUENCE..OFFSET_SEQUENCE + 2].copy_from_slice(&(sequence as u16).to_le_bytes());
    out[OFFSET_SAMPLE_COUNT..OFFSET_SAMPLE_COUNT + 2]
        .copy_from_slice(&(samples as u16).to_le_bytes());
    out[OFFSET_CHANNEL] = (channel & 0xFF) as u8;
    out[OFFSET_CODEC] = index.map_or(CODEC_EXTENDED, |i| i as u8);
    if index.is_none() {
        out.push(codec.len() as u8);
        out.extend_from_slice(codec.as_bytes());
    }
    out.extend_from_slice(payload.as_slice());
    PackedByteArray::from(out)
}
