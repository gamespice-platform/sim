//! GameSpice Voice's jitter buffer (`GSVoiceJitter`), playback pump (`GSVoiceManager._pump_playback`) and the
//! router's per-listener loop (`GSVoiceRouter._listeners_for` / `_deliver`).

use std::collections::HashMap;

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

const CHANNEL_TEAM: i64 = 1;
const CHANNEL_PROXIMITY: i64 = 2;
const CHANNEL_CUSTOM: i64 = 3;

/// `GSVoiceRouter`'s flags byte, and where the listener's gain sits in it.
const OFFSET_FLAGS: usize = 1;
const GAIN_SHIFT: u32 = 1;
const GAIN_STEPS: f64 = 127.0;

/// `GSVoicePacket.sequence_delta`: the signed 16-bit distance.
fn sequence_delta(later: i64, earlier: i64) -> i64 {
    let d = (later - earlier) & 0xFFFF;
    if d > 32767 {
        d - 65536
    } else {
        d
    }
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
                .call("decode", &[payload.to_variant(), self.frame_samples.to_variant()])
                .try_to::<PackedFloat32Array>()
                .map(|s| s.as_slice().to_vec())
                .unwrap_or_default(),
        };
        let out = PackedFloat32Array::from(samples.as_slice());
        self.last = samples;
        out
    }

    #[func]
    fn reset(&mut self) {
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
        self.frames.keys().copied().fold(None, |best, seq| match best {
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
}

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
                let at = position_fn.call(&[speaker.to_variant()]);
                if at.get_type() == VariantType::VECTOR3 {
                    if let Some(Ok(mut sink)) = entry.get("sink").map(|s| s.try_to::<Gd<Object>>()) {
                        sink.call("set_position", &[at]);
                    }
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
                    sink.call("write_frame", &[out.to_variant()]);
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

fn flag(entry: &VarDictionary, key: &str) -> bool {
    entry.get(key).is_some_and(|v| v.booleanize())
}

fn number(entry: &VarDictionary, key: &str, or: f64) -> f64 {
    entry
        .get(key)
        .and_then(|v| v.try_to::<f64>().ok())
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

    /// Who hears `speaker` on `channel`, from the router's own properties and hooks. Quieter listeners are
    /// written into its `_gains`.
    #[func]
    fn listeners(&self, router: Gd<Object>, speaker: i64, channel: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimVoiceRouter.listeners");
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
                        out.push(peer.try_to::<i64>().unwrap_or(0));
                    }
                }
            }
            CHANNEL_TEAM => {
                // No way to tell teams apart reaches nobody, never the other team.
                let Some(team) = hook("team_fn") else {
                    return out;
                };
                let own = team.call(&[speaker.to_variant()]);
                for &peer in peers.as_slice() {
                    if peer != speaker && team.call(&[peer.to_variant()]) == own {
                        out.push(peer);
                    }
                }
            }
            CHANNEL_PROXIMITY => {
                let Some(position) = hook("position_fn") else {
                    return out;
                };
                let origin = position.call(&[speaker.to_variant()]);
                let Ok(from) = origin.try_to::<Vector3>() else {
                    return out;
                };
                let value = |name: &str| router.get(name).try_to::<f64>().unwrap_or(0.0);
                let range = value("proximity_range");
                let min_distance = value("proximity_min_distance");
                let falloff = router.get("proximity_falloff").try_to::<i64>().unwrap_or(0);
                let occlusion_gain = value("occlusion_gain");
                let can_hear = hook("can_hear_fn");
                let occlusion = hook("occlusion_fn")
                    .filter(|_| router.get("proximity_occlusion").booleanize());
                let mut gains = router
                    .get("_gains")
                    .try_to::<VarDictionary>()
                    .unwrap_or_default();
                for &peer in peers.as_slice() {
                    if peer == speaker {
                        continue;
                    }
                    let at = position.call(&[peer.to_variant()]);
                    let Ok(to) = at.try_to::<Vector3>() else {
                        continue;
                    };
                    let distance = f64::from(to.distance_to(from));
                    if distance > range {
                        continue;
                    }
                    if let Some(hears) = &can_hear {
                        let asked =
                            [peer.to_variant(), speaker.to_variant(), at.clone(), origin.clone()];
                        if !hears.call(&asked).booleanize() {
                            continue;
                        }
                    }
                    let mut level = Self::proximity_gain(distance, range, min_distance, falloff);
                    if let Some(wall) = &occlusion {
                        if wall.call(&[at.clone(), origin.clone()]).booleanize() {
                            level *= occlusion_gain;
                        }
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

    /// Sends `payload` to each listener, quieter ones patched in a copy.
    #[func]
    fn send(
        &self,
        send_fn: Callable,
        listeners: PackedInt64Array,
        gains: VarDictionary,
        payload: PackedByteArray,
    ) {
        crate::calls::hit("GSSimVoiceRouter.send");
        for &listener in listeners.as_slice() {
            let gain = gains
                .get(listener)
                .and_then(|g| g.try_to::<f64>().ok())
                .unwrap_or(1.0);
            let mut out = payload.clone();
            if gain < 1.0 && out.len() > OFFSET_FLAGS {
                let bits = ((gain * GAIN_STEPS).round() as i64).clamp(1, GAIN_STEPS as i64);
                out[OFFSET_FLAGS] |= (bits << GAIN_SHIFT) as u8;
            }
            send_fn.call(&[listener.to_variant(), out.to_variant()]);
        }
    }
}
