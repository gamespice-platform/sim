//! The two point queries GameSpice Bot's `GSBotNav` asks of a navigation mesh, over the polygon grid its script
//! builds (`GSBotNavGeometry.grid_polygon`): the nearest point of the mesh when it is under a metre away
//! (`_grid_closest`) and the polygon under a point (`polygon_at`).
//!
//! Bit-identical to the script: vectors are `f32`, every scalar the script holds between two vector operations is an
//! `f64`, and a cell's polygons are tried in ascending order, so a tie goes to the same polygon.

pub mod islands;
pub mod stitch;

use std::collections::HashMap;

use gs_sim_math::Vec3;

/// `GSBotNavGeometry.ISLAND_CELL`: a grid cell's side, metres.
pub const CELL: f64 = 2.0;
/// `GSBotNavGeometry.BOUNDS_PAD`.
const BOUNDS_PAD: f64 = 0.006;
/// Coordinates past this are refused: their cells would leave `i32`.
const REACH: f32 = 1.0e9;

/// Why [`PolyIndex::new`] refused its input.
#[derive(Debug, PartialEq, Eq)]
pub enum Bad {
    /// There is no polygon.
    Empty,
    /// `offsets` does not start at 0, a polygon has no corner, or the last does not end at `polys.len()`.
    Offsets,
    /// A corner names a vertex outside `vertices`.
    Corner,
    /// A corner's vertex is not finite, or further out than the grid reaches.
    Vertex,
}

/// A mesh's polygons and the grid over them; answers once [`PolyIndex::file`] has filed them all.
pub struct PolyIndex {
    /// Every polygon's corners end to end; polygon `i` is `corners[starts[i]..starts[i + 1]]`.
    corners: Vec<Vec3>,
    starts: Vec<usize>,
    /// Per polygon filed: its padded bounds, low then high.
    bounds: Vec<(Vec3, Vec3)>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

#[inline]
fn cell_of(x: f64) -> i32 {
    ((x / CELL).floor() as i64) as i32
}

/// `Vector3.min`.
#[inline]
fn least(a: Vec3, b: Vec3) -> Vec3 {
    let f = |a: f32, b: f32| if a < b { a } else { b };
    Vec3::new(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))
}

/// `Vector3.max`.
#[inline]
fn most(a: Vec3, b: Vec3) -> Vec3 {
    let f = |a: f32, b: f32| if a > b { a } else { b };
    Vec3::new(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

impl PolyIndex {
    /// Takes the polygons `polys[offsets[i]..offsets[i + 1]]` over `vertices`; none is filed yet.
    pub fn new(vertices: &[Vec3], polys: &[i32], offsets: &[i32]) -> Result<Self, Bad> {
        if offsets.len() < 2 {
            return Err(Bad::Empty);
        }
        if offsets[0] != 0
            || offsets[offsets.len() - 1] as usize != polys.len()
            || offsets.windows(2).any(|w| w[1] <= w[0])
        {
            return Err(Bad::Offsets);
        }
        let mut corners = Vec::with_capacity(polys.len());
        for &c in polys {
            let v = usize::try_from(c)
                .ok()
                .and_then(|c| vertices.get(c))
                .ok_or(Bad::Corner)?;
            if !finite(*v) || v.x.abs() > REACH || v.z.abs() > REACH {
                return Err(Bad::Vertex);
            }
            corners.push(*v);
        }
        Ok(Self {
            corners,
            starts: offsets.iter().map(|&o| o as usize).collect(),
            bounds: Vec::with_capacity(offsets.len() - 1),
            cells: HashMap::new(),
        })
    }

    /// How many polygons the mesh has.
    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }

    /// Never: [`PolyIndex::new`] refuses a mesh with no polygon.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether every polygon is filed.
    pub fn is_filed(&self) -> bool {
        self.bounds.len() == self.len()
    }

    /// Files the next `count` polygons in each cell they touch, padded a metre (`grid_polygon`); true when all are.
    pub fn file(&mut self, count: usize) -> bool {
        let from = self.bounds.len();
        for i in from..self.len().min(from.saturating_add(count)) {
            let inf = f32::INFINITY;
            let mut lo = Vec3::new(inf, inf, inf);
            let mut hi = -lo;
            for &v in self.polygon(i) {
                lo = least(lo, v);
                hi = most(hi, v);
            }
            let across =
                |lo: f32, hi: f32| cell_of(f64::from(lo) - 1.0)..=cell_of(f64::from(hi) + 1.0);
            for cx in across(lo.x, hi.x) {
                for cz in across(lo.z, hi.z) {
                    self.cells.entry((cx, cz)).or_default().push(i as u32);
                }
            }
            let extent = hi - lo;
            let sum = f64::from(extent.x) + f64::from(extent.y) + f64::from(extent.z);
            let pad = (BOUNDS_PAD * sum + 0.001) as f32;
            let pad = Vec3::new(pad, pad, pad);
            self.bounds.push((lo - pad, hi + pad));
        }
        self.is_filed()
    }

    /// The triangles of the polygons `keep` lets through by grid cell, as a ride's course reads its landing: eleven
    /// values each, the cell's x and z, then the three corners. A triangle is in every cell its bounds touch.
    pub fn triangle_rows(&self, keep: impl Fn(usize) -> bool) -> Vec<f64> {
        let mut out = Vec::new();
        for i in (0..self.len()).filter(|&i| keep(i)) {
            let polygon = self.polygon(i);
            for k in 1..polygon.len().saturating_sub(1) {
                let corners = [polygon[0], polygon[k], polygon[k + 1]];
                let lo = corners.into_iter().reduce(least).unwrap_or_default();
                let hi = corners.into_iter().reduce(most).unwrap_or_default();
                for cx in cell_of(f64::from(lo.x))..=cell_of(f64::from(hi.x)) {
                    for cz in cell_of(f64::from(lo.z))..=cell_of(f64::from(hi.z)) {
                        out.extend([f64::from(cx), f64::from(cz)]);
                        for v in corners {
                            out.extend([v.x, v.y, v.z].map(f64::from));
                        }
                    }
                }
            }
        }
        out
    }

    fn polygon(&self, i: usize) -> &[Vec3] {
        &self.corners[self.starts[i]..self.starts[i + 1]]
    }

    fn bucket(&self, at: Vec3) -> &[u32] {
        if !self.is_filed() || !finite(at) {
            return &[];
        }
        let key = (cell_of(f64::from(at.x)), cell_of(f64::from(at.z)));
        self.cells.get(&key).map_or(&[], Vec::as_slice)
    }

    /// The nearest point of the mesh to `at` when closer than a metre.
    pub fn closest(&self, at: Vec3) -> Option<Vec3> {
        let mut best = None;
        let mut best_d = 1.0_f32;
        for &i in self.bucket(at) {
            let (lo, hi) = self.bounds[i as usize];
            // the bounds are no further than any point of the polygon: bounds no nearer than the best can't win
            if most(most(lo - at, at - hi), Vec3::default()).length_squared() >= best_d {
                continue;
            }
            let polygon = self.polygon(i as usize);
            for k in 1..polygon.len().saturating_sub(1) {
                let on = closest_on_triangle(at, polygon[0], polygon[k], polygon[k + 1]);
                let d = (at - on).length_squared();
                if d < best_d {
                    best_d = d;
                    best = Some(on);
                }
            }
        }
        best
    }

    /// Whether `at` is over a polygon `keep` lets through, seen from above and within `reach` up or down.
    pub fn stands(&self, at: Vec3, reach: f64, keep: impl Fn(usize) -> bool) -> bool {
        let y = f64::from(at.y);
        self.bucket(at).iter().any(|&i| {
            let polygon = self.polygon(i as usize);
            keep(i as usize)
                && (1..polygon.len().saturating_sub(1)).any(|k| {
                    height_in(at, polygon[0], polygon[k], polygon[k + 1])
                        .is_some_and(|height| (y - height).abs() <= reach)
                })
        })
    }

    /// The polygon under `at`: inside its outline seen from above and nearest in height, within `reach` up or down.
    pub fn polygon_at(&self, at: Vec3, reach: f64) -> Option<usize> {
        let mut best = None;
        let mut best_dy = f64::INFINITY;
        let y = f64::from(at.y);
        for &i in self.bucket(at) {
            let (lo, hi) = self.bounds[i as usize];
            if at.x < lo.x
                || at.x > hi.x
                || at.z < lo.z
                || at.z > hi.z
                || y < f64::from(lo.y) - reach
                || y > f64::from(hi.y) + reach
            {
                continue;
            }
            let polygon = self.polygon(i as usize);
            for k in 1..polygon.len().saturating_sub(1) {
                let Some(height) = height_in(at, polygon[0], polygon[k], polygon[k + 1]) else {
                    continue;
                };
                let dy = (y - height).abs();
                if dy <= reach && dy < best_dy {
                    best_dy = dy;
                    best = Some(i as usize);
                }
            }
        }
        best
    }
}

/// `GSBotNavGeometry.height_in`: the height of the triangle under `at` seen from above, none outside it.
pub fn height_in(at: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    // a Vector2 of (x, z), dotted in f32 and held as a double
    let dot = |p: Vec3, q: Vec3| f64::from(p.x * q.x + p.z * q.z);
    let (v0, v1, v2) = (c - a, b - a, at - a);
    let d00 = dot(v0, v0);
    let d01 = dot(v0, v1);
    let d11 = dot(v1, v1);
    let d20 = dot(v2, v0);
    let d21 = dot(v2, v1);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-9 {
        return None;
    }
    let u = (d11 * d20 - d01 * d21) / denom;
    let v = (d00 * d21 - d01 * d20) / denom;
    if u < -0.001 || v < -0.001 || u + v > 1.001 {
        return None;
    }
    let (ay, by, cy) = (f64::from(a.y), f64::from(b.y), f64::from(c.y));
    let height = ay + u * (cy - ay) + v * (by - ay);
    (!height.is_nan()).then_some(height)
}

/// `GSBotNavGeometry.closest_on_triangle` (Ericson, Real-Time Collision Detection 5.1.5).
pub fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let dot = |p: Vec3, q: Vec3| f64::from(p.dot(q));
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab.scale(d1 / (d1 - d3));
    }
    let cp = p - c;
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac.scale(d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b).scale((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = va + vb + vc;
    if denom.abs() < 1e-12 {
        return a;
    }
    a + ab.scale(vb / denom) + ac.scale(vc / denom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// Two 4 m floors, the second 3 m above the first, and a triangle beside them.
    fn floors() -> PolyIndex {
        let vertices = [
            v(0.0, 0.0, 0.0),
            v(4.0, 0.0, 0.0),
            v(4.0, 0.0, 4.0),
            v(0.0, 0.0, 4.0),
            v(0.0, 3.0, 0.0),
            v(4.0, 3.0, 0.0),
            v(4.0, 3.0, 4.0),
            v(0.0, 3.0, 4.0),
            v(10.0, 0.0, 0.0),
            v(12.0, 1.0, 0.0),
            v(10.0, 0.0, 2.0),
        ];
        let polys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        PolyIndex::new(&vertices, &polys, &[0, 4, 8, 11]).unwrap()
    }

    #[test]
    fn answers_once_filed() {
        let mut index = floors();
        assert!(!index.file(2));
        assert_eq!(index.polygon_at(v(1.0, 0.1, 1.0), 1.0), None);
        assert_eq!(index.closest(v(1.0, 0.1, 1.0)), None);
        assert!(index.file(2));
        assert!(index.file(2));
        assert_eq!(index.polygon_at(v(1.0, 0.1, 1.0), 1.0), Some(0));
        assert_eq!(index.polygon_at(v(1.0, 2.5, 1.0), 1.0), Some(1));
        assert_eq!(index.polygon_at(v(1.0, 1.5, 1.0), 1.0), None);
        assert_eq!(index.polygon_at(v(10.5, 0.2, 0.5), 1.0), Some(2));
        assert_eq!(index.closest(v(1.0, 0.5, 1.0)), Some(v(1.0, 0.0, 1.0)));
        assert_eq!(index.closest(v(-0.5, 0.0, 1.0)), Some(v(0.0, 0.0, 1.0)));
        assert_eq!(index.closest(v(-1.0, 0.0, 1.0)), None, "a metre is too far");
    }

    #[test]
    fn a_point_that_is_no_number_misses() {
        let mut index = floors();
        assert!(index.file(usize::MAX));
        for at in [v(f32::NAN, 0.0, 1.0), v(1.0, f32::INFINITY, 1.0)] {
            assert_eq!(index.closest(at), None);
            assert_eq!(index.polygon_at(at, 1.0), None);
        }
        assert_eq!(index.closest(v(3.0e30, 0.0, 0.0)), None);
    }

    #[test]
    fn the_grid_misses_nothing_a_full_scan_finds() {
        let mut index = floors();
        index.file(usize::MAX);
        for step in 0..8000 {
            let at = v(
                (step % 20) as f32 * 0.77 - 1.3,
                (step / 400) as f32 * 0.23 - 0.7,
                (step / 20 % 20) as f32 * 0.31 - 1.2,
            );
            let mut best_d = 1.0;
            let mut best = None;
            for i in 0..index.len() {
                let p = index.polygon(i);
                for k in 1..p.len() - 1 {
                    let on = closest_on_triangle(at, p[0], p[k], p[k + 1]);
                    let d = (at - on).length_squared();
                    if d < best_d {
                        best_d = d;
                        best = Some(on);
                    }
                }
            }
            assert_eq!(index.closest(at), best, "{at:?}");
        }
    }

    #[test]
    fn bad_input_is_refused() {
        let one = [v(0.0, 0.0, 0.0)];
        let refused = |vertices: &[Vec3], polys: &[i32], offsets: &[i32]| {
            PolyIndex::new(vertices, polys, offsets).err()
        };
        assert_eq!(refused(&one, &[], &[0]), Some(Bad::Empty));
        assert_eq!(refused(&one, &[], &[]), Some(Bad::Empty));
        assert_eq!(refused(&one, &[0], &[0, 0, 1]), Some(Bad::Offsets));
        assert_eq!(refused(&one, &[0, 0], &[0, 1]), Some(Bad::Offsets));
        assert_eq!(refused(&one, &[1], &[0, 1]), Some(Bad::Corner));
        assert_eq!(refused(&one, &[-1], &[0, 1]), Some(Bad::Corner));
        let nan = [v(f32::NAN, 0.0, 0.0)];
        assert_eq!(refused(&nan, &[0], &[0, 1]), Some(Bad::Vertex));
    }
}
