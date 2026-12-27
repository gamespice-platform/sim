//! `GSBotNav.islands`: a mesh's polygons grouped by the island they are on, with each island's area, bounds and
//! centre. The roots come from the edge topology (`gs-sim-navjoin`); this only sums, a slice at a time.
//!
//! Precision is the engine's: a vector is `f32`, an area is an `f64` sum of halved `f32` lengths.

use std::collections::HashMap;

use gs_sim_math::Vec3;

/// One island.
#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    /// Square metres.
    pub area: f64,
    /// Its polygons, ascending.
    pub polygons: Vec<i32>,
    /// The low corner of its bounds, and their size.
    pub at: Vec3,
    pub size: Vec3,
    /// The mean of its polygons' centres, weighted by area.
    pub centre: Vec3,
}

/// The sums while they are being made.
pub struct Islands {
    group_of: HashMap<i32, usize>,
    /// Per island: what is summed so far; `centre` holds the weighted sum until [`Islands::finish`].
    groups: Vec<Island>,
}

/// The fan of triangles of one polygon, summed.
fn area_of(corners: &[Vec3]) -> f64 {
    let mut area = 0.0;
    for k in 1..corners.len().saturating_sub(1) {
        let normal = (corners[k] - corners[0]).cross(corners[k + 1] - corners[0]);
        area += f64::from(normal.length()) * 0.5;
    }
    area
}

fn each(a: Vec3, b: Vec3, f: impl Fn(f32, f32) -> f32) -> Vec3 {
    Vec3::new(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))
}

impl Default for Islands {
    fn default() -> Self {
        Self::new()
    }
}

impl Islands {
    pub fn new() -> Self {
        Self {
            group_of: HashMap::new(),
            groups: Vec::new(),
        }
    }

    /// Adds polygon `index`, whose island's lowest polygon is `root`. Polygons are added in ascending order.
    pub fn add(&mut self, index: i32, root: i32, corners: &[Vec3]) {
        let next = self.groups.len();
        let g = *self.group_of.entry(root).or_insert(next);
        if g == next {
            let first = corners.first().copied().unwrap_or_default();
            self.groups.push(Island {
                area: 0.0,
                polygons: Vec::new(),
                at: first,
                size: Vec3::default(),
                centre: Vec3::default(),
            });
        }
        let island = &mut self.groups[g];
        let area = area_of(corners);
        island.area += area;
        island.polygons.push(index);
        let mut sum = Vec3::default();
        for &corner in corners {
            sum = sum + corner;
            // AABB.expand_to keeps a size, so the far corner is rounded back on every step
            let end = each(island.at + island.size, corner, f32::max);
            island.at = each(island.at, corner, f32::min);
            island.size = end - island.at;
        }
        if !corners.is_empty() {
            let n = corners.len() as f32;
            let centre = Vec3::new(sum.x / n, sum.y / n, sum.z / n);
            island.centre = island.centre + centre.scale(area);
        }
    }

    /// The islands, biggest first (equal ones by their lowest polygon), and the island of each of `count` polygons.
    pub fn finish(mut self, count: usize) -> (Vec<Island>, Vec<i32>) {
        for island in &mut self.groups {
            let by = island.area.max(0.0001) as f32;
            let c = island.centre;
            island.centre = Vec3::new(c.x / by, c.y / by, c.z / by);
        }
        self.groups.sort_by(|a, b| b.area.total_cmp(&a.area));
        let mut island_of = vec![-1; count];
        for (index, island) in self.groups.iter().enumerate() {
            for &polygon in &island.polygons {
                if let Some(slot) = usize::try_from(polygon)
                    .ok()
                    .and_then(|p| island_of.get_mut(p))
                {
                    *slot = index as i32;
                }
            }
        }
        (self.groups, island_of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, side: f32) -> [Vec3; 4] {
        [
            Vec3::new(x, 1.0, 0.0),
            Vec3::new(x + side, 1.0, 0.0),
            Vec3::new(x + side, 1.0, side),
            Vec3::new(x, 1.0, side),
        ]
    }

    #[test]
    fn the_biggest_island_comes_first() {
        let mut sums = Islands::new();
        sums.add(0, 0, &square(0.0, 1.0));
        sums.add(1, 1, &square(10.0, 2.0));
        sums.add(2, 1, &square(12.0, 2.0));
        let (islands, of) = sums.finish(3);
        assert_eq!(of, [1, 0, 0]);
        assert_eq!(islands[0].polygons, [1, 2]);
        assert!((islands[0].area - 8.0).abs() < 1e-6);
        assert_eq!(islands[0].at, Vec3::new(10.0, 1.0, 0.0));
        assert_eq!(islands[0].size, Vec3::new(4.0, 0.0, 2.0));
        assert!((islands[0].centre.x - 12.0).abs() < 1e-5);
    }

    #[test]
    fn equal_islands_keep_the_polygons_order() {
        let mut sums = Islands::new();
        sums.add(0, 0, &square(0.0, 1.0));
        sums.add(1, 1, &square(4.0, 1.0));
        let (islands, of) = sums.finish(2);
        assert_eq!(of, [0, 1]);
        assert_eq!(islands[0].polygons, [0]);
    }
}
