//! The ambience layers' arithmetic (`GSAmbience`, `GSAudioAmbience`), to the bit.

use crate::maxf;
use std::f64::consts::PI;

/// The engine's `move_toward` for one double.
pub fn move_toward(from: f64, to: f64, delta: f64) -> f64 {
    if (to - from).abs() <= delta {
        to
    } else {
        from + (to - from).signum() * delta
    }
}

/// A mood layer's level one frame on: it drops at half a unit a second and rises at a quarter.
pub fn layer_level(level: f64, want: f64, delta: f64) -> f64 {
    let rate = if want < level { 0.5 } else { 0.25 };
    move_toward(level, want, delta * rate)
}

/// Equal power, so a crossfade does not dip in the middle.
pub fn equal_power(gain: f64) -> f64 {
    (gain * PI * 0.5).sin()
}

/// How loud a mood's bed plays.
pub fn mood_scale(gain: f64, volume: f64, level: f64) -> f64 {
    maxf(equal_power(gain) * volume * level * 2.0, 0.0005)
}

/// How loud a map's bed plays.
pub fn bed_scale(gain: f64, level: f64) -> f64 {
    maxf(equal_power(gain), 0.001) * level
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_drops_faster_than_it_rises_and_lands() {
        assert_eq!(layer_level(1.0, 0.0, 0.5), 0.75);
        assert_eq!(layer_level(0.0, 1.0, 0.5), 0.125);
        assert_eq!(layer_level(0.9, 1.0, 1.0), 1.0);
    }

    #[test]
    fn a_silent_bed_keeps_a_floor() {
        assert_eq!(mood_scale(0.0, 1.0, 1.0), 0.0005);
        assert_eq!(mood_scale(1.0, 0.5, 0.5), 0.5);
        assert_eq!(bed_scale(0.0, 0.5), 0.0005);
        assert_eq!(bed_scale(1.0, 0.5), 0.5);
    }
}
