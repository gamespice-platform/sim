//! gs-npc `GSNpcNavBuilder`'s heavy passes, rounded the way the script rounds them: placing grid and loose points
//! clear of the obstacle boxes, joining neighbours (reach, step height, a sampled line through the boxes), and the
//! cover normal beside each point. The script keeps the phases, the links and the bridging; it hands this the boxes
//! and the parameters, asks for each pass over a range of points (so a time-sliced build still slices), and gets
//! back exactly the points, edges and normals its own loops would have made.
//!
//! Rounding: script floats are `f64`, `Vector3`/`Vector2`/`AABB` are `f32`. Every comparison below promotes the
//! engine value to `f64` where the script reads it as a float, and every vector operation stays in `f32`.

use gs_sim_math::{Vec3, clampf, lerp_f32, maxf, minf};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub mod edit;
pub mod graph;
pub mod line;
pub mod points;
pub mod search;

/// Metres of (x, z) one obstacle or cover bucket covers (`GSNpcNavIndex.OBSTACLE_CELL`).
pub const OBSTACLE_CELL: f64 = 4.0;

/// A small multiplicative hash for integer cell keys; the std SipHash is most of a lookup's cost here.
#[derive(Default)]
pub struct CellHasher(u64);

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    fn write_i32(&mut self, i: i32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i as u32)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// Indexes by (x, z) cell, each bucket in the order the script appended to it.
pub type Cells = HashMap<(i32, i32), Vec<u32>, BuildHasherDefault<CellHasher>>;

/// The script's `floori` into a `Vector2i` component (a 64-bit floor, then the int32 store).
#[inline]
fn floori(x: f64) -> i32 {
    x.floor() as i64 as i32
}

/// `Vector2(x, y).length()` where the script built the `Vector2` from two `f64` differences.
#[inline]
fn flat_length(dx: f64, dz: f64) -> f32 {
    let (x, z) = (dx as f32, dz as f32);
    (x * x + z * z).sqrt()
}

/// The builder's settings, resolved as the script resolves them (`under_feet` and `overhead` already defaulted).
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub spacing: f64,
    pub clearance: f64,
    pub neighbour_reach: f64,
    pub under_feet: f64,
    pub overhead: f64,
    pub centre_narrow_floors: bool,
    pub cover_range: f64,
}

/// One obstacle box, with the ends and the clearance-grown footprint the script derives from it.
#[derive(Clone, Copy, Debug)]
struct Obstacle {
    pos: Vec3,
    size: Vec3,
    end: Vec3,
    wide_pos: Vec3,
    wide_end: Vec3,
}

/// The state of one build: the boxes and their index, the points placed so far, and the neighbour buckets.
pub struct Builder {
    p: Params,
    boxes: Vec<Obstacle>,
    obstacle_cells: Cells,
    cover_cells: Option<Cells>,
    seen: Cells,
    near: Cells,
    pub positions: Vec<Vec3>,
    pub areas: Vec<i32>,
    pub flags: Vec<i32>,
    pub slopes: Vec<f32>,
}

impl Builder {
    /// A build over `boxes` (position, size), indexed as `GSNpcNavIndex.index_obstacles` does.
    pub fn new(p: Params, boxes: &[(Vec3, Vec3)]) -> Self {
        let c = p.clearance as f32;
        let mut list = Vec::with_capacity(boxes.len());
        let mut obstacle_cells = Cells::default();

        for (index, &(pos, size)) in boxes.iter().enumerate() {
            // AABB.grow: the position less the amount, the size plus twice it, all in f32.
            let wide_pos = Vec3::new(pos.x - c, pos.y - c, pos.z - c);
            let wide_size = Vec3::new(size.x + 2.0 * c, size.y + 2.0 * c, size.z + 2.0 * c);
            let wide_end = wide_pos + wide_size;
            list.push(Obstacle {
                pos,
                size,
                end: pos + size,
                wide_pos,
                wide_end,
            });

            for bx in floori(f64::from(wide_pos.x) / OBSTACLE_CELL)
                ..=floori(f64::from(wide_end.x) / OBSTACLE_CELL)
            {
                for bz in floori(f64::from(wide_pos.z) / OBSTACLE_CELL)
                    ..=floori(f64::from(wide_end.z) / OBSTACLE_CELL)
                {
                    obstacle_cells
                        .entry((bx, bz))
                        .or_default()
                        .push(index as u32);
                }
            }
        }

        Self {
            p,
            boxes: list,
            obstacle_cells,
            cover_cells: None,
            seen: Cells::default(),
            near: Cells::default(),
            positions: Vec::new(),
            areas: Vec::new(),
            flags: Vec::new(),
            slopes: Vec::new(),
        }
    }

    /// `_blocked`: whether `p` is inside a box grown by the clearance, within the box's height band.
    pub fn blocked(&self, p: Vec3) -> bool {
        let key = (
            floori(f64::from(p.x) / OBSTACLE_CELL),
            floori(f64::from(p.z) / OBSTACLE_CELL),
        );
        let Some(bucket) = self.obstacle_cells.get(&key) else {
            return false;
        };
        let (px, py, pz) = (f64::from(p.x), f64::from(p.y), f64::from(p.z));

        for &index in bucket {
            let b = &self.boxes[index as usize];
            let end_y = f64::from(b.end.y);

            if end_y < py - self.p.under_feet
                || end_y + self.p.clearance < py
                || f64::from(b.pos.y) > py + self.p.overhead
            {
                continue;
            }

            if px >= f64::from(b.wide_pos.x)
                && px <= f64::from(b.wide_end.x)
                && pz >= f64::from(b.wide_pos.z)
                && pz <= f64::from(b.wide_end.z)
            {
                return true;
            }
        }

        false
    }

    /// `_crosses_obstacle`: whether a sample on the straight line from `a` to `b` is blocked.
    pub fn crosses(&self, a: Vec3, b: Vec3) -> bool {
        let steps = ((f64::from(a.distance_to(b)) / maxf(self.p.spacing * 0.5, 0.1)) as i64).max(2);

        for i in 1..steps {
            let w = (i as f64 / steps as f64) as f32;
            let s = Vec3::new(
                lerp_f32(a.x, b.x, w),
                lerp_f32(a.y, b.y, w),
                lerp_f32(a.z, b.z, w),
            );

            if self.blocked(s) {
                return true;
            }
        }

        false
    }

    /// `GSNpcNavIndex.already_placed` with `within` half a spacing.
    fn already_placed(&self, p: Vec3) -> bool {
        let sp = self.p.spacing;
        let within = sp * 0.5;
        let cx = floori(f64::from(p.x) / sp);
        let cz = floori(f64::from(p.z) / sp);

        for dx in -1..=1 {
            for dz in -1..=1 {
                let Some(bucket) = self.seen.get(&(cx.wrapping_add(dx), cz.wrapping_add(dz)))
                else {
                    continue;
                };

                for &index in bucket {
                    let other = self.positions[index as usize];

                    if (f64::from(other.y) - f64::from(p.y)).abs() <= sp * 0.5
                        && f64::from(flat_length(
                            f64::from(other.x) - f64::from(p.x),
                            f64::from(other.z) - f64::from(p.z),
                        )) < within
                    {
                        return true;
                    }
                }
            }
        }

        false
    }

    /// `_place`: records a point found free.
    fn place(&mut self, p: Vec3, area: i32, flags: i32, slope: f64) {
        let sp = self.p.spacing;
        let key = (floori(f64::from(p.x) / sp), floori(f64::from(p.z) / sp));
        self.seen
            .entry(key)
            .or_default()
            .push(self.positions.len() as u32);
        self.positions.push(p);
        self.areas.push(area);
        self.flags.push(flags);
        self.slopes.push(slope as f32);
    }

    fn first_sample(&self, start: f64, size: f64) -> f64 {
        if self.p.centre_narrow_floors && size <= self.p.spacing * 0.5 {
            return start + size * 0.5;
        }
        start + self.p.spacing * 0.5
    }

    /// `_step_floors` for one floor: the rectangle (`x`, `size_x`, `z`, `size_z`, the `AABB`'s components) at
    /// `height`. Returns how many points it placed. A spacing that is not positive places nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn place_floor(
        &mut self,
        x: f64,
        size_x: f64,
        z: f64,
        size_z: f64,
        height: f64,
        area: i32,
        flags: i32,
    ) -> usize {
        let sp = self.p.spacing;
        if sp.is_nan() || sp <= 0.0 {
            return 0;
        }
        let before = self.positions.len();
        let mut column = self.first_sample(x, size_x);

        while column < x + size_x {
            let mut row = self.first_sample(z, size_z);

            while row < z + size_z {
                let p = Vec3::new(column as f32, height as f32, row as f32);
                row += sp;

                if self.blocked(p) || self.already_placed(p) {
                    continue;
                }

                self.place(p, area, flags, 0.0);
            }

            column += sp;
        }

        self.positions.len() - before
    }

    /// `_step_sets` for some of one set's points, in order.
    pub fn place_points(&mut self, points: &[Vec3], slope: f64, area: i32, flags: i32) {
        if self.p.spacing.is_nan() || self.p.spacing <= 0.0 {
            return;
        }
        for &p in points {
            if !(self.blocked(p) || self.already_placed(p)) {
                self.place(p, area, flags, slope);
            }
        }
    }

    fn reach(&self) -> f64 {
        self.p.spacing * self.p.neighbour_reach
    }

    /// `_step_buckets`: every point bucketed by a reach-wide cell.
    pub fn index_neighbours(&mut self) {
        let reach = self.reach();
        self.near.clear();

        for (i, p) in self.positions.iter().enumerate() {
            let key = (
                floori(f64::from(p.x) / reach),
                floori(f64::from(p.z) / reach),
            );
            self.near.entry(key).or_default().push(i as u32);
        }
    }

    /// `_rise`: the most two neighbours may differ in height.
    fn rise(&self, a: Vec3, b: Vec3, slope_a: f32, slope_b: f32) -> f64 {
        let (sa, sb) = (f64::from(slope_a), f64::from(slope_b));
        if sa <= 0.0 || sb <= 0.0 {
            return self.p.spacing * 0.5;
        }
        minf(sa, sb)
            * f64::from(flat_length(
                f64::from(a.x) - f64::from(b.x),
                f64::from(a.z) - f64::from(b.z),
            ))
    }

    /// `_edges_between`: the edges (pairs, lower index first) from points `from` up to `to`, in the script's order.
    /// Needs [`Builder::index_neighbours`] first.
    pub fn edges(&self, from: usize, to: usize) -> Vec<i32> {
        let reach = self.reach();
        let reach_sq = reach * reach;
        let to = to.min(self.positions.len());
        let mut out = Vec::new();
        let mut found: Vec<u32> = Vec::new();

        for i in from..to {
            let pi = self.positions[i];
            let hx = floori(f64::from(pi.x) / reach);
            let hz = floori(f64::from(pi.z) / reach);
            found.clear();

            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = self.near.get(&(hx.wrapping_add(dx), hz.wrapping_add(dz)))
                    {
                        found.extend(bucket.iter().copied().filter(|&j| j as usize > i));
                    }
                }
            }

            found.sort_unstable();

            for &j in &found {
                let pj = self.positions[j as usize];

                // Vector3.distance_squared_to: (to - from).length_squared() in f32.
                if f64::from((pj - pi).length_squared()) > reach_sq {
                    continue;
                }

                if (f64::from(pi.y) - f64::from(pj.y)).abs()
                    > self.rise(pi, pj, self.slopes[i], self.slopes[j as usize])
                {
                    continue;
                }

                if self.crosses(pi, pj) {
                    continue;
                }

                out.push(i as i32);
                out.push(j as i32);
            }
        }

        out
    }

    /// [`Builder::edges`] split across `workers` threads and joined in range order: the same answer at any count.
    pub fn edges_parallel(&self, from: usize, to: usize, workers: usize) -> Vec<i32> {
        split(from, to.min(self.positions.len()), workers, |a, b| {
            self.edges(a, b)
        })
    }

    fn ensure_cover_cells(&mut self) {
        if self.cover_cells.is_some() {
            return;
        }
        let range = self.p.cover_range;
        let mut cells = Cells::default();

        for (index, b) in self.boxes.iter().enumerate() {
            let x0 = floori((f64::from(b.pos.x) - range) / OBSTACLE_CELL);
            let x1 = floori((f64::from(b.end.x) + range) / OBSTACLE_CELL);
            let z0 = floori((f64::from(b.pos.z) - range) / OBSTACLE_CELL);
            let z1 = floori((f64::from(b.end.z) + range) / OBSTACLE_CELL);

            for bx in x0..=x1 {
                for bz in z0..=z1 {
                    cells.entry((bx, bz)).or_default().push(index as u32);
                }
            }
        }

        self.cover_cells = Some(cells);
    }

    /// `GSNpcNavIndex.cover_at` for point `i`, its flags `flags` (`no_hide` the NO_HIDE bit): the unit direction to
    /// the nearest box within the cover range, measured flat, and whether there was one.
    fn cover_at(&self, cells: &Cells, i: usize, flags: i32, no_hide: i32) -> (Vec3, bool) {
        if flags & no_hide != 0 {
            return (Vec3::default(), false);
        }
        let p = self.positions[i];
        let key = (
            floori(f64::from(p.x) / OBSTACLE_CELL),
            floori(f64::from(p.z) / OBSTACLE_CELL),
        );
        let Some(bucket) = cells.get(&key) else {
            return (Vec3::default(), false);
        };
        let mut best = Vec3::default();
        let mut best_distance = f64::INFINITY;

        for &index in bucket {
            let b = &self.boxes[index as usize];
            let nearest = Vec3::new(
                clampf(
                    f64::from(p.x),
                    f64::from(b.pos.x),
                    f64::from(b.pos.x) + f64::from(b.size.x),
                ) as f32,
                clampf(
                    f64::from(p.y),
                    f64::from(b.pos.y),
                    f64::from(b.pos.y) + f64::from(b.size.y),
                ) as f32,
                clampf(
                    f64::from(p.z),
                    f64::from(b.pos.z),
                    f64::from(b.pos.z) + f64::from(b.size.z),
                ) as f32,
            );
            let mut to_box = nearest - p;
            to_box.y = 0.0;
            let distance = f64::from(to_box.length());

            if distance > self.p.cover_range || distance >= best_distance {
                continue;
            }

            if distance <= 0.0001 {
                continue;
            }

            best_distance = distance;
            best = to_box.div_scalar(distance);
        }

        (best, best_distance < f64::INFINITY)
    }

    /// The cover pass over points `from` up to `to` on `workers` threads: per point the normal and whether it has
    /// cover. `flags` are the points' flags now (links add theirs); a missing entry reads as 0.
    pub fn cover(
        &mut self,
        flags: &[i32],
        no_hide: i32,
        from: usize,
        to: usize,
        workers: usize,
    ) -> Vec<(Vec3, bool)> {
        self.ensure_cover_cells();
        let me = &*self;
        let cells = me.cover_cells.as_ref().expect("cover cells built above");
        split(from, to.min(me.positions.len()), workers, |a, b| {
            (a..b)
                .map(|i| me.cover_at(cells, i, flags.get(i).copied().unwrap_or(0), no_hide))
                .collect()
        })
    }
}

/// Runs `work` over `from..to` in `workers` contiguous ranges and concatenates the results in range order.
fn split<T: Send>(
    from: usize,
    to: usize,
    workers: usize,
    work: impl Fn(usize, usize) -> Vec<T> + Sync,
) -> Vec<T> {
    let total = to.saturating_sub(from);
    let workers = workers.max(1).min(total.max(1));

    if workers <= 1 || total < 256 {
        return work(from, to);
    }

    let per = total.div_ceil(workers);
    let work = &work;
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|k| {
                let a = from + k * per;
                let b = (a + per).min(to);
                scope.spawn(move || if a < b { work(a, b) } else { Vec::new() })
            })
            .collect();
        let mut out = Vec::new();
        for h in handles {
            out.extend(h.join().expect("nav build worker panicked"));
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> Params {
        Params {
            spacing: 2.0,
            clearance: 0.6,
            neighbour_reach: 1.5,
            under_feet: 0.6,
            overhead: 0.6,
            centre_narrow_floors: false,
            cover_range: 1.6,
        }
    }

    #[test]
    fn an_open_floor_is_a_grid_joined_eight_ways() {
        let mut b = Builder::new(params(), &[]);
        assert_eq!(b.place_floor(0.0, 6.0, 0.0, 6.0, 0.0, 0, 0), 9);
        assert_eq!(b.positions[0], Vec3::new(1.0, 0.0, 1.0));
        assert_eq!(b.positions[1], Vec3::new(1.0, 0.0, 3.0));
        b.index_neighbours();
        let edges = b.edges(0, 9);
        // 12 straight and 8 diagonal joins on a 3 x 3 grid.
        assert_eq!(edges.len(), 40);
        assert_eq!(&edges[..4], &[0, 1, 0, 3]);
        assert_eq!(b.edges_parallel(0, 9, 4), edges);
    }

    #[test]
    fn a_box_removes_the_points_in_it_and_cuts_the_edges_through_it() {
        // Grown by the clearance it spans x 1.3 to 2.7: between the grid's columns at 1 and 3, not on them.
        let wall = (Vec3::new(1.9, 0.0, -1.0), Vec3::new(0.2, 3.0, 10.0));
        let mut b = Builder::new(params(), &[wall]);
        b.place_floor(0.0, 6.0, 0.0, 6.0, 0.0, 0, 0);
        assert_eq!(b.positions.len(), 9);
        assert!(b.blocked(Vec3::new(2.0, 0.0, 1.0)));
        b.index_neighbours();
        let edges = b.edges(0, 9);
        for k in (0..edges.len()).step_by(2) {
            let (a, c) = (
                b.positions[edges[k] as usize],
                b.positions[edges[k + 1] as usize],
            );
            assert!(
                (a.x < 2.0) == (c.x < 2.0),
                "edge across the wall {a:?} {c:?}"
            );
        }
        // Column x = 1 keeps its 2 joins; columns 3 and 5 keep their 11 (6 along, 3 across, 4 diagonal).
        assert_eq!(edges.len(), 26);
    }

    #[test]
    fn a_floor_already_covered_places_nothing_twice() {
        let mut b = Builder::new(params(), &[]);
        b.place_floor(0.0, 4.0, 0.0, 4.0, 0.0, 0, 0);
        assert_eq!(b.place_floor(0.0, 4.0, 0.0, 4.0, 0.2, 0, 0), 0);
        assert_eq!(b.place_floor(0.0, 4.0, 0.0, 4.0, 3.0, 0, 0), 4);
    }

    #[test]
    fn cover_points_at_the_nearest_box_and_skips_no_hide() {
        let crate_box = (Vec3::new(3.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 1.0));
        let mut b = Builder::new(params(), &[crate_box]);
        b.place_points(
            &[Vec3::new(2.0, 0.0, 0.5), Vec3::new(-5.0, 0.0, 0.5)],
            0.0,
            0,
            0,
        );
        assert_eq!(b.positions.len(), 2);
        let cover = b.cover(&[0, 0], 64, 0, 2, 1);
        assert_eq!(cover[0], (Vec3::new(1.0, 0.0, 0.0), true));
        assert!(!cover[1].1);
        let hidden = b.cover(&[64, 0], 64, 0, 2, 1);
        assert!(!hidden[0].1);
    }
}
