//! The street route's grid and lines: which cells a bus's centre may stand in, whether a straight line is clear, and a
//! found path pulled straight. The path search itself is the engine's `AStarGrid2D`.

use std::fmt::Debug;
use std::rc::Rc;

use crate::roads::{Disc, Flat, dot, length, less};

/// How much nearer than the clearance a line may pass: a street's open centre line is one cell of rounding off.
const GIVE: f64 = 0.15;

/// The engine's `CMP_EPSILON`.
const EPSILON: f32 = 0.00001;

/// A cell, or none found.
pub type Cell = [i32; 2];

/// What a town's own script answers in the grid's place; a method it leaves says `None`.
pub trait Asked: Debug {
    fn clear(&self, _a: Flat, _b: Flat) -> Option<bool> {
        None
    }

    fn farthest(&self, _a: Flat, _b: Flat) -> Option<f64> {
        None
    }

    fn hits(&self, _a: Flat, _b: Flat, _rect: Rect) -> Option<bool> {
        None
    }

    fn cell_of(&self, _at: Flat) -> Option<Cell> {
        None
    }

    fn centre(&self, _cell: Cell) -> Option<Flat> {
        None
    }

    fn open_near(&self, _cell: Cell) -> Option<Option<Cell>> {
        None
    }
}

/// The engine's `Rect2`.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub at: Flat,
    pub size: Flat,
}

impl Rect {
    fn grow(self, by: f64) -> Self {
        let by = by as f32;
        Self {
            at: self.at.map(|v| v - by),
            size: self.size.map(|v| v + by * 2.0),
        }
    }

    fn end(&self) -> Flat {
        [self.at[0] + self.size[0], self.at[1] + self.size[1]]
    }

    fn has(&self, p: Flat) -> bool {
        let end = self.end();
        !(p[0] < self.at[0] || p[1] < self.at[1] || p[0] >= end[0] || p[1] >= end[1])
    }

    /// Whether the segment starts or ends in it or crosses an edge.
    fn is_hit(&self, a: Flat, b: Flat) -> bool {
        if self.has(a) || self.has(b) {
            return true;
        }
        let end = self.end();
        let corners = [self.at, [end[0], self.at[1]], end, [self.at[0], end[1]]];
        (0..4).any(|k| crosses(a, b, corners[k], corners[(k + 1) % 4]))
    }
}

/// `Geometry2D.segment_intersects_segment`, whether rather than where.
fn crosses(from_a: Flat, to_a: Flat, from_b: Flat, to_b: Flat) -> bool {
    let b = less(to_a, from_a);
    let across = dot(b, b);
    if across <= 0.0 {
        return false;
    }
    let n = b.map(|v| v / across);
    let turn = |v: Flat| [v[0] * n[0] + v[1] * n[1], v[1] * n[0] - v[0] * n[1]];
    let c = turn(less(from_b, from_a));
    let d = turn(less(to_b, from_a));
    if (c[1] < -EPSILON && d[1] < -EPSILON) || (c[1] > EPSILON && d[1] > EPSILON) {
        return false;
    }
    let tolerance = (EPSILON * c[1].abs()).max(EPSILON);
    if c[1] == d[1] || (c[1] - d[1]).abs() < tolerance {
        return false;
    }
    let at = d[0] + (c[0] - d[0]) * d[1] / (d[1] - c[1]);
    (0.0..=1.0).contains(&at)
}

/// `Geometry2D.get_closest_point_to_segment`.
fn closest(p: Flat, a: Flat, b: Flat) -> Flat {
    let n = less(b, a);
    let squared = dot(n, n);
    if squared < 1e-20 {
        return a;
    }
    let d = dot(n, less(p, a)) / squared;
    if d <= 0.0 {
        a
    } else if d >= 1.0 {
        b
    } else {
        [a[0] + n[0] * d, a[1] + n[1] * d]
    }
}

/// The grid over one bowl for one clearance.
#[derive(Clone, Debug, Default)]
pub struct Streets {
    discs: Vec<Disc>,
    /// The slabs grown by the clearance.
    slabs: Vec<Rect>,
    radius: f64,
    clearance: f64,
    cell: f64,
    size: i32,
    /// By x, then z.
    solid: Vec<bool>,
    asked: Option<Rc<dyn Asked>>,
}

impl Streets {
    /// A grid of `cell` metres over a bowl of `radius`, for a bus kept `clearance` off the wall, `discs` and `slabs`.
    #[must_use]
    pub fn new(discs: Vec<Disc>, slabs: &[Rect], radius: f64, clearance: f64, cell: f64) -> Self {
        Self::asking(discs, slabs, radius, clearance, cell, None)
    }

    /// The same, with the questions a script answers itself.
    #[must_use]
    pub fn asking(
        discs: Vec<Disc>,
        slabs: &[Rect],
        radius: f64,
        clearance: f64,
        cell: f64,
        asked: Option<Rc<dyn Asked>>,
    ) -> Self {
        let size = ((radius * 2.0 / cell).ceil() as i32).saturating_add(1);
        let size = if cell > 0.0 { size.clamp(0, 8192) } else { 0 };
        let mut out = Self {
            discs,
            slabs: slabs.iter().map(|slab| slab.grow(clearance)).collect(),
            radius,
            clearance,
            cell,
            size,
            solid: Vec::with_capacity((size * size) as usize),
            asked,
        };
        for x in 0..size {
            for z in 0..size {
                let at = out.centre([x, z]);
                out.solid.push(
                    f64::from(length(at)) > radius - clearance
                        || out.slabs.iter().any(|slab| slab.has(at)),
                );
            }
        }
        for i in 0..out.discs.len() {
            let disc = out.discs[i];
            let reach = f64::from(disc.radius) + clearance;
            let lo = out.cell_of(disc.at.map(|v| (f64::from(v) - reach) as f32));
            let hi = out.cell_of(disc.at.map(|v| (f64::from(v) + reach) as f32));
            for x in lo[0].max(0)..=hi[0].min(size - 1) {
                for z in lo[1].max(0)..=hi[1].min(size - 1) {
                    if f64::from(length(less(disc.at, out.centre([x, z])))) < reach {
                        let row = out.row([x, z]);
                        out.solid[row] = true;
                    }
                }
            }
        }
        out
    }

    #[must_use]
    pub fn size(&self) -> i32 {
        self.size
    }

    /// The solid cells as runs along z: x, the first z, how many.
    #[must_use]
    pub fn runs(&self) -> Vec<[i32; 3]> {
        let mut out: Vec<[i32; 3]> = Vec::new();
        for x in 0..self.size {
            let mut open = true;
            for z in 0..self.size {
                let solid = self.is_solid([x, z]);
                if solid && open {
                    out.push([x, z, 0]);
                }
                if let (true, Some(run)) = (solid, out.last_mut()) {
                    run[2] += 1;
                }
                open = !solid;
            }
        }
        out
    }

    fn row(&self, [x, z]: Cell) -> usize {
        (x * self.size + z) as usize
    }

    fn is_solid(&self, cell: Cell) -> bool {
        self.solid[self.row(cell)]
    }

    fn origin(&self) -> f32 {
        -self.radius as f32
    }

    #[must_use]
    pub fn cell_of(&self, at: Flat) -> Cell {
        if let Some(cell) = self.asked.as_ref().and_then(|asked| asked.cell_of(at)) {
            return cell;
        }
        let origin = f64::from(self.origin());
        at.map(|v| ((f64::from(v) - origin) / self.cell).floor() as i32)
    }

    #[must_use]
    pub fn centre(&self, cell: Cell) -> Flat {
        if let Some(at) = self.asked.as_ref().and_then(|asked| asked.centre(cell)) {
            return at;
        }
        cell.map(|v| self.origin() + (v as f32 + 0.5) * self.cell as f32)
    }

    /// Whether a bus's centre can go straight from `a` to `b`.
    #[must_use]
    pub fn clear(&self, a: Flat, b: Flat) -> bool {
        let asked = self.asked.as_deref();
        if let Some(clear) = asked.and_then(|asked| asked.clear(a, b)) {
            return clear;
        }
        let slack = self.clearance - GIVE;
        if self.slabs.iter().any(|slab| {
            let slab = slab.grow(-GIVE);
            asked
                .and_then(|asked| asked.hits(a, b, slab))
                .unwrap_or_else(|| slab.is_hit(a, b))
        }) {
            return false;
        }
        let farthest = asked
            .and_then(|asked| asked.farthest(a, b))
            .unwrap_or_else(|| f64::from(length(a).max(length(b))));
        if farthest > self.radius - slack {
            return false;
        }
        !self.discs.iter().any(|disc| {
            let near = closest(disc.at, a, b);
            f64::from(length(less(disc.at, near))) < f64::from(disc.radius) + slack
        })
    }

    /// The open cell nearest `cell`, looked for ring by ring out to `search`.
    #[must_use]
    pub fn open_near(&self, cell: Cell, search: i32) -> Option<Cell> {
        if let Some(found) = self.asked.as_ref().and_then(|asked| asked.open_near(cell)) {
            return found;
        }
        if self.size == 0 {
            return None;
        }
        let here = cell.map(|v| v.clamp(0, self.size - 1));
        if !self.is_solid(here) {
            return Some(here);
        }
        for ring in 1..=search {
            let mut best: Option<(i32, Cell)> = None;
            for dx in -ring..=ring {
                for dz in -ring..=ring {
                    let c = [here[0] + dx, here[1] + dz];
                    if dx.abs().max(dz.abs()) != ring
                        || c.iter().any(|v| *v < 0 || *v >= self.size)
                        || self.is_solid(c)
                    {
                        continue;
                    }
                    let d = dx * dx + dz * dz;
                    if best.is_none_or(|(least, _)| d < least) {
                        best = Some((d, c));
                    }
                }
            }
            if let Some((_, found)) = best {
                return Some(found);
            }
        }
        None
    }

    /// The cells to search between; none when the straight line is clear or an end has no open cell near it.
    #[must_use]
    pub fn ends(&self, from: Flat, to: Flat, search: i32) -> Option<[Cell; 2]> {
        if self.size == 0 || self.clear(from, to) {
            return None;
        }
        Some([
            self.open_near(self.cell_of(from), search)?,
            self.open_near(self.cell_of(to), search)?,
        ])
    }

    /// The path through `cells` pulled straight: from each stop, the furthest cell it can see.
    #[must_use]
    pub fn pull(&self, from: Flat, cells: &[Cell]) -> Vec<Flat> {
        let points: Vec<Flat> = cells.iter().map(|cell| self.centre(*cell)).collect();
        let mut out = Vec::new();
        let mut anchor = from;
        let mut i = 0;
        while i < points.len() {
            let furthest = (i..points.len())
                .rev()
                .find(|j| self.clear(anchor, points[*j]))
                .unwrap_or(i);
            anchor = points[furthest];
            out.push(anchor);
            i = furthest + 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn town() -> Streets {
        let discs = vec![Disc {
            at: [0.0, 0.0],
            radius: 4.0,
        }];
        let slab = Rect {
            at: [-2.5, -30.0],
            size: [5.0, 10.0],
        };
        Streets::new(discs, &[slab], 30.0, 3.0, 0.8)
    }

    #[test]
    fn the_grid_is_solid_at_the_wall_the_slab_and_the_disc() {
        let town = town();
        assert_eq!(town.size(), 76);
        for (at, solid) in [
            ([0.0, 0.0], true),
            ([6.5, 0.0], true),
            ([8.0, 0.0], false),
            ([0.0, -20.0], true),
            ([5.0, -20.0], true),
            ([7.0, -20.0], false),
            ([28.0, 0.0], true),
        ] {
            assert_eq!(town.is_solid(town.cell_of(at)), solid, "{at:?}");
        }
    }

    #[test]
    fn the_runs_are_the_solid_cells() {
        let town = town();
        let mut seen = vec![false; town.solid.len()];
        for [x, z, many] in town.runs() {
            assert!(many > 0);
            for at in z..z + many {
                seen[town.row([x, at])] = true;
            }
        }
        assert_eq!(seen, town.solid);
    }

    #[test]
    fn a_line_is_refused_by_a_disc_a_slab_and_the_wall() {
        let town = town();
        assert!(!town.clear([-12.0, 0.0], [12.0, 0.0]));
        assert!(town.clear([-12.0, 8.0], [12.0, 8.0]));
        assert!(!town.clear([-12.0, -20.0], [12.0, -20.0]));
        assert!(!town.clear([0.0, 10.0], [0.0, 29.0]));
    }

    #[test]
    fn an_end_inside_a_disc_is_moved_to_the_nearest_open_cell() {
        let town = town();
        let here = town.cell_of([5.8, 0.0]);
        let open = town.open_near(here, 8).unwrap();
        assert!(!town.is_solid(open) && open[0] > here[0]);
        assert_eq!(town.open_near(town.cell_of([0.0, 0.0]), 2), None);
        assert_eq!(town.ends([-12.0, 8.0], [12.0, 8.0], 8), None);
    }

    #[test]
    fn a_path_is_pulled_to_the_corners_it_needs() {
        let town = town();
        let cells: Vec<Cell> = [
            [-12.0, 0.0],
            [-10.0, 4.0],
            [-6.0, 8.0],
            [0.0, 8.0],
            [6.0, 8.0],
            [10.0, 4.0],
            [12.0, 0.0],
        ]
        .map(|at| town.cell_of(at))
        .to_vec();
        let route = town.pull([-12.0, 0.0], &cells);
        assert!(route.len() < cells.len());
        assert_eq!(route.last(), Some(&town.centre(cells[6])));
        let mut at = [-12.0, 0.0];
        for stop in route {
            assert!(town.clear(at, stop));
            at = stop;
        }
        assert!(town.pull(at, &[]).is_empty());
    }

    #[test]
    fn segments_cross_as_the_engine_has_them() {
        assert!(crosses([0.0, 0.0], [2.0, 0.0], [1.0, -1.0], [1.0, 1.0]));
        assert!(!crosses([0.0, 0.0], [2.0, 0.0], [3.0, -1.0], [3.0, 1.0]));
        assert!(!crosses([0.0, 0.0], [2.0, 0.0], [0.0, 1.0], [2.0, 1.0]));
        assert!(!crosses([0.0, 0.0], [0.0, 0.0], [0.0, 1.0], [2.0, 1.0]));
    }
}
