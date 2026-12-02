//! A stride clip's distance table read per frame: the twin of `GSHumanoidStride.distance_at` and
//! `phase_at` and of `GSHumanoidFigure._matched_rate` and `_stride_fraction` (gs-player-char).
//!
//! A table is the lower foot's backward travel in metres at even steps through a clip, built once
//! per clip by the script. Every expression keeps the script's order and widths: the table holds
//! 32-bit floats read as 64-bit, `bsearch` compares at 32 bits, and `clampf`, `minf` and `lerpf`
//! are Godot's (`CLAMP`, `MIN`, `from + (to - from) * weight`), so NaN passes through the same way.

use crate::fposmod;

/// Godot's `CLAMP(v, lo, hi)`.
fn clampf(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Godot's `MIN(a, b)`.
fn minf(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// Whether a table can be read: two entries or more, and a stride that goes somewhere.
pub fn usable(table: &[f32]) -> bool {
    table.len() >= 2 && f64::from(table[table.len() - 1]) > 0.0
}

/// `GSHumanoidStride.distance_at`: metres travelled at `phase` (0 to 1) through the clip.
pub fn distance_at(table: &[f32], phase: f64) -> f64 {
    let x = clampf(phase, 0.0, 1.0) * (table.len() - 1) as f64;
    let i = (x as i64).min(table.len() as i64 - 2) as usize;
    let from = f64::from(table[i]);
    from + (f64::from(table[i + 1]) - from) * (x - i as f64)
}

/// `PackedFloat32Array.bsearch(value, true)`: the first index whose entry is not below `value`,
/// compared at 32 bits.
fn bsearch(table: &[f32], value: f64) -> usize {
    let v = value as f32;
    let (mut lo, mut hi) = (0usize, table.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if table[mid] < v {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// `GSHumanoidStride.phase_at`: the phase (0 to 1) at which the clip has travelled `distance`.
pub fn phase_at(table: &[f32], distance: f64) -> f64 {
    let hi = bsearch(table, distance).clamp(1, table.len() - 1);
    let below = f64::from(table[hi - 1]);
    let span = f64::from(table[hi]) - below;
    let into = if span > 0.0 {
        clampf((distance - below) / span, 0.0, 1.0)
    } else {
        0.0
    };
    ((hi - 1) as f64 + into) / (table.len() - 1) as f64
}

/// `_stride_fraction`: how far through its stride a clip at `position` of `length` seconds is,
/// 0 to 1, or -1 for a table that cannot be read.
pub fn fraction(table: &[f32], position: f64, length: f64) -> f64 {
    if !usable(table) {
        return -1.0;
    }
    distance_at(table, fposmod(position, length) / length) / f64::from(table[table.len() - 1])
}

/// What `_matched_rate` reads besides the table and the clip's time.
#[derive(Clone, Copy, Debug)]
pub struct Gait {
    /// Ground speed along the way the legs face (m/s).
    pub speed: f64,
    /// The frame's seconds.
    pub dt: f64,
    /// 1 walking forward, -1 walking backward.
    pub back: f64,
    /// `stride_max_rate`: the fastest rate, 0 or less for none.
    pub max_rate: f64,
    /// `stride_rate_span`: most the rate runs ahead of the clip's mean pace, 0 or less for none.
    pub span: f64,
}

/// `_matched_rate`: the rate that moves the lower foot back as far as the body goes in `dt`
/// (negative walking backward), or NaN for no frame time or a table that cannot be read.
pub fn matched_rate(table: &[f32], position: f64, length: f64, gait: Gait) -> f64 {
    if gait.dt <= 0.0 || !usable(table) {
        return f64::NAN;
    }
    let total = f64::from(table[table.len() - 1]);
    let phase = fposmod(position, length) / length;
    let want = distance_at(table, phase) + gait.back * gait.speed * gait.dt;
    let laps = (want / total).floor();
    let to = phase_at(table, want - laps * total) + laps;
    let mut most = if gait.max_rate > 0.0 {
        gait.max_rate
    } else {
        f64::INFINITY
    };
    if gait.span > 0.0 {
        most = minf(most, gait.speed * length / total * gait.span);
    }
    clampf((to - phase) * length / gait.dt * gait.back, 0.0, most) * gait.back
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: [f32; 5] = [0.0, 0.1, 0.1, 0.4, 0.6];

    fn gait(speed: f64, back: f64) -> Gait {
        Gait {
            speed,
            dt: 1.0 / 60.0,
            back,
            max_rate: 3.0,
            span: 0.0,
        }
    }

    #[test]
    fn distance_reads_between_entries() {
        assert_eq!(distance_at(&TABLE, 0.0), 0.0);
        assert!((distance_at(&TABLE, 0.125) - 0.05).abs() < 1e-7);
        assert!((distance_at(&TABLE, 1.0) - 0.6).abs() < 1e-7);
        assert!((distance_at(&TABLE, 2.0) - 0.6).abs() < 1e-7);
    }

    #[test]
    fn phase_inverts_distance_and_skips_a_flat_step() {
        assert!((phase_at(&TABLE, 0.05) - 0.125).abs() < 1e-6);
        // 0.1 first reached at index 1: the flat step between 1 and 2 is never landed in.
        assert!((phase_at(&TABLE, 0.1) - 0.25).abs() < 1e-6);
        assert!((phase_at(&TABLE, 0.5) - 0.875).abs() < 1e-6);
        assert_eq!(phase_at(&TABLE, -1.0), 0.0);
    }

    #[test]
    fn fraction_wraps_the_clip_time() {
        let total = f64::from(TABLE[4]);
        assert!((fraction(&TABLE, 2.5, 2.0) - distance_at(&TABLE, 0.25) / total).abs() < 1e-12);
        assert_eq!(fraction(&[0.0], 0.5, 1.0), -1.0);
        assert_eq!(fraction(&[0.0, 0.0], 0.5, 1.0), -1.0);
    }

    #[test]
    fn matched_rate_follows_the_ground_and_its_sign() {
        let ahead = matched_rate(&TABLE, 0.0, 1.0, gait(1.0, 1.0));
        assert!(ahead > 0.0 && ahead <= 3.0);
        let back = matched_rate(&TABLE, 0.5, 1.0, gait(1.0, -1.0));
        assert!(back <= 0.0);
        assert!(
            matched_rate(
                &TABLE,
                0.0,
                1.0,
                Gait {
                    dt: 0.0,
                    ..gait(1.0, 1.0)
                }
            )
            .is_nan()
        );
        assert!(matched_rate(&[0.0, 0.0], 0.0, 1.0, gait(1.0, 1.0)).is_nan());
    }

    #[test]
    fn matched_rate_is_capped_by_the_span() {
        let free = matched_rate(
            &TABLE,
            0.3,
            1.0,
            Gait {
                max_rate: 0.0,
                ..gait(5.0, 1.0)
            },
        );
        let capped = matched_rate(
            &TABLE,
            0.3,
            1.0,
            Gait {
                max_rate: 0.0,
                span: 0.5,
                ..gait(5.0, 1.0)
            },
        );
        assert!(capped <= 5.0 * 1.0 / 0.6 * 0.5 + 1e-12);
        assert!(capped <= free);
    }
}
