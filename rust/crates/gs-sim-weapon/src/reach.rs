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

/// gs-loadout's pickup reach (`GSPickupField.sweep`'s table test, `GSPickup.in_range` on the values read once per
/// tick): the ascending indices of the rows whose pickup `at` stands within, i.e. not further than `height` above or
/// below (`absf(offset.y) > height` skips) and not further than `radius` across (`Vector2(offset.x, offset.z).length()
/// > radius` skips). The offset and the length are `f32` as the engine computes them; height and radius are the
/// script's `f64` columns. Clears and fills `out`, so one buffer serves every taker of a tick.
pub fn pickups_within(pos: &[Vec3], radius: &[f64], height: &[f64], at: Vec3, out: &mut Vec<i32>) {
    out.clear();
    for (i, &p) in pos.iter().enumerate() {
        let o = at - p;
        if f64::from(o.y.abs()) > height[i] {
            continue;
        }
        if f64::from((o.x * o.x + o.z * o.z).sqrt()) > radius[i] {
            continue;
        }
        out.push(i as i32);
    }
}

/// Whether [`pickups_within`] could name any row for a taker up to `margin` from `at` on each axis: a yes may be wrong,
/// a no never is.
pub fn any_pickup_near(
    pos: &[Vec3],
    radius: &[f64],
    height: &[f64],
    at: [f64; 3],
    margin: f64,
) -> bool {
    pos.iter().zip(radius).zip(height).any(|((p, r), h)| {
        let [x, y, z] = [
            at[0] - f64::from(p.x),
            at[1] - f64::from(p.y),
            at[2] - f64::from(p.z),
        ];
        // Two margins across: a taker off by one on both axes is 1.42 margins away.
        y.abs() <= h + margin && x.hypot(z) <= r + 2.0 * margin
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_covers_every_taker_within_the_margin() {
        let mut s: u32 = 29;
        let mut next = || {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1u32 << 24) as f32 * 20.0 - 10.0
        };
        let pos: Vec<Vec3> = (0..6).map(|_| v(next(), next() * 0.2, next())).collect();
        let radius: Vec<f64> = (0..6).map(|_| f64::from(next().abs()) * 0.3).collect();
        let height: Vec<f64> = (0..6).map(|_| f64::from(next().abs()) * 0.1).collect();
        let (mut out, mut hits, mut far) = (Vec::new(), 0, 0);
        for _ in 0..10_000 {
            let at = v(next(), next() * 0.2, next());
            let known = [at.x, at.y, at.z].map(|c| f64::from(c) + f64::from(next()) * 0.049);
            pickups_within(&pos, &radius, &height, at, &mut out);
            let near = any_pickup_near(&pos, &radius, &height, known, 0.5);
            assert!(near || out.is_empty());
            hits += i32::from(!out.is_empty());
            far += i32::from(!near);
        }
        assert!(hits > 100 && far > 100, "{hits} {far}");
    }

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

    #[test]
    fn pickups_within_matches_the_script_tests() {
        let pos = [
            v(0.0, 0.0, 0.0),
            v(3.0, 0.0, 4.0),
            v(0.0, 2.0, 0.0),
            v(50.0, 0.0, 0.0),
        ];
        let radius = [1.0, 5.0, 1.0, 1.0];
        let height = [1.0, 1.0, 1.0, 1.0];
        let mut out = Vec::new();
        pickups_within(&pos, &radius, &height, v(0.0, 0.0, 0.0), &mut out);
        assert_eq!(out, vec![0, 1]);
        pickups_within(&pos, &radius, &height, v(0.0, 1.5, 0.0), &mut out);
        assert_eq!(out, vec![2]);
    }

    #[test]
    fn pickups_within_agrees_with_the_plain_loop() {
        let mut s: u32 = 17;
        let mut next = || {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1u32 << 24) as f32 * 20.0 - 10.0
        };
        let pos: Vec<Vec3> = (0..40).map(|_| v(next(), next() * 0.2, next())).collect();
        let radius: Vec<f64> = (0..40).map(|_| f64::from(next().abs()) * 0.3).collect();
        let height: Vec<f64> = (0..40).map(|_| f64::from(next().abs()) * 0.1).collect();
        let mut out = Vec::new();
        for _ in 0..500 {
            let at = v(next(), next() * 0.2, next());
            pickups_within(&pos, &radius, &height, at, &mut out);
            let mut plain = Vec::new();
            for i in 0..pos.len() {
                let (dx, dy, dz) = (at.x - pos[i].x, at.y - pos[i].y, at.z - pos[i].z);
                if f64::from(dy.abs()) > height[i] {
                    continue;
                }
                let len = (dx * dx + dz * dz).sqrt();
                if f64::from(len) > radius[i] {
                    continue;
                }
                plain.push(i as i32);
            }
            assert_eq!(out, plain);
        }
    }
}
