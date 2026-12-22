//! Voice audio, a frame at a time: the IMA ADPCM and PCM16 codecs, the microphone's downmix and
//! linear resample, the gate's loudness, gains, the faded copy a lost frame plays, and the mono to
//! stereo write. Each is GameSpice Voice's script loop in the script's precision: samples are `f32`
//! in their arrays, every sum and product is `f64`, `round` goes half away from zero.

use crate::{clampf, lerpf};

/// Full scale of both codecs.
const SCALE: f64 = 32767.0;

/// Bytes of decoder state at the head of an ADPCM frame: predictor (`i16`), step index, zero.
const HEAD: usize = 4;

/// IMA's step sizes, fixed by the format.
const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// How a code's magnitude bits move the step index.
const MOVES: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// A sample as a 16-bit step count: clamped, never wrapped.
#[inline]
fn quantise(sample: f32) -> i32 {
    (clampf(sample as f64, -1.0, 1.0) * SCALE).round() as i32
}

#[inline]
fn widen(value: i32) -> f32 {
    (value as f64 / SCALE) as f32
}

/// One stream's predictor and step index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adpcm {
    predictor: i32,
    index: i32,
}

impl Adpcm {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Moves the state by one code: what the encoder predicts and the decoder rebuilds.
    #[inline]
    fn step(&mut self, code: u8) {
        let step = STEPS[self.index as usize];
        let mut delta = step >> 3;
        if code & 4 != 0 {
            delta += step;
        }
        if code & 2 != 0 {
            delta += step >> 1;
        }
        if code & 1 != 0 {
            delta += step >> 2;
        }
        let moved = if code & 8 != 0 {
            self.predictor - delta
        } else {
            self.predictor + delta
        };
        self.predictor = moved.clamp(-32768, 32767);
        self.index = (self.index + MOVES[(code & 7) as usize]).clamp(0, STEPS.len() as i32 - 1);
    }

    #[inline]
    fn code_for(&self, sample: i32) -> u8 {
        let step = STEPS[self.index as usize];
        let mut diff = sample - self.predictor;
        let mut code = 0u8;
        if diff < 0 {
            code = 8;
            diff = -diff;
        }
        if diff >= step {
            code |= 4;
            diff -= step;
        }
        if diff >= step >> 1 {
            code |= 2;
            diff -= step >> 1;
        }
        if diff >= step >> 2 {
            code |= 1;
        }
        code
    }

    /// One frame: the state it starts from, then a nibble a sample, low nibble first.
    pub fn encode(&mut self, samples: &[f32]) -> Vec<u8> {
        let mut out = vec![0u8; HEAD + samples.len().div_ceil(2)];
        out[..2].copy_from_slice(&(self.predictor as i16).to_le_bytes());
        out[2] = self.index as u8;
        for (i, sample) in samples.iter().enumerate() {
            let code = self.code_for(quantise(*sample));
            self.step(code);
            out[HEAD + i / 2] |= if i % 2 == 0 { code } else { code << 4 };
        }
        out
    }

    /// `count` samples of a frame. The state comes from the packet, so one lost frame costs one
    /// frame. A payload that ends early holds its last value; one too short for the state is
    /// silence and leaves the state alone.
    pub fn decode(&mut self, bytes: &[u8], count: usize) -> Vec<f32> {
        if bytes.len() < HEAD {
            return vec![0.0; count];
        }
        self.predictor = i16::from_le_bytes([bytes[0], bytes[1]]) as i32;
        self.index = (bytes[2] as i32).min(STEPS.len() as i32 - 1);
        let payload = &bytes[HEAD..];
        (0..count)
            .map(|i| {
                if let Some(pair) = payload.get(i / 2) {
                    self.step(if i % 2 == 0 { pair & 0x0F } else { pair >> 4 });
                }
                widen(self.predictor)
            })
            .collect()
    }
}

/// Linear 16-bit PCM, little endian.
pub fn pcm_encode(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|s| (quantise(*s) as i16).to_le_bytes())
        .collect()
}

/// `count` samples of linear PCM; a short packet ends in silence.
pub fn pcm_decode(bytes: &[u8], count: usize) -> Vec<f32> {
    let mut out: Vec<f32> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .take(count)
        .map(|b| widen(i16::from_le_bytes([b[0], b[1]]) as i32))
        .collect();
    out.resize(count, 0.0);
    out
}

/// Root mean square of a frame.
pub fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let total: f64 = samples.iter().map(|s| *s as f64 * *s as f64).sum();
    (total / samples.len() as f64).sqrt()
}

/// Stereo frames averaged to mono.
pub fn to_mono(frames: impl Iterator<Item = (f32, f32)>) -> Vec<f32> {
    frames
        .map(|(l, r)| ((l as f64 + r as f64) * 0.5) as f32)
        .collect()
}

/// Mono audio at another rate by linear interpolation; `None` when there is nothing to change.
pub fn resample(samples: &[f32], from_rate: i64, to_rate: i64) -> Option<Vec<f32>> {
    if from_rate == to_rate || samples.is_empty() || from_rate <= 0 || to_rate <= 0 {
        return None;
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let count = (samples.len() as f64 / ratio).floor() as usize;
    let last = samples.len() - 1;
    Some(
        (0..count)
            .map(|i| {
                let position = i as f64 * ratio;
                let low = position.floor() as usize;
                let high = (low + 1).min(last);
                let fraction = position - low as f64;
                lerpf(
                    samples[low.min(last)] as f64,
                    samples[high] as f64,
                    fraction,
                ) as f32
            })
            .collect(),
    )
}

/// A frame at another loudness, unclamped.
pub fn scaled(samples: &[f32], gain: f64) -> Vec<f32> {
    samples.iter().map(|s| (*s as f64 * gain) as f32).collect()
}

/// A frame at another loudness, held inside full scale.
pub fn gained(samples: &[f32], gain: f64) -> Vec<f32> {
    samples
        .iter()
        .map(|s| clampf(*s as f64 * gain, -1.0, 1.0) as f32)
        .collect()
}

/// What plays when a frame never arrived: the last one faded out, or silence without one.
pub fn conceal(last: &[f32], count: usize) -> Vec<f32> {
    if last.len() < count {
        return vec![0.0; count];
    }
    last[..count]
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let fade = 1.0 - (i as f64 / count as f64);
            (*s as f64 * fade * 0.6) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(count: usize) -> Vec<f32> {
        (0..count)
            .map(|i| ((std::f64::consts::TAU * 440.0 * i as f64 / 24000.0).sin() * 0.5) as f32)
            .collect()
    }

    #[test]
    fn adpcm_carries_its_state_and_comes_back() {
        let mut enc = Adpcm::default();
        let mut dec = Adpcm::default();
        let signal = tone(960);
        let first = enc.encode(&signal[..480]);
        assert_eq!(first.len(), 244);
        assert_eq!(&first[..4], &[0, 0, 0, 0]);
        dec.decode(&first, 480);
        assert_eq!(dec, enc);
        let second = enc.encode(&signal[480..]);
        // A decoder that never saw the first frame hears the second one the same.
        let late = Adpcm::default().decode(&second, 480);
        assert_eq!(dec.decode(&second, 480), late);
        let worst = signal[480..]
            .iter()
            .zip(&late)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 0.05, "{worst}");
    }

    #[test]
    fn adpcm_packs_the_low_nibble_first() {
        // Step 7: 32767 is code 7 (index 8 after), then code 7 again.
        let out = Adpcm::default().encode(&[1.0, 1.0, -1.0]);
        assert_eq!(out, vec![0, 0, 0, 0, 0x77, 0x0F]);
    }

    #[test]
    fn a_short_adpcm_payload_holds_and_no_state_is_silence() {
        let mut dec = Adpcm::default();
        let out = dec.decode(&[0, 0, 0, 0, 0x77], 4);
        assert_eq!(out[2], out[1]);
        assert_eq!(out[3], out[1]);
        assert!(out[1] > out[0]);
        let held = dec;
        assert_eq!(dec.decode(&[1, 2, 3], 3), vec![0.0; 3]);
        assert_eq!(dec, held);
        // A step index past the table is the table's last.
        assert_eq!(Adpcm::default().decode(&[0, 0, 255, 0, 0], 1).len(), 1);
    }

    #[test]
    fn pcm_clamps_rounds_away_and_pads() {
        assert_eq!(pcm_encode(&[2.0, -2.0]), vec![0xFF, 0x7F, 0x01, 0x80]);
        let half = (0.5 / 32767.0) as f32;
        assert_eq!(quantise(half * 1.001), 1);
        assert_eq!(quantise(-half * 1.001), -1);
        assert_eq!(pcm_decode(&[0xFF, 0x7F, 9], 3), vec![1.0, 0.0, 0.0]);
        assert_eq!(pcm_decode(&[0xFF, 0x7F, 0x01, 0x80], 1), vec![1.0]);
    }

    #[test]
    fn loudness_and_gains() {
        assert_eq!(rms(&[]), 0.0);
        assert_eq!(rms(&[0.5, -0.5]), 0.5);
        assert_eq!(scaled(&[0.75], 2.0), vec![1.5]);
        assert_eq!(gained(&[0.75, -0.75, 0.25], 2.0), vec![1.0, -1.0, 0.5]);
    }

    #[test]
    fn mono_and_resample() {
        assert_eq!(to_mono([(1.0, 0.0), (0.5, 0.5)].into_iter()), [0.5, 0.5]);
        assert_eq!(resample(&[1.0], 24000, 24000), None);
        assert_eq!(resample(&[], 48000, 24000), None);
        assert_eq!(
            resample(&[0.0, 1.0, 2.0, 3.0], 48000, 24000),
            Some(vec![0.0, 2.0])
        );
        assert_eq!(
            resample(&[0.0, 1.0], 12000, 24000),
            Some(vec![0.0, 0.5, 1.0, 1.0])
        );
    }

    #[test]
    fn a_lost_frame_fades_the_last_one() {
        assert_eq!(conceal(&[1.0], 2), vec![0.0, 0.0]);
        assert_eq!(conceal(&[1.0, 1.0], 2), vec![0.6, 0.3]);
    }
}
