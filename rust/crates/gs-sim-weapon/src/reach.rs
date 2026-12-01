//! gs-weapon's drop reach prefilter (`GSWeaponDrops.any_in_reach`): whether any dropped weapon lies within a radius of
//! a player. The script asks it for every idle player every tick while a drop lies on the map, before the full pickup
//! scan; a "no" there means the scan would find nothing. Spelled as the script's fallback loop
//! (`p.distance_squared_to(at) <= reach * reach`: an `f32` squared distance against an `f64` squared radius), so both agree.

use gs_sim_math::Vec3;

/// Whether any of `points` is within `radius` of `at`.
#[inline]
pub fn any_within(points: &[Vec3], at: Vec3, radius: f64) -> bool {
    let r2 = radius * radius;
    points
        .iter()
        .any(|&p| f64::from((at - p).length_squared()) <= r2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }

    #[test]
    fn empty_is_never_in_reach() {
        assert!(!any_within(&[], v(0.0, 0.0, 0.0), 100.0));
    }

    #[test]
    fn finds_the_one_in_reach() {
        let pts = [v(10.0, 0.0, 0.0), v(0.0, 1.0, 1.0), v(-5.0, 0.0, 3.0)];
        assert!(any_within(&pts, v(0.0, 0.5, 0.5), 1.0));
        assert!(!any_within(&pts, v(3.0, 0.0, -3.0), 1.0));
    }

    #[test]
    fn the_edge_counts_as_in_reach() {
        let pts = [v(3.0, 4.0, 0.0)];
        assert!(any_within(&pts, v(0.0, 0.0, 0.0), 5.0));
        assert!(!any_within(&pts, v(0.0, 0.0, 0.0), 4.999));
    }

    #[test]
    fn agrees_with_the_plain_loop() {
        let mut s: u32 = 61;
        let mut next = || {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1u32 << 24) as f32 * 16.0 - 8.0
        };
        let pts: Vec<Vec3> = (0..12).map(|_| v(next(), next(), next())).collect();
        for _ in 0..500 {
            let at = v(next(), next(), next());
            let radius = f64::from(next().abs()) * 0.4;
            let plain = pts.iter().any(|p| {
                let (dx, dy, dz) = (at.x - p.x, at.y - p.y, at.z - p.z);
                f64::from(dx * dx + dy * dy + dz * dz) <= radius * radius
            });
            assert_eq!(any_within(&pts, at, radius), plain);
        }
    }
}
