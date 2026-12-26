//! A soft wind as a seamless loop: noise through two gentle low-pass filters, the rumble cut out, with slow swells that
//! repeat with the loop, its tail cross-faded into its head.

use std::f64::consts::TAU;

/// The loop's loudness, root mean square of full scale.
const RMS: f64 = 0.12;

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Blow,
    Fold,
    Encode,
    Done,
}

#[derive(Default)]
pub struct WindLoop {
    count: usize,
    fade: usize,
    at: usize,
    phase: Phase,
    noise: u32,
    dark: f64,
    deep: f64,
    rumble: f64,
    airy: f64,
    soft: f64,
    k_deep: f64,
    k_rumble: f64,
    k_airy: f64,
    power: f64,
    raw: Vec<f32>,
    pcm: Vec<u8>,
}

impl WindLoop {
    pub fn new(rate: f64, count: usize, fade: usize, seed: u32) -> Self {
        let count = count.max(2);
        let fade = fade.clamp(1, count);
        let k = |hertz: f64| 1.0 - (-TAU * hertz / rate).exp();
        Self {
            count,
            fade,
            noise: seed,
            k_deep: k(260.0),
            k_rumble: k(55.0),
            k_airy: k(900.0),
            raw: vec![0.0; count + fade],
            pcm: vec![0; count * 2],
            ..Self::default()
        }
    }

    /// Makes up to `samples` more; true when the loop is done.
    pub fn step(&mut self, samples: usize) -> bool {
        let mut left = samples;
        if self.phase == Phase::Blow {
            left = self.blow(left);
        }
        if self.phase == Phase::Fold {
            left = self.fold(left);
        }
        if self.phase == Phase::Encode {
            self.encode(left);
        }
        self.phase == Phase::Done
    }

    /// 16 bit little endian mono.
    pub fn pcm(&self) -> &[u8] {
        &self.pcm
    }

    fn advance(&mut self, end: usize, of: usize, next: Phase) {
        self.at = end;
        if end >= of {
            self.at = 0;
            self.phase = next;
        }
    }

    fn blow(&mut self, samples: usize) -> usize {
        let end = self.at.saturating_add(samples).min(self.raw.len());
        let spent = end - self.at;
        for i in self.at..end {
            self.noise = self
                .noise
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let white = f64::from(self.noise) / 2_147_483_648.0 - 1.0;
            self.dark += self.k_deep * (white - self.dark);
            self.deep += self.k_deep * (self.dark - self.deep);
            self.rumble += self.k_rumble * (self.deep - self.rumble);
            self.airy += self.k_airy * (white - self.airy);
            self.soft += self.k_airy * (self.airy - self.soft);
            let turn = TAU * (i % self.count) as f64 / self.count as f64;
            let swell = 1.0 + 0.16 * (turn * 2.0).sin() + 0.1 * (turn * 5.0 + 1.7).sin();
            let bright = 0.16 + 0.07 * (turn * 3.0 + 0.6).sin();
            self.raw[i] =
                (((self.deep - self.rumble) + (self.soft - self.deep) * bright) * swell) as f32;
        }
        self.advance(end, self.raw.len(), Phase::Fold);
        samples - spent
    }

    fn fold(&mut self, samples: usize) -> usize {
        let end = self.at.saturating_add(samples).min(self.count);
        let spent = end - self.at;
        for i in self.at..end {
            if i < self.fade {
                let turn = TAU * 0.25 * i as f64 / self.fade as f64;
                let tail = f64::from(self.raw[self.count + i]);
                self.raw[i] = (tail * turn.cos() + f64::from(self.raw[i]) * turn.sin()) as f32;
            }
            self.power += f64::from(self.raw[i]) * f64::from(self.raw[i]);
        }
        self.advance(end, self.count, Phase::Encode);
        samples - spent
    }

    fn encode(&mut self, samples: usize) {
        let end = self.at.saturating_add(samples).min(self.count);
        let gain = RMS / (self.power / self.count as f64).max(1e-18).sqrt() * 32767.0;
        for i in self.at..end {
            let v = (f64::from(self.raw[i]) * gain + 0.5)
                .floor()
                .clamp(-32767.0, 32767.0) as i16;
            self.pcm[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
        }
        self.advance(end, self.count, Phase::Done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(step: usize) -> Vec<i16> {
        let mut wind = WindLoop::new(22050.0, 44100, 11025, 7);
        while !wind.step(step) {}
        wind.pcm()
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect()
    }

    #[test]
    fn the_loop_is_quiet_seamless_and_the_same_in_any_steps() {
        let loop_ = samples(1777);
        assert_eq!(loop_, samples(1_000_000));
        let next = |i: usize| f64::from(loop_[(i + 1) % loop_.len()]) - f64::from(loop_[i]);
        let most = (0..loop_.len() - 1)
            .map(|i| next(i).abs())
            .fold(0.0, f64::max);
        assert!(next(loop_.len() - 1).abs() <= most);
        let power: f64 = loop_.iter().map(|&v| f64::from(v).powi(2)).sum();
        let rms = (power / loop_.len() as f64).sqrt() / 32767.0;
        assert!((rms - RMS).abs() < 0.002, "{rms}");
        assert!(loop_.iter().all(|v| v.unsigned_abs() < 32767));
    }
}
