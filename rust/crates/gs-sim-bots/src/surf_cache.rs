//! The surf pilot's lookup: which remembered ride state is nearest a given one, by position plus a
//! quarter second of velocity. gs-bot's `gs_bot_surf_pilot_cache.gd` `nearest` to the bit, in its
//! order: the state's own cell, the two rings of cells around it, a coarser grid, then a sample.
//!
//! The entries are `f32`; a distance is summed in `f64` as the script sums it, and a cell's box is
//! measured in `f32` as the engine's vectors measure it. The first of equals wins.

use crate::Vec3;
use std::collections::HashMap;

/// Floats per entry: x, y, z, vx, vy, vz, action.
pub const STRIDE: usize = 7;
const VELOCITY_SECONDS: f64 = 0.25;
const CELL: f64 = 2.4384;
const COARSE_CELL: f64 = CELL * 4.0;
const COARSE_RINGS: i32 = 3;
const SPARSE_STRIDE: usize = 16;

type Key = [i32; 3];

/// Entry indices by the cell their position is in, each cell's in entry order.
#[derive(Debug, Default)]
struct Grid {
    width: f64,
    cells: HashMap<Key, Vec<u32>>,
}

/// The nearest entry so far and its squared distance.
struct Best {
    index: i32,
    d: f64,
}

#[derive(Debug, Default)]
pub struct SurfCache {
    entries: Vec<[f32; 6]>,
    fine: Grid,
    coarse: Grid,
    sparse: Vec<u32>,
}

// Both casts, as the engine's own: a script int is 64 bits and a Vector3i takes its low 32.
fn cell_of(v: f32, width: f64) -> i32 {
    (f64::from(v) / width).floor() as i64 as i32
}

impl Grid {
    fn new(entries: &[[f32; 6]], width: f64) -> Self {
        let mut cells: HashMap<Key, Vec<u32>> = HashMap::new();
        for (i, e) in entries.iter().enumerate() {
            let key = [0, 1, 2].map(|a| cell_of(e[a], width));
            cells.entry(key).or_default().push(i as u32);
        }
        Self { width, cells }
    }

    fn key(&self, p: Vec3) -> Key {
        [p.x, p.y, p.z].map(|v| cell_of(v, self.width))
    }
}

fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// The squared distance from `p` to a cell's box, 0 inside it.
fn box_distance_squared(key: Key, width: f64, p: Vec3) -> f64 {
    let side = width as f32;
    let lo = Vec3::new(
        key[0] as f32 * side,
        key[1] as f32 * side,
        key[2] as f32 * side,
    );
    let q = Vec3::new(
        clamp(p.x, lo.x, lo.x + side),
        clamp(p.y, lo.y, lo.y + side),
        clamp(p.z, lo.z, lo.z + side),
    );
    f64::from((p - q).length_squared())
}

impl SurfCache {
    /// The lookup over `rides`, rows of [`STRIDE`] floats; a part row at the end is left out.
    pub fn new(rides: &[f32]) -> Self {
        let entries: Vec<[f32; 6]> = rides
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .map(|r| [r[0], r[1], r[2], r[3], r[4], r[5]])
            .collect();
        Self {
            fine: Grid::new(&entries, CELL),
            coarse: Grid::new(&entries, COARSE_CELL),
            sparse: (0..entries.len() as u32).step_by(SPARSE_STRIDE).collect(),
            entries,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The index of the entry nearest a state, or -1 with no entries.
    pub fn nearest(&self, position: Vec3, velocity: Vec3) -> i32 {
        let mut best = Best {
            index: -1,
            d: f64::INFINITY,
        };
        for radius in 0..COARSE_RINGS {
            self.shell(&self.fine, radius, position, velocity, &mut best);
            if radius > 0 && best.index >= 0 {
                return best.index;
            }
        }
        for radius in 0..COARSE_RINGS {
            let reach = f64::from(radius - 1) * self.coarse.width;
            if best.index >= 0 && radius >= 2 && reach * reach >= best.d {
                break;
            }
            self.shell(&self.coarse, radius, position, velocity, &mut best);
        }
        if best.index < 0 {
            self.scan(&self.sparse, position, velocity, &mut best);
        }
        best.index
    }

    /// Folds in the cells exactly `radius` cells from the state's own: x, then y, then z, skipping
    /// one whose box is no nearer than the best so far.
    fn shell(&self, grid: &Grid, radius: i32, position: Vec3, velocity: Vec3, best: &mut Best) {
        let centre = grid.key(position);
        for dx in -radius..=radius {
            for dy in -radius..=radius {
                let edge = dx.abs() == radius || dy.abs() == radius;
                let step = if edge { 1 } else { 2 * radius };
                for dz in (-radius..=radius).step_by(step.max(1) as usize) {
                    let key = [
                        centre[0].wrapping_add(dx),
                        centre[1].wrapping_add(dy),
                        centre[2].wrapping_add(dz),
                    ];
                    let Some(bucket) = grid.cells.get(&key) else {
                        continue;
                    };
                    if best.index >= 0 && box_distance_squared(key, grid.width, position) >= best.d
                    {
                        continue;
                    }
                    self.scan(bucket, position, velocity, best);
                }
            }
        }
    }

    fn scan(&self, bucket: &[u32], position: Vec3, velocity: Vec3, best: &mut Best) {
        for &i in bucket {
            let e = &self.entries[i as usize];
            let d = place_squared(e, position);
            if d >= best.d {
                continue;
            }
            let d = d + speed_squared(e, velocity);
            if d < best.d {
                best.d = d;
                best.index = i as i32;
            }
        }
    }

    /// The squared distance entry `i` is ranked by; infinite with no such entry.
    pub fn distance_squared(&self, i: usize, position: Vec3, velocity: Vec3) -> f64 {
        let entry = self.entries.get(i);
        entry.map_or(f64::INFINITY, |e| {
            place_squared(e, position) + speed_squared(e, velocity)
        })
    }

    /// The nearest of the entries in `stretch` and its squared distance, the first of equals.
    pub fn nearest_in(
        &self,
        stretch: std::ops::Range<usize>,
        position: Vec3,
        velocity: Vec3,
    ) -> Option<(usize, f64)> {
        let mut best = None;
        let mut least = f64::INFINITY;
        for i in stretch.start..stretch.end.min(self.entries.len()) {
            let d = self.distance_squared(i, position, velocity);
            if d < least {
                least = d;
                best = Some((i, d));
            }
        }
        best
    }
}

/// Metres squared between an entry's place and `p`.
fn place_squared(e: &[f32; 6], p: Vec3) -> f64 {
    let square = |a: f32, b: f32| {
        let d = f64::from(a) - f64::from(b);
        d * d
    };
    square(e[0], p.x) + square(e[1], p.y) + square(e[2], p.z)
}

/// What an entry's velocity adds: its squared difference from `v`, weighed as `VELOCITY_SECONDS` of travel.
fn speed_squared(e: &[f32; 6], v: Vec3) -> f64 {
    let weight = VELOCITY_SECONDS * VELOCITY_SECONDS;
    place_squared(&[e[3], e[4], e[5], 0.0, 0.0, 0.0], v) * weight
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distance(e: &[f32], p: Vec3, v: Vec3) -> f64 {
        let square = |a: f32, b: f32| (f64::from(a) - f64::from(b)).powi(2);
        square(e[0], p.x)
            + square(e[1], p.y)
            + square(e[2], p.z)
            + (square(e[3], v.x) + square(e[4], v.y) + square(e[5], v.z)) * 0.0625
    }

    fn ride() -> Vec<f32> {
        (0..400)
            .flat_map(|i| {
                let t = i as f32 * 0.11;
                [t, -0.4 * t, (t * 0.7).sin() * 3.0, 9.0, -3.0, t.cos(), 2.0]
            })
            .collect()
    }

    #[test]
    fn on_the_ride_it_is_the_entry_a_whole_scan_finds() {
        let rows = ride();
        let cache = SurfCache::new(&rows);
        for k in 0..60 {
            let t = k as f32 * 0.7;
            let p = Vec3::new(t + 0.3, -0.4 * t + 0.5, (t * 0.7).sin() * 3.0 - 0.4);
            let v = Vec3::new(8.0, -2.0, 0.5);
            let mut want = (f64::INFINITY, -1);
            for (i, e) in rows.chunks(STRIDE).enumerate() {
                let d = distance(e, p, v);
                if d < want.0 {
                    want = (d, i as i32);
                }
            }
            assert_eq!(cache.nearest(p, v), want.1, "probe {k}");
        }
    }

    #[test]
    fn far_from_every_ride_it_reads_the_coarse_grid_then_the_sample() {
        let rows = ride();
        let cache = SurfCache::new(&rows);
        let v = Vec3::new(0.0, 0.0, 0.0);
        assert!(cache.nearest(Vec3::new(10.0, 9.0, 11.0), v) >= 0);
        let lost = cache.nearest(Vec3::new(10.0, 900.0, 11.0), v);
        assert!(lost >= 0 && lost % SPARSE_STRIDE as i32 == 0);
    }

    #[test]
    fn the_first_of_equals_wins_and_nothing_is_nearest_in_an_empty_cache() {
        let row = [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 3.0];
        let cache = SurfCache::new(&[row, row].concat());
        let at = Vec3::new(1.0, 1.0, 1.0);
        assert_eq!(cache.nearest(at, at), 0);
        assert_eq!(SurfCache::new(&[]).nearest(at, at), -1);
    }
}
