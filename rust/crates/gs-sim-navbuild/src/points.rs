//! gs-npc `GSNpcNavData`'s point bucket index and `nearest_point_where`, rounded the way the script
//! rounds them: buckets two grid steps wide keyed by `Vector2i(floori(x / size), floori(z / size))`,
//! the squared distance in `f32` widened to `f64` against the `f64` squared limit, and the lowest
//! index among the nearest. A radius whose bucket rectangle outnumbers the points scans every point,
//! exactly where the script does, so both visit the same candidates.

use super::{Cells, floori};
use gs_sim_math::Vec3;

/// Points bucketed by (x, z); read-only once built, so worker threads may share it.
pub struct PointIndex {
    points: Vec<Vec3>,
    bucket_size: f64,
    buckets: Cells,
}

impl PointIndex {
    /// Buckets `points` in cells `bucket_size` wide (the script's `maxf(spacing() * 2.0, 1.0)`).
    pub fn new(points: Vec<Vec3>, bucket_size: f64) -> Self {
        let mut buckets = Cells::default();
        for (i, p) in points.iter().enumerate() {
            let key = (
                floori(f64::from(p.x) / bucket_size),
                floori(f64::from(p.z) / bucket_size),
            );
            buckets.entry(key).or_default().push(i as u32);
        }
        Self {
            points,
            bucket_size,
            buckets,
        }
    }

    /// The indexed points, in index order.
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// Calls `visit(index, d_sq)` on every point the script's `nearest_point_where` would look at
    /// within `limit` of `p`, in its order: every point within the limit by index when the bucket
    /// rectangle outnumbers the points, else bucket by bucket (x outer, z inner).
    fn each_within(&self, p: Vec3, limit: f64, mut visit: impl FnMut(usize, f64)) {
        let limit_sq = limit * limit;
        let cell = self.bucket_size;
        let (px, pz) = (f64::from(p.x), f64::from(p.z));
        let x0 = ((px - limit) / cell).floor() as i64;
        let x1 = ((px + limit) / cell).floor() as i64;
        let z0 = ((pz - limit) / cell).floor() as i64;
        let z1 = ((pz + limit) / cell).floor() as i64;

        if (x1 - x0 + 1).saturating_mul(z1 - z0 + 1) > self.points.len() as i64 {
            for (i, q) in self.points.iter().enumerate() {
                let d = f64::from((p - *q).length_squared());
                if d <= limit_sq {
                    visit(i, d);
                }
            }
            return;
        }

        for bx in x0..=x1 {
            for bz in z0..=z1 {
                let Some(bucket) = self.buckets.get(&(bx as i32, bz as i32)) else {
                    continue;
                };
                for &i in bucket {
                    let d = f64::from((p - self.points[i as usize]).length_squared());
                    if d <= limit_sq {
                        visit(i as usize, d);
                    }
                }
            }
        }
    }

    /// `GSNpcNavData.nearest_point_where`: the lowest index among the nearest points within `limit` of
    /// `p` that `accept` takes. `accept` is asked only of a point that would beat the best so far.
    pub fn nearest_by(
        &self,
        p: Vec3,
        limit: f64,
        mut accept: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        self.each_within(p, limit, |i, d| {
            if let Some((best_sq, b)) = best
                && (d > best_sq || (d == best_sq && i > b))
            {
                return;
            }
            if accept(i) {
                best = Some((d, i));
            }
        });
        best.map(|(_, i)| i)
    }

    /// Every point [`Self::nearest_by`] could answer for `p` and `limit`, nearest first, ties by the
    /// lower index: the first of them a predicate accepts is `nearest_by`'s answer with that predicate.
    pub fn ranked(&self, p: Vec3, limit: f64, out: &mut Vec<(f64, u32)>) {
        out.clear();
        self.each_within(p, limit, |i, d| out.push((d, i as u32)));
        out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script's loop as written, for parity.
    fn script_nearest(
        points: &[Vec3],
        p: Vec3,
        limit: f64,
        accept: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let limit_sq = limit * limit;
        let mut best: i64 = -1;
        let mut best_sq = f64::INFINITY;
        for (i, q) in points.iter().enumerate() {
            let d = f64::from((p - *q).length_squared());
            let i = i as i64;
            if d <= limit_sq && (d < best_sq || (d == best_sq && i < best)) && accept(i as usize) {
                best_sq = d;
                best = i;
            }
        }
        usize::try_from(best).ok()
    }

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
        }
    }

    fn grid(rng: &mut Lcg, n: usize) -> Vec<Vec3> {
        (0..n)
            .map(|k| {
                if k.is_multiple_of(7) {
                    // Exact duplicates and lattice points, so ties are common.
                    Vec3::new((k % 5) as f32, 0.0, (k / 5 % 5) as f32)
                } else {
                    Vec3::new(
                        rng.next() * 40.0 - 20.0,
                        rng.next() * 3.0,
                        rng.next() * 40.0 - 20.0,
                    )
                }
            })
            .collect()
    }

    #[test]
    fn nearest_matches_the_script_scan_with_and_without_a_predicate() {
        let mut rng = Lcg(7);
        let points = grid(&mut rng, 600);
        let index = PointIndex::new(points.clone(), 2.0);
        let mut ranked = Vec::new();
        for q in 0..2000 {
            let p = Vec3::new(
                rng.next() * 48.0 - 24.0,
                rng.next() * 3.0,
                rng.next() * 48.0 - 24.0,
            );
            let limit = [0.5, 1.0, 2.5, 6.0, 500.0][q % 5];
            let odd = |i: usize| !i.is_multiple_of(3);
            assert_eq!(
                index.nearest_by(p, limit, |_| true),
                script_nearest(&points, p, limit, |_| true)
            );
            assert_eq!(
                index.nearest_by(p, limit, odd),
                script_nearest(&points, p, limit, odd)
            );
            index.ranked(p, limit, &mut ranked);
            let first = ranked.iter().map(|&(_, i)| i as usize).find(|&i| odd(i));
            assert_eq!(first, script_nearest(&points, p, limit, odd));
            assert!(
                ranked
                    .windows(2)
                    .all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1))
            );
        }
    }

    #[test]
    fn nothing_within_the_limit_is_none() {
        let index = PointIndex::new(vec![Vec3::new(10.0, 0.0, 10.0)], 2.0);
        assert_eq!(
            index.nearest_by(Vec3::new(0.0, 0.0, 0.0), 1.0, |_| true),
            None
        );
        let empty = PointIndex::new(Vec::new(), 2.0);
        assert_eq!(
            empty.nearest_by(Vec3::new(0.0, 0.0, 0.0), 1.0, |_| true),
            None
        );
    }
}
