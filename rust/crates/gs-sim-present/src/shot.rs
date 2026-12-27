//! What one remote shot draws: the flash's core and petals, the streak's shape and life, the pieces of an impact and
//! the axes of its mark. Random numbers come in as shares of 0..1, so every size here can be tested.

use gs_sim_math::{Vec3, clampf, lerp_f32};

/// The widest a watched flash's core may be, metres.
const CORE_WIDEST: f64 = 0.13;
/// The longest a watched petal may be: a sniper's, any other's.
const PETAL_LONGEST: (f64, f64) = (0.22, 0.14);

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// A share of 0..1 as a value of `lo..hi`.
fn spread(share: f64, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * share
}

/// `UP`, or `RIGHT` for a direction too close to it to cross with.
fn aside(dir: Vec3) -> Vec3 {
    if f64::from(dir.dot(UP).abs()) < 0.98 {
        UP
    } else {
        RIGHT
    }
}

/// The scale of a flash's core.
pub fn core(size: f64, share: f64) -> f64 {
    (0.15 * size * spread(share, 0.85, 1.15)).min(CORE_WIDEST)
}

/// One petal: its basis as columns and its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Petal {
    pub cols: [Vec3; 3],
    pub centre: Vec3,
}

/// Petal `index` of `count` around the barrel's line `forward` (unit) from `origin`. `long` is the class's length.
pub fn petal(
    origin: Vec3,
    forward: Vec3,
    size: f64,
    long: f64,
    sniper: bool,
    (index, count): (usize, usize),
    share: f64,
) -> Petal {
    let most = if sniper {
        PETAL_LONGEST.0
    } else {
        PETAL_LONGEST.1
    };
    let length = (0.16 * size * long * spread(share, 0.85, 1.2)).min(most);
    let turn = std::f64::consts::PI * index as f64 / count.max(1) as f64;
    let flat = forward.cross(aside(forward)).normalized();
    // Turned about the unit axis it is square to: no component along the axis to keep.
    let x = flat.scale(turn.cos()) + forward.cross(flat).scale(turn.sin());
    Petal {
        cols: [
            x.scale(0.05 * size),
            forward.scale(length),
            x.cross(forward),
        ],
        centre: origin + forward.scale(length * 0.5),
    }
}

/// A streak `total` metres long for a round drawn `long` times as long as the default: (life, length), or `None` for a
/// shot too short to draw one.
pub fn streak(total: f64, long: f64) -> Option<(f64, f64)> {
    (total >= 0.05).then(|| {
        (
            clampf(total / 420.0, 0.045, 0.11),
            (clampf(total * 0.3, 0.6, 5.0) * long).min(total),
        )
    })
}

/// Whether a shot from `from` along `dir` (unit) passes `viewer` within `clear` metres, ahead of the muzzle.
pub fn toward_viewer(from: Vec3, dir: Vec3, viewer: Vec3, clear: f64) -> bool {
    if clear <= 0.0 {
        return false;
    }
    let to = viewer - from;
    let along = f64::from(to.dot(dir));
    along > 0.0 && f64::from((to - dir.scale(along)).length()) < clear
}

/// One quad of an impact: how far off the surface, its size and life.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub lift: f64,
    pub size: f64,
    pub life: f64,
}

/// The two quads of an impact by a round that hits `hit` times as hard as the default: on a body the hit and its mist,
/// on the world the spark and its puff.
pub fn impact(body: bool, hit: f64, shares: (f64, f64)) -> [Piece; 2] {
    let piece = |lift, share, lo, hi, life| Piece {
        lift: 0.02 + lift,
        size: spread(share, lo, hi) * hit,
        life,
    };
    if body {
        [
            piece(0.04, shares.0, 0.30, 0.40, 0.16),
            piece(0.08, shares.1, 0.32, 0.42, 0.45),
        ]
    } else {
        [
            piece(0.0, shares.0, 0.08, 0.11, 0.09),
            piece(0.05, shares.1, 0.22, 0.30, 0.45),
        ]
    }
}

/// A mark's basis as columns on a surface facing `facing` (unit), turned by `turn` radians.
pub fn mark_axes(facing: Vec3, turn: f64, size: f64) -> [Vec3; 3] {
    let x = aside(facing).cross(facing).normalized();
    let y = facing.cross(x);
    let (sin, cos) = turn.sin_cos();
    [
        (x.scale(cos) + y.scale(sin)).scale(size),
        (y.scale(cos) - x.scale(sin)).scale(size),
        facing,
    ]
}

/// A mark's size for a round of `hit`, seen at `far` ([`distance_scale`]).
pub fn mark_size(hit: f64, far: f64, share: f64) -> f64 {
    f64::from(lerp_f32(0.09, 0.11, share as f32)) * hit.sqrt() * far
}

#[cfg(test)]
mod tests {
    use super::*;

    const FWD: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn a_core_is_capped() {
        assert!(near(core(0.5, 0.5), 0.075));
        assert_eq!(core(3.0, 1.0), CORE_WIDEST);
    }

    #[test]
    fn petals_lie_along_the_barrel_and_fan_round_it() {
        let origin = Vec3::new(1.0, 2.0, 3.0);
        let a = petal(origin, FWD, 1.0, 0.5, false, (0, 2), 0.0);
        let b = petal(origin, FWD, 1.0, 0.5, false, (1, 2), 0.0);
        assert!(near(f64::from(a.cols[1].length()), 0.16 * 0.5 * 0.85));
        assert!(near(f64::from(a.cols[0].length()), 0.05));
        assert!(near(f64::from(a.cols[0].dot(b.cols[0])), 0.0));
        assert!(near(f64::from(a.cols[0].dot(FWD)), 0.0));
        assert!(near(f64::from((a.centre - origin).length()), 0.034));
        let long = petal(origin, FWD, 9.0, 1.0, true, (0, 2), 1.0);
        assert!(near(f64::from(long.cols[1].length()), 0.22));
        let up = petal(origin, UP, 1.0, 1.0, false, (0, 1), 0.0);
        assert!(near(f64::from(up.cols[0].length()), 0.05));
    }

    #[test]
    fn a_streak_is_no_longer_than_its_flight() {
        assert_eq!(streak(0.04, 1.0), None);
        assert_eq!(streak(0.3, 1.0), Some((0.045, 0.3)));
        assert_eq!(streak(420.0, 0.8), Some((0.11, 4.0)));
    }

    #[test]
    fn a_shot_at_the_viewer_is_told_from_one_past_or_away() {
        let viewer = Vec3::new(0.5, 0.0, -10.0);
        let at = Vec3::default();
        assert!(toward_viewer(at, FWD, viewer, 1.0));
        assert!(!toward_viewer(at, FWD, viewer, 0.4));
        assert!(!toward_viewer(at, -FWD, viewer, 1.0));
        assert!(!toward_viewer(at, FWD, viewer, 0.0));
    }

    #[test]
    fn a_mark_lies_flat_on_its_surface() {
        for facing in [UP, RIGHT, FWD] {
            let m = mark_axes(facing, 1.1, 0.2);
            assert!(near(f64::from(m[0].length()), 0.2));
            assert!(near(f64::from(m[0].dot(facing)), 0.0));
            assert!(near(f64::from(m[1].dot(facing)), 0.0));
            assert!(near(f64::from(m[0].dot(m[1])), 0.0));
            assert!(m[0].cross(m[1]).dot(facing) > 0.0);
        }
    }

    #[test]
    fn a_body_sprays_and_a_wall_sparks() {
        let [hit, mist] = impact(true, 2.0, (0.0, 1.0));
        assert!(near(hit.size, 0.6) && near(mist.size, 0.84) && near(mist.lift, 0.1));
        let [spark, puff] = impact(false, 1.0, (0.0, 0.0));
        assert!(near(spark.size, 0.08) && near(puff.size, 0.22) && near(spark.life, 0.09));
    }
}
