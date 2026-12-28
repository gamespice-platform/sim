//! `GSSimFxShake`: camera shake as a value (`GSFxShake`). Trauma in 0..1 raised to a power, moved along one noise field.

use godot::classes::FastNoiseLite;
use godot::classes::fast_noise_lite::NoiseType;
use godot::prelude::*;

/// Fixed, so a recording and its playback shake alike.
const SEED: i32 = 0x5EED;

fn noise() -> Gd<FastNoiseLite> {
    let mut noise = FastNoiseLite::new_gd();
    noise.set_noise_type(NoiseType::SIMPLEX);
    noise.set_frequency(1.0);
    noise.set_seed(SEED);
    noise
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxShake {
    #[var]
    #[init(val = 1.4)]
    decay_per_second: f64,
    #[var]
    #[init(val = 0.35)]
    max_offset: f64,
    #[var]
    #[init(val = 0.08)]
    max_roll: f64,
    #[var]
    #[init(val = 22.0)]
    frequency: f64,
    #[var]
    #[init(val = 2.0)]
    exponent: f64,
    #[var]
    #[init(val = 1.0)]
    scale: f64,
    trauma: f64,
    t: f64,
    #[init(val = noise())]
    noise: Gd<FastNoiseLite>,
}

impl GSSimFxShake {
    fn at(&self, row: f32) -> f64 {
        #[allow(clippy::cast_possible_truncation)] // the engine's own noise position
        f64::from(self.noise.get_noise_2d(self.t as f32, row))
    }

    fn shaking(&self) -> bool {
        self.trauma > 0.0001 && self.scale > 0.0
    }

    pub(crate) fn hit(&mut self, amount: f64) {
        self.trauma = (self.trauma + amount.max(0.0)).clamp(0.0, 1.0);
    }

    pub(crate) fn hit_at(&mut self, amount: f64, distance: f64, falloff: f64) {
        if falloff <= 0.0 {
            self.hit(amount);
            return;
        }
        let near = (1.0 - distance / falloff).clamp(0.0, 1.0);
        self.hit(amount * near * near);
    }

    pub(crate) fn step(&mut self, delta: f64) {
        self.t += delta * self.frequency;
        self.trauma = (self.trauma - self.decay_per_second * delta).max(0.0);
    }

    pub(crate) fn set_strength(&mut self, scale: f64) {
        self.scale = scale;
    }

    pub(crate) fn level(&self) -> f64 {
        self.trauma
    }

    pub(crate) fn still(&mut self) {
        self.trauma = 0.0;
    }
}

#[godot_api]
impl GSSimFxShake {
    #[func]
    fn add(&mut self, amount: f64) {
        crate::calls::hit("GSSimFxShake.add");
        self.hit(amount);
    }

    #[func]
    fn add_at(&mut self, amount: f64, distance: f64, falloff_distance: f64) {
        crate::calls::hit("GSSimFxShake.add_at");
        self.hit_at(amount, distance, falloff_distance);
    }

    #[func]
    fn advance(&mut self, delta: f64) {
        crate::calls::hit("GSSimFxShake.advance");
        self.step(delta);
    }

    #[func]
    fn trauma(&self) -> f64 {
        crate::calls::hit("GSSimFxShake.trauma");
        self.trauma
    }

    #[func]
    fn active(&self) -> bool {
        crate::calls::hit("GSSimFxShake.active");
        self.shaking()
    }

    /// What to add to a camera's position; the axes read far apart in the field, so they do not move together.
    #[func]
    fn offset(&self) -> Vector3 {
        crate::calls::hit("GSSimFxShake.offset");
        if !self.shaking() {
            return Vector3::ZERO;
        }
        let s = self.trauma.powf(self.exponent) * self.max_offset * self.scale;
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        Vector3::new(
            (self.at(0.0) * s) as f32,
            (self.at(137.0) * s) as f32,
            (self.at(911.0) * s) as f32,
        )
    }

    /// The roll to add, in radians.
    #[func]
    fn roll(&self) -> f64 {
        crate::calls::hit("GSSimFxShake.roll");
        if !self.shaking() {
            return 0.0;
        }
        self.at(555.0) * self.trauma.powf(self.exponent) * self.max_roll * self.scale
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimFxShake.reset");
        self.still();
    }
}
