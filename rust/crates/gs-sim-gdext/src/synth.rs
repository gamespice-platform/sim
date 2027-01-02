//! gs-audio's synth bank: `GSSimSynth.bake` bakes one voice, `GSSimSynthEntry` is a bank entry baked
//! a slice per frame (`gs_audio_synth_lazy.gd` extends it). The samples are `gs-sim-audio::synth`.

use godot::classes::{AudioStream, AudioStreamWav, ResourceLoader, Time, audio_stream_wav::Format};
use godot::prelude::*;
use gs_sim_audio::synth::Voice;
use gs_sim_weapon::shot;

/// Samples baked between two clock reads.
const CHUNK: i64 = 512;

/// Frames in a bake `seconds` long, clamped as the recipes document.
fn frames_for(seconds: f64, rate: i64) -> i64 {
    ((seconds.clamp(0.005, 4.0) * rate as f64) as i64).max(1)
}

/// 16-bit little-endian mono as a stream.
fn wav_of(data: &PackedByteArray, rate: i64) -> Gd<AudioStreamWav> {
    let mut stream = AudioStreamWav::new_gd();
    stream.set_format(Format::FORMAT_16_BITS);
    stream.set_mix_rate(rate as i32);
    stream.set_stereo(false);
    stream.set_data(data);
    stream
}

/// Samples `start..end` of `voice` into `data`; the phase the next slice starts from.
fn fill(
    voice: &Voice,
    data: &mut PackedByteArray,
    start: i64,
    end: i64,
    phase: f64,
    salt: i64,
) -> f64 {
    let (from, to) = voice.noise_key();
    voice.fill(data.as_mut_slice(), start, end, phase, |index| {
        shot::unit_from(shot::mix4(index, salt, from, to))
    })
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
struct GSSimSynth;

#[godot_api]
impl GSSimSynth {
    /// One whole voice: `recipe` is `[from_hz, to_hz, seconds, amplitude, noise, attack]`; `salt` picks
    /// the noise. Silent when the recipe is not six numbers.
    #[func]
    fn bake(recipe: PackedFloat64Array, salt: i64, rate: i64) -> Gd<AudioStreamWav> {
        crate::calls::hit("GSSimSynth.bake");
        let frames = frames_for(recipe.get(2).unwrap_or(0.0), rate);
        let mut data = PackedByteArray::new();
        data.resize(frames as usize * 2);
        if let Some(voice) = Voice::new(recipe.as_slice(), frames, rate as f64) {
            fill(&voice, &mut data, 0, frames, 0.0, salt);
        }
        wav_of(&data, rate)
    }

    /// Bakes the entries of `queue` in order for at most `usec` of this frame (negative: all of them),
    /// dropping each finished one from the front. True once the queue is empty.
    #[func]
    fn bake_queue(mut queue: VarArray, usec: i64) -> bool {
        crate::calls::hit("GSSimSynth.bake_queue");
        let clock = Time::singleton();
        let deadline = (usec >= 0).then(|| clock.get_ticks_usec() + usec as u64);
        let mut finished = 0;
        for entry in queue.iter_shared() {
            if let Ok(mut entry) = entry.try_to::<Gd<GSSimSynthEntry>>() {
                entry.bind_mut().advance(deadline);
                if entry.bind().stream.is_none() {
                    break;
                }
            }
            finished += 1;
            if deadline.is_some_and(|at| clock.get_ticks_usec() >= at) {
                break;
            }
        }
        for _ in 0..finished {
            queue.pop_front();
        }
        queue.is_empty()
    }
}

/// One synth bank entry not baked yet. The oscillator phase carries across slices, so the bytes are the
/// one-shot bake's.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct GSSimSynthEntry {
    /// The stock recording that stands in when it exists, or empty.
    stock: GString,
    recipe: PackedFloat64Array,
    salt: i64,
    rate: i64,
    data: PackedByteArray,
    frames: i64,
    done: i64,
    phase: f64,
    stream: Option<Gd<AudioStream>>,
}

impl GSSimSynthEntry {
    fn advance(&mut self, deadline: Option<u64>) {
        if self.stream.is_some() {
            return;
        }
        if self.frames == 0 {
            if !self.stock.is_empty() && ResourceLoader::singleton().exists(&self.stock) {
                self.stream = godot::tools::try_load::<AudioStream>(&self.stock).ok();
                if self.stream.is_some() {
                    return;
                }
            }
            self.frames = frames_for(self.recipe.get(2).unwrap_or(0.0), self.rate);
            self.data.resize(self.frames as usize * 2);
        }
        let Some(voice) = Voice::new(self.recipe.as_slice(), self.frames, self.rate as f64) else {
            self.done = self.frames;
            self.close();
            return;
        };
        while self.done < self.frames {
            let end = self.frames.min(self.done + CHUNK);
            self.phase = fill(
                &voice,
                &mut self.data,
                self.done,
                end,
                self.phase,
                self.salt,
            );
            self.done = end;
            if deadline.is_some_and(|at| Time::singleton().get_ticks_usec() >= at) {
                break;
            }
        }
        if self.done >= self.frames {
            self.close();
        }
    }

    fn close(&mut self) {
        self.stream = Some(wav_of(&self.data, self.rate).upcast());
        self.data = PackedByteArray::new();
    }
}

#[godot_api]
impl GSSimSynthEntry {
    /// Names what to bake; nothing is baked here.
    #[func]
    fn describe(&mut self, stock: GString, recipe: PackedFloat64Array, salt: i64, rate: i64) {
        crate::calls::hit("GSSimSynthEntry.describe");
        self.stock = stock;
        self.recipe = recipe;
        self.salt = salt;
        self.rate = rate;
    }

    /// The baked stream, finishing the bake now if the frames have not.
    #[func]
    fn resolve(&mut self) -> Option<Gd<AudioStream>> {
        crate::calls::hit("GSSimSynthEntry.resolve");
        self.advance(None);
        self.stream.clone()
    }

    /// True once baked.
    #[func]
    fn is_baked(&self) -> bool {
        crate::calls::hit("GSSimSynthEntry.is_baked");
        self.stream.is_some()
    }
}
