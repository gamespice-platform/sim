//! A magazine change drawn without authored keys (gs-player-char's `GSViewReload.sample`): where the magazine and
//! the support hand are at a fraction of the reload.

use gs_sim_math::{Vec3, clampf, lerp_f32, maxf};

use crate::reload_seq::smoothstep;

/// `GSViewReload`'s fields.
#[derive(Clone, Copy, Debug)]
pub struct Change {
    pub well: Vec3,
    pub out_dir: Vec3,
    pub away: Vec3,
    pub length: f64,
    pub line_up: f64,
    pub line_up_at: f64,
    /// On the magazine, out, away, back at the well, seated, home.
    pub marks: [f64; 6],
}

/// What `sample` leaves in its fields.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub hand: Vec3,
    pub offset: Vec3,
    pub fresh: bool,
    pub holding: bool,
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

fn lerp(a: Vec3, b: Vec3, w: f64) -> Vec3 {
    let w = w as f32;
    Vec3::new(
        lerp_f32(a.x, b.x, w),
        lerp_f32(a.y, b.y, w),
        lerp_f32(a.z, b.z, w),
    )
}

fn lerpf(from: f64, to: f64, weight: f64) -> f64 {
    from + (to - from) * weight
}

fn ease(t: f64, from: f64, to: f64) -> f64 {
    let s = clampf((t - from) / maxf(to - from, 0.0001), 0.0, 1.0);
    smoothstep(0.0, 1.0, s)
}

pub fn sample(c: &Change, t: f64, home: Vec3) -> Sample {
    let down = if finite(c.out_dir) && c.out_dir.length() > 0.001 {
        c.out_dir.normalized()
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    };
    let [m0, m1, m2, m3, m4, m5] = c.marks;
    let grab = c.well + down.scale(c.length * 0.55);
    let pulled = down.scale(c.length * 1.15);
    let start = if finite(home) { home } else { c.well + c.away };
    let t = clampf(t, 0.0, 1.0);
    let mut out = Sample {
        fresh: t >= m2,
        holding: t >= m0 * 0.6 && t < m4 + (m5 - m4) * 0.25,
        ..Sample::default()
    };
    if t < m0 {
        out.hand = lerp(start, grab, ease(t, 0.0, m0));
        return out;
    }
    out.offset = if t < m1 {
        pulled.scale(ease(t, m0, m1))
    } else if t < m2 {
        lerp(pulled, c.away, ease(t, m1, m2))
    } else if t < m3 {
        let lined = down.scale(c.length * maxf(c.line_up, 1.15));
        let mid = lerpf(m2, m3, clampf(c.line_up_at, 0.0, 1.0));
        if t < mid {
            lerp(c.away, lined, ease(t, m2, mid))
        } else {
            lerp(lined, pulled, ease(t, mid, m3))
        }
    } else if t < m4 {
        pulled.scale(1.0 - ease(t, m3, m4))
    } else {
        out.hand = lerp(grab, start, ease(t, m4, m5));
        return out;
    };
    out.hand = grab + out.offset;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Vec3 = Vec3::new(0.0, 0.0, -0.4);

    fn change() -> Change {
        Change {
            well: Vec3::default(),
            out_dir: Vec3::new(0.0, -1.0, 0.0),
            away: Vec3::new(0.0, -0.3, 0.1),
            length: 0.15,
            line_up: 1.8,
            line_up_at: 0.6,
            marks: [0.16, 0.24, 0.36, 0.5, 0.58, 0.78],
        }
    }

    #[test]
    fn the_hand_leaves_home_and_comes_back() {
        for t in [0.0, 0.8, 1.0] {
            let s = sample(&change(), t, HOME);
            assert_eq!((s.hand, s.offset), (HOME, Vec3::default()));
        }
    }

    #[test]
    fn the_magazine_is_out_then_fresh_then_seated() {
        let out = sample(&change(), 0.3, HOME);
        assert!(out.offset.y < -0.17 && out.holding && !out.fresh);
        let back = sample(&change(), 0.45, HOME);
        assert!(back.offset.y < -0.17 && back.holding && back.fresh);
        assert!(!sample(&change(), 0.7, HOME).holding);
    }

    #[test]
    fn a_bad_direction_drops_it_straight_down() {
        let mut c = change();
        c.out_dir = Vec3::new(f32::INFINITY, 0.0, 0.0);
        assert_eq!(sample(&c, 0.3, HOME), sample(&change(), 0.3, HOME));
    }
}
