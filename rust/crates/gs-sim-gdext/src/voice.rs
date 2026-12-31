//! `GSSimVoice`: GameSpice Voice's per-sample loops (`gs_sim_audio::voice`), one frame a call. An instance is one
//! stream: it owns the ADPCM predictor of its encoder or decoder.

use godot::prelude::*;
use gs_sim_audio::voice::{self, Adpcm};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVoice {
    adpcm: Adpcm,
}

fn sized(count: i64) -> usize {
    count.max(0) as usize
}

#[godot_api]
impl GSSimVoice {
    /// Forgets the stream: a new talk spurt or speaker.
    #[func]
    pub(crate) fn reset(&mut self) {
        crate::calls::hit("GSSimVoice.reset");
        self.adpcm.reset();
    }

    /// `GSVoiceCodecAdpcm.encode`.
    #[func]
    pub(crate) fn adpcm_encode(&mut self, samples: PackedFloat32Array) -> PackedByteArray {
        crate::calls::hit("GSSimVoice.adpcm_encode");
        PackedByteArray::from(self.adpcm.encode(samples.as_slice()))
    }

    /// `GSVoiceCodecAdpcm.decode`.
    #[func]
    fn adpcm_decode(&mut self, bytes: PackedByteArray, count: i64) -> PackedFloat32Array {
        crate::calls::hit("GSSimVoice.adpcm_decode");
        PackedFloat32Array::from(self.adpcm.decode(bytes.as_slice(), sized(count)))
    }

    /// `GSVoiceCodecPcm16.encode`.
    #[func]
    pub(crate) fn pcm_encode(&self, samples: PackedFloat32Array) -> PackedByteArray {
        crate::calls::hit("GSSimVoice.pcm_encode");
        PackedByteArray::from(voice::pcm_encode(samples.as_slice()))
    }

    /// `GSVoiceCodecPcm16.decode`.
    #[func]
    fn pcm_decode(&self, bytes: PackedByteArray, count: i64) -> PackedFloat32Array {
        crate::calls::hit("GSSimVoice.pcm_decode");
        PackedFloat32Array::from(voice::pcm_decode(bytes.as_slice(), sized(count)))
    }

    /// `GSVoiceGate.rms`.
    #[func]
    fn rms(&self, samples: PackedFloat32Array) -> f64 {
        crate::calls::hit("GSSimVoice.rms");
        voice::rms(samples.as_slice())
    }

    /// `GSVoiceSource.to_mono`, then `resample`: what a microphone captured, at the wire's rate.
    #[func]
    fn captured(
        &self,
        frames: PackedVector2Array,
        from_rate: i64,
        to_rate: i64,
    ) -> PackedFloat32Array {
        crate::calls::hit("GSSimVoice.captured");
        let mono = voice::to_mono(frames.as_slice().iter().map(|f| (f.x, f.y)));
        let out = voice::resample(&mono, from_rate, to_rate).unwrap_or(mono);
        PackedFloat32Array::from(out)
    }

    /// The microphone's gain, held inside full scale.
    #[func]
    fn gained(&self, samples: PackedFloat32Array, gain: f64) -> PackedFloat32Array {
        crate::calls::hit("GSSimVoice.gained");
        PackedFloat32Array::from(voice::gained(samples.as_slice(), gain))
    }

    /// `GSVoiceJitter._conceal`: what plays when a frame was lost, faded from the last one.
    #[func]
    fn conceal(&self, last: PackedFloat32Array, count: i64) -> PackedFloat32Array {
        crate::calls::hit("GSSimVoice.conceal");
        PackedFloat32Array::from(voice::conceal(last.as_slice(), sized(count)))
    }

    /// `GSVoiceSinkPlayer.write_frame`: a frame at the sink's gain, held inside full scale, on both channels.
    #[func]
    fn stereo(&self, samples: PackedFloat32Array, gain: f64) -> PackedVector2Array {
        crate::calls::hit("GSSimVoice.stereo");
        voice::gained(samples.as_slice(), gain)
            .into_iter()
            .map(|v| Vector2::new(v, v))
            .collect()
    }

    /// `GSVoiceManager._scaled`.
    #[func]
    fn scaled(&self, samples: PackedFloat32Array, gain: f64) -> PackedFloat32Array {
        crate::calls::hit("GSSimVoice.scaled");
        PackedFloat32Array::from(voice::scaled(samples.as_slice(), gain))
    }
}
