//! `GSAudioManager._start`'s arithmetic, to the bit.

use crate::{clampf, maxf, room};

/// `GSAudioDef.pick_path`: which of `count` variants a roll takes, none when there are none.
pub fn pick_variant(count: usize, roll: f64) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(((roll * count as f64) as i64).clamp(0, last as i64) as usize)
}

/// `GSAudioDef.pick_pitch`.
pub fn pick_pitch(min: f64, max: f64, roll: f64) -> f64 {
    if near(min, max) {
        return min;
    }
    min + roll * (max - min)
}

/// `GSAudioManager._volume_db`.
pub fn start_gain_db(gain_db: f64, scale: f64) -> f64 {
    gain_db
        + if scale > 0.0 {
            room::linear_to_db(scale)
        } else {
            -80.0
        }
}

/// `GSAudioManager._pitch`.
pub fn start_pitch(rolled: f64, scale: f64) -> f64 {
    clampf(rolled * maxf(scale, 0.01), 0.05, 4.0)
}

/// The engine's `is_equal_approx` for one double.
fn near(a: f64, b: f64) -> bool {
    #[allow(clippy::float_cmp)]
    if a == b {
        return true;
    }
    (a - b).abs() < (0.00001 * a.abs()).max(0.00001)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roll_picks_a_variant_and_never_past_the_last() {
        assert_eq!(pick_variant(0, 0.5), None);
        assert_eq!(pick_variant(3, 0.0), Some(0));
        assert_eq!(pick_variant(3, 0.34), Some(1));
        assert_eq!(pick_variant(3, 1.0), Some(2));
    }

    #[test]
    fn a_flat_pitch_range_ignores_the_roll() {
        assert_eq!(pick_pitch(1.0, 1.0, 0.7), 1.0);
        assert_eq!(pick_pitch(0.5, 1.5, 0.5), 1.0);
    }

    #[test]
    fn silence_is_eighty_down_and_pitch_is_held() {
        assert_eq!(start_gain_db(-6.0, 0.0), -86.0);
        assert_eq!(start_gain_db(-6.0, 1.0), -6.0);
        assert_eq!(start_pitch(1.0, 0.0), 0.05);
        assert_eq!(start_pitch(3.0, 2.0), 4.0);
    }
}
