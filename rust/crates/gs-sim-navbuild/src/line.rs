//! gs-npc `GSNpcNavLine.can_walk_straight`: whether an NPC can walk the straight line between two
//! positions over a point graph, rounded the way the script rounds it. The script hands over one
//! snapshot per filter (points, which points the filter lets it stand on, the filter's neighbour lists,
//! the prune's cut segments) and then asks legs, so a leg costs no script call per sample.
//!
//! Rounding as the crate's: `Vector3`/`Vector2` stay `f32`, script floats are `f64`, and every
//! comparison promotes the engine value where the script reads it as a float.

use super::{CellHasher, Cells, floori};
use gs_sim_math::{Vec3, lerp_f32, maxf, minf};
use std::collections::HashSet;
use std::hash::BuildHasherDefault;

/// Neighbour sectors a point needs within two cells to count as surrounded (`FULL_NEIGHBOURS`).
const SECTORS: u32 = 8;

type CellSet = HashSet<(i32, i32), BuildHasherDefault<CellHasher>>;

/// One filter's view of a nav graph, read-only once built (so worker threads may share it).
pub struct LineGraph {
    points: Vec<Vec3>,
    passable: Vec<bool>,
    starts: Vec<u32>,
    links: Vec<u32>,
    surrounded: Vec<bool>,
    point_radius: f64,
    grid_spacing: f64,
    bucket_size: f64,
    buckets: Cells,
    cuts: Vec<Vec3>,
    cut_size: f64,
    cut_index: Cells,
    cut_near: CellSet,
}

impl LineGraph {
    /// A snapshot. `passable` is the filter's answer per point; point `i`'s neighbours are
    /// `links[starts[i]..starts[i + 1]]` (`starts` one longer than `points`); `cuts` holds segments
    /// as point pairs.
    pub fn new(
        points: Vec<Vec3>,
        passable: Vec<bool>,
        starts: Vec<u32>,
        links: Vec<u32>,
        cuts: Vec<Vec3>,
        point_radius: f64,
        grid_spacing: f64,
    ) -> Self {
        let spacing = if grid_spacing > 0.0 {
            grid_spacing
        } else {
            point_radius
        };
        let bucket_size = maxf(spacing * 2.0, 1.0);
        let mut buckets = Cells::default();
        for (i, p) in points.iter().enumerate() {
            let key = (
                floori(f64::from(p.x) / bucket_size),
                floori(f64::from(p.z) / bucket_size),
            );
            buckets.entry(key).or_default().push(i as u32);
        }

        let cut_size = maxf(grid_spacing * 2.0, 1.0);
        let mut cut_index = Cells::default();
        let mut k = 0;
        while k + 1 < cuts.len() {
            let mid = (cuts[k] + cuts[k + 1]).scale(0.5);
            cut_index
                .entry(cut_cell(mid, cut_size))
                .or_default()
                .push(k as u32);
            k += 2;
        }
        let mut cut_near = CellSet::default();
        for &(x, z) in cut_index.keys() {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    cut_near.insert((x + dx, z + dz));
                }
            }
        }

        let mut g = Self {
            points,
            passable,
            starts,
            links,
            surrounded: Vec::new(),
            point_radius,
            grid_spacing,
            bucket_size,
            buckets,
            cuts,
            cut_size,
            cut_index,
            cut_near,
        };
        g.surrounded = (0..g.points.len()).map(|i| g.sectors_full(i)).collect();
        g
    }

    /// How many points the snapshot holds.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether the snapshot holds no point.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    fn neighbours(&self, i: usize) -> &[u32] {
        &self.links[self.starts[i] as usize..self.starts[i + 1] as usize]
    }

    fn spacing(&self) -> f64 {
        if self.grid_spacing > 0.0 {
            self.grid_spacing
        } else {
            self.point_radius
        }
    }

    /// `GSNpcNavLine.can_walk_straight`. `corridor` below 0 is the point radius; `ratio` is the
    /// graph's `straight_width_ratio`.
    pub fn can_walk_straight(&self, a: Vec3, b: Vec3, corridor: f64, ratio: f64) -> bool {
        let mut width = if corridor < 0.0 {
            self.point_radius
        } else {
            corridor
        };
        if self.grid_spacing > 0.0 {
            width = minf(width, self.grid_spacing * 0.75);
        }
        let distance = f64::from(a.distance_to(b));
        if distance <= 0.001 {
            return true;
        }
        if self.crosses_cut(a, b) {
            return false;
        }

        let step = maxf(self.spacing() * 0.4, 0.05);
        let steps = ((distance / step).ceil() as i64).max(1);
        let clear = self.grid_spacing * ratio + 0.01;

        let Some(mut previous) = self.nearest_passable(a, width) else {
            return false;
        };
        if !self.sample_clear(a, previous, clear) {
            return false;
        }
        for i in 1..=steps {
            let w = (i as f64 / steps as f64) as f32;
            let probe = Vec3::new(
                lerp_f32(a.x, b.x, w),
                lerp_f32(a.y, b.y, w),
                lerp_f32(a.z, b.z, w),
            );
            let Some(current) = self.nearest_passable(probe, width) else {
                return false;
            };
            if !self.sample_clear(probe, current, clear) {
                return false;
            }
            if current == previous {
                continue;
            }
            if !self.neighbours(previous).contains(&(current as u32)) {
                return false;
            }
            previous = current;
        }
        true
    }

    /// The centre line and both flanks `flank` metres to each side in the ground plane, the flanks
    /// skipped for a leg under `min_length` across (Zombie Zone's leg test, a body not a line).
    #[allow(clippy::too_many_arguments)]
    pub fn can_walk_flanked(
        &self,
        a: Vec3,
        b: Vec3,
        corridor: f64,
        ratio: f64,
        flank: f64,
        min_length: f64,
    ) -> bool {
        if !self.can_walk_straight(a, b, corridor, ratio) {
            return false;
        }
        let mut along = b - a;
        along.y = 0.0;
        if f64::from(along.length()) < min_length {
            return true;
        }
        let side = Vec3::new(-along.z, 0.0, along.x).normalized().scale(flank);
        self.can_walk_straight(a + side, b + side, corridor, ratio)
            && self.can_walk_straight(a - side, b - side, corridor, ratio)
    }

    fn sample_clear(&self, at: Vec3, point: usize, clear: f64) -> bool {
        if self.grid_spacing <= 0.0 {
            return true;
        }
        if f64::from(at.distance_to(self.points[point])) <= clear {
            return true;
        }
        self.surrounded[point]
    }

    /// `_surrounded`: a neighbour in every 45 degree sector within two cells.
    fn sectors_full(&self, point: usize) -> bool {
        let here = self.points[point];
        let reach = self.grid_spacing * 2.0;
        let mut seen = 0u32;
        for &n in self.neighbours(point) {
            let mut d = self.points[n as usize] - here;
            d.y = 0.0;
            let len = f64::from(d.length());
            if len <= reach && len > 0.001 {
                let at = (f64::from(d.z).atan2(f64::from(d.x)) + std::f64::consts::PI)
                    / (std::f64::consts::TAU / f64::from(SECTORS));
                seen |= 1 << ((at.floor() as i64) % i64::from(SECTORS));
            }
        }
        seen == (1 << SECTORS) - 1
    }

    /// `GSNpcNavData.nearest_point_where` with the filter's mask: the lowest index among the nearest.
    fn nearest_passable(&self, p: Vec3, radius: f64) -> Option<usize> {
        let limit = if radius < 0.0 {
            self.point_radius
        } else {
            radius
        };
        let limit_sq = limit * limit;
        let mut best: i64 = -1;
        let mut best_sq = f64::INFINITY;
        let cell = self.bucket_size;
        let (px, pz) = (f64::from(p.x), f64::from(p.z));
        let x0 = ((px - limit) / cell).floor() as i64;
        let x1 = ((px + limit) / cell).floor() as i64;
        let z0 = ((pz - limit) / cell).floor() as i64;
        let z1 = ((pz + limit) / cell).floor() as i64;

        if (x1 - x0 + 1).saturating_mul(z1 - z0 + 1) > self.points.len() as i64 {
            for (i, q) in self.points.iter().enumerate() {
                let d = f64::from((p - *q).length_squared());
                let i = i as i64;
                if d <= limit_sq && (d < best_sq || (d == best_sq && i < best)) {
                    if !self.passable[i as usize] {
                        continue;
                    }
                    best_sq = d;
                    best = i;
                }
            }
            return usize::try_from(best).ok();
        }

        for bx in x0..=x1 {
            for bz in z0..=z1 {
                let Some(bucket) = self.buckets.get(&(bx as i32, bz as i32)) else {
                    continue;
                };
                for &i in bucket {
                    let d = f64::from((p - self.points[i as usize]).length_squared());
                    let i = i64::from(i);
                    if d > limit_sq || d > best_sq || (d == best_sq && i > best) {
                        continue;
                    }
                    if !self.passable[i as usize] {
                        continue;
                    }
                    best_sq = d;
                    best = i;
                }
            }
        }
        usize::try_from(best).ok()
    }

    /// `GSNpcNavLine.crosses_cut`: whether the line crosses a segment the prune cut.
    fn crosses_cut(&self, a: Vec3, b: Vec3) -> bool {
        if self.cut_index.is_empty() {
            return false;
        }
        let steps = ((f64::from(a.distance_to(b)) / self.cut_size).ceil() as i64).max(1);
        for i in 0..=steps {
            let w = (i as f64 / steps as f64) as f32;
            let at = Vec3::new(
                lerp_f32(a.x, b.x, w),
                lerp_f32(a.y, b.y, w),
                lerp_f32(a.z, b.z, w),
            );
            let home = cut_cell(at, self.cut_size);
            if !self.cut_near.contains(&home) {
                continue;
            }
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = self.cut_index.get(&(home.0 + dx, home.1 + dz)) else {
                        continue;
                    };
                    for &k in list {
                        let k = k as usize;
                        if segments_cross(a, b, self.cuts[k], self.cuts[k + 1]) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

fn cut_cell(p: Vec3, size: f64) -> (i32, i32) {
    (floori(f64::from(p.x) / size), floori(f64::from(p.z) / size))
}

/// `Vector2.cross` in `f32`.
#[inline]
fn cross2(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    ax * by - ay * bx
}

/// `GSNpcNavLine._segments_cross`: the segments cross in the ground plane at heights within a metre.
fn segments_cross(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> bool {
    let flat = |from: f32, to: f32| (f64::from(to) - f64::from(from)) as f32;
    let (rx, ry) = (flat(a.x, b.x), flat(a.z, b.z));
    let (sx, sy) = (flat(c.x, d.x), flat(c.z, d.z));
    let denom = cross2(rx, ry, sx, sy);
    if f64::from(denom).abs() < 0.00001 {
        return false;
    }
    let (cx, cy) = (flat(a.x, c.x), flat(a.z, c.z));
    let t = f64::from(cross2(cx, cy, sx, sy)) / f64::from(denom);
    let u = f64::from(cross2(cx, cy, rx, ry)) / f64::from(denom);
    if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&u) {
        return false;
    }
    let lerp = |from: f32, to: f32, w: f64| f64::from(from) + (f64::from(to) - f64::from(from)) * w;
    (lerp(a.y, b.y, t) - lerp(c.y, d.y, u)).abs() < 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square grid of `n` by `n` points `spacing` apart, each joined to its eight round it.
    fn grid(n: i32, spacing: f32, cuts: Vec<Vec3>) -> LineGraph {
        let mut points = Vec::new();
        for x in 0..n {
            for z in 0..n {
                points.push(Vec3::new(x as f32 * spacing, 0.0, z as f32 * spacing));
            }
        }
        let mut starts = vec![0u32];
        let mut links = Vec::new();
        for x in 0..n {
            for z in 0..n {
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        let (nx, nz) = (x + dx, z + dz);
                        if (dx, dz) != (0, 0) && (0..n).contains(&nx) && (0..n).contains(&nz) {
                            links.push((nx * n + nz) as u32);
                        }
                    }
                }
                starts.push(links.len() as u32);
            }
        }
        let count = points.len();
        LineGraph::new(
            points,
            vec![true; count],
            starts,
            links,
            cuts,
            // Three quarters of a cell, so a sample in the middle of a cell diagonal still finds a point.
            0.75 * f64::from(spacing),
            f64::from(spacing),
        )
    }

    #[test]
    fn open_ground_is_walkable() {
        let g = grid(10, 1.0, Vec::new());
        assert!(g.can_walk_straight(
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(7.0, 0.0, 6.0),
            -1.0,
            0.5
        ));
        assert!(g.can_walk_flanked(
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(7.0, 0.0, 6.0),
            -1.0,
            0.5,
            0.35,
            0.5
        ));
    }

    #[test]
    fn off_the_graph_is_not() {
        let g = grid(10, 1.0, Vec::new());
        assert!(!g.can_walk_straight(
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(20.0, 0.0, 2.0),
            -1.0,
            0.5
        ));
    }

    #[test]
    fn a_cut_segment_blocks() {
        let cut = vec![Vec3::new(4.5, 0.0, 0.0), Vec3::new(4.5, 0.0, 9.0)];
        let g = grid(10, 1.0, cut);
        assert!(!g.can_walk_straight(
            Vec3::new(2.0, 0.0, 4.0),
            Vec3::new(7.0, 0.0, 4.0),
            -1.0,
            0.5
        ));
        assert!(g.can_walk_straight(
            Vec3::new(2.0, 0.0, 4.0),
            Vec3::new(4.0, 0.0, 6.0),
            -1.0,
            0.5
        ));
    }

    #[test]
    fn a_missing_link_blocks() {
        let mut g = grid(10, 1.0, Vec::new());
        // Point (4, 4) refuses (5, 4): the walk from one to the other must fail.
        let from = 4 * 10 + 4;
        let to = 5 * 10 + 4;
        let (s, e) = (g.starts[from] as usize, g.starts[from + 1] as usize);
        let pos = g.links[s..e].iter().position(|&n| n == to as u32).unwrap();
        g.links[s + pos] = from as u32;
        assert!(!g.can_walk_straight(
            Vec3::new(4.0, 0.0, 4.0),
            Vec3::new(5.0, 0.0, 4.0),
            -1.0,
            0.5
        ));
    }

    #[test]
    fn an_impassable_point_is_skipped() {
        let mut g = grid(10, 1.0, Vec::new());
        for i in 0..g.passable.len() {
            g.passable[i] = false;
        }
        assert!(!g.can_walk_straight(
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(3.0, 0.0, 2.0),
            -1.0,
            0.5
        ));
    }

    #[test]
    fn segments_cross_in_the_plane_only_near_in_height() {
        let (a, b) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0));
        assert!(segments_cross(
            a,
            b,
            Vec3::new(1.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, 1.0)
        ));
        assert!(!segments_cross(
            a,
            b,
            Vec3::new(1.0, 3.0, -1.0),
            Vec3::new(1.0, 3.0, 1.0)
        ));
        assert!(!segments_cross(
            a,
            b,
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(2.0, 0.0, 1.0)
        ));
    }

    #[test]
    fn interior_points_are_surrounded_and_edges_not() {
        let g = grid(5, 1.0, Vec::new());
        assert!(g.surrounded[2 * 5 + 2]);
        assert!(!g.surrounded[0]);
    }
}
