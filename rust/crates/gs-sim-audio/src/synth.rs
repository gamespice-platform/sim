//! `GSAudioSynth._fill`: a pitched sweep crossfaded with noise, written as 16-bit little-endian mono.
//! The noise comes in as a closure so this crate stays free of the random-stream crate.

use std::f64::consts::TAU;

/// One synth recipe: `[from_hz, to_hz, seconds, amplitude, noise, attack_seconds]` minus the seconds,
/// which the caller has already turned into `frames`.
pub struct Voice {
    from: f64,
    to: f64,
    gain: f64,
    grit: f64,
    attack: f64,
    rate: f64,
    frames: i64,
}

impl Voice {
    /// `recipe` as the script holds it, clamped exactly as the script clamps it.
    pub fn new(recipe: &[f64], frames: i64, rate: f64) -> Option<Self> {
        let [from, to, _, amplitude, noise, attack] = *recipe else {
            return None;
        };
        Some(Self {
            from: from.max(1.0),
            to: to.max(1.0),
            gain: amplitude.clamp(0.0, 1.0),
            grit: noise.clamp(0.0, 1.0),
            attack: attack.max(1.0 / rate),
            rate,
            frames,
        })
    }

    /// The `(from, to)` whole hertz the script keys its noise on.
    pub fn noise_key(&self) -> (i64, i64) {
        (self.from as i64, self.to as i64)
    }

    /// Writes samples `start..end` into `data` (two bytes each) and returns the phase reached.
    /// `noise(index)` is the script's unit float in `[0, 1)`. Samples past the buffer are skipped.
    pub fn fill(
        &self,
        data: &mut [u8],
        start: i64,
        end: i64,
        mut phase: f64,
        noise: impl Fn(i64) -> f64,
    ) -> f64 {
        let ratio = self.to / self.from;
        let start = start.max(0);
        let end = end.min(data.len() as i64 / 2);
        for index in start..end {
            let t = index as f64 / self.frames as f64;
            let seconds_in = index as f64 / self.rate;
            let hz = self.from * ratio.powf(t);
            phase += TAU * hz / self.rate;
            let rise = (seconds_in / self.attack).min(1.0);
            let envelope = rise * (1.0 - t).powf(1.8);
            let tone = phase.sin();
            let hiss = noise(index) * 2.0 - 1.0;
            let sample = (tone + (hiss - tone) * self.grit) * envelope * self.gain;
            let value = ((sample * 32767.0) as i64).clamp(-32768, 32767);
            let at = index as usize * 2;
            data[at..at + 2].copy_from_slice(&(value as i16).to_le_bytes());
        }
        phase
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECIPE: [f64; 6] = [440.0, 110.0, 0.1, 0.8, 0.3, 0.004];

    #[test]
    fn slices_join_to_the_whole() {
        let voice = Voice::new(&RECIPE, 512, 22050.0).unwrap();
        let noise = |i: i64| (i % 7) as f64 / 7.0;
        let mut whole = vec![0_u8; 1024];
        let end = voice.fill(&mut whole, 0, 512, 0.0, noise);
        let mut parts = vec![0_u8; 1024];
        let mid = voice.fill(&mut parts, 0, 200, 0.0, noise);
        let last = voice.fill(&mut parts, 200, 512, mid, noise);
        assert_eq!(whole, parts);
        assert_eq!(end.to_bits(), last.to_bits());
        assert!(whole.iter().any(|&b| b != 0));
    }

    #[test]
    fn bad_recipe_and_overrun_are_refused() {
        assert!(Voice::new(&RECIPE[..5], 4, 22050.0).is_none());
        let voice = Voice::new(&RECIPE, 8, 22050.0).unwrap();
        let mut short = vec![0_u8; 4];
        voice.fill(&mut short, 0, 8, 0.0, |_| 0.5);
        assert_eq!(short.len(), 4);
    }
}
