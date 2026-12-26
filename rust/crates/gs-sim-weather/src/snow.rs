//! A top-down height field of everything solid, and the up-facing triangles the sky reaches, cut into chunks.
//! Scalars are 64 bit and only what is stored is 32 bit, as in the script.

/// What an open column holds.
pub const OPEN: f32 = -100_000.0;

/// The area, cells and limits of a bake.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub min: [f64; 2],
    pub cells: [usize; 2],
    pub cell: f64,
    pub up_min: f64,
    pub clearance: f64,
    pub chunk: f64,
}

/// A surface's place in the world: the basis columns, then the origin.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub x: [f64; 3],
    pub y: [f64; 3],
    pub z: [f64; 3],
    pub origin: [f64; 3],
}

impl Placement {
    fn apply(&self, v: [f32; 3]) -> [f64; 3] {
        let v = v.map(f64::from);
        std::array::from_fn(|i| {
            self.x[i] * v[0] + self.y[i] * v[1] + self.z[i] * v[2] + self.origin[i]
        })
    }

    fn mirrors(&self) -> bool {
        let (x, y, z) = (&self.x, &self.y, &self.z);
        x[0] * (y[1] * z[2] - z[1] * y[2]) - y[0] * (x[1] * z[2] - z[1] * x[2])
            + z[0] * (x[1] * y[2] - y[1] * x[2])
            < 0.0
    }
}

/// A triangle in the world with its slopes and the rows of cells it spans.
#[derive(Clone, Copy, Default)]
struct Triangle {
    p: [[f64; 3]; 3],
    slope: [f64; 2],
    /// Twice the area seen from above, positive when it faces up.
    area: f64,
    first: i64,
    last: i64,
}

impl Triangle {
    fn new(p: [[f64; 3]; 3], field: &Field) -> Self {
        let [a, b, c] = p;
        let e = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let f = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let area = e[0] * f[2] - e[2] * f[0];
        // Written so that a NaN counts as flat too.
        if !(area.abs() >= 1e-9 && area.is_finite()) {
            return Self {
                p,
                last: -1,
                ..Self::default()
            };
        }
        let low = a[2].min(b[2].min(c[2]));
        let high = a[2].max(b[2].max(c[2]));
        Self {
            p,
            slope: [
                (e[1] * f[2] - e[2] * f[1]) / area,
                (e[0] * f[1] - e[1] * f[0]) / area,
            ],
            area,
            first: field.first(low, 1),
            last: field.last(high, 1),
        }
    }

    /// The columns under the triangle on `row`, and its height at column 0's centre line, or nothing.
    fn span(&self, row: i64, field: &Field) -> Option<(i64, i64, f64)> {
        let z = field.min[1] + (row as f64 + 0.5) * field.cell;
        let [a, b, c] = self.p;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (s, t) in [(a, b), (b, c), (c, a)] {
            if (z < s[2] && z < t[2]) || (z > s[2] && z > t[2]) || s[2] == t[2] {
                continue;
            }
            let x = s[0] + (t[0] - s[0]) * ((z - s[2]) / (t[2] - s[2]));
            lo = lo.min(x);
            hi = hi.max(x);
        }
        if hi < lo {
            return None;
        }
        Some((
            field.first(lo, 0),
            field.last(hi, 0),
            a[1] + (z - a[2]) * self.slope[1],
        ))
    }

    fn height(&self, base: f64, col: i64, field: &Field) -> f64 {
        base + (field.min[0] + (col as f64 + 0.5) * field.cell - self.p[0][0]) * self.slope[0]
    }
}

impl Field {
    fn first(&self, at: f64, axis: usize) -> i64 {
        (((at - self.min[axis]) / self.cell - 0.5).ceil() as i64).max(0)
    }

    fn last(&self, at: f64, axis: usize) -> i64 {
        (((at - self.min[axis]) / self.cell - 0.5).floor() as i64).min(self.cells[axis] as i64 - 1)
    }

    fn column(&self, at: f64, axis: usize) -> i64 {
        (((at - self.min[axis]) / self.cell).floor() as i64).clamp(0, self.cells[axis] as i64 - 1)
    }
}

/// One chunk's triangles, three corners each.
#[derive(Clone, Default)]
pub struct Chunk {
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

/// The bake: surfaces go in through [`SnowBake::raster`], then [`SnowBake::cull`] files what the sky reaches.
#[derive(Default)]
pub struct SnowBake {
    field: Option<Field>,
    heights: Vec<f32>,
    up: Vec<[[f32; 3]; 3]>,
    chunks: Vec<Chunk>,
    wide: usize,
    triangle: usize,
    row: Option<i64>,
    culled: usize,
}

impl SnowBake {
    pub fn begin(&mut self, mut field: Field) {
        field.cells = field.cells.map(|n| n.max(1));
        let across = |n: usize| (n as f64 * field.cell / field.chunk) as usize + 1;
        self.wide = across(field.cells[0]);
        self.chunks = vec![Chunk::default(); self.wide * across(field.cells[1])];
        self.heights = vec![OPEN; field.cells[0] * field.cells[1]];
        self.up.clear();
        self.triangle = 0;
        self.row = None;
        self.culled = 0;
        self.field = Some(field);
    }

    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    /// Puts triangles of a surface into the field until `left` or the surface runs out; true when it is all in.
    /// `corner` answers a corner of the surface by its place in the triangle list.
    pub fn raster(
        &mut self,
        count: usize,
        corner: impl Fn(usize) -> Option<[f32; 3]>,
        place: &Placement,
        left: &mut i64,
    ) -> bool {
        let Some(field) = self.field else {
            return true;
        };
        let flip = place.mirrors();
        while self.triangle < count {
            if *left <= 0 {
                return false;
            }
            let at = self.triangle * 3;
            let (Some(a), Some(b), Some(c)) = (corner(at), corner(at + 1), corner(at + 2)) else {
                self.triangle += 1;
                continue;
            };
            let t = Triangle::new([a, b, c].map(|v| place.apply(v)), &field);
            if self.row.is_none() {
                *left -= 4;
                self.keep_if_up(&t, flip, field.up_min);
            }
            let mut row = self.row.unwrap_or(t.first);
            while row <= t.last {
                if *left <= 0 {
                    self.row = Some(row);
                    return false;
                }
                *left -= self.fill(&t, row, &field);
                row += 1;
            }
            self.row = None;
            self.triangle += 1;
        }
        self.triangle = 0;
        true
    }

    fn keep_if_up(&mut self, t: &Triangle, flip: bool, up_min: f64) {
        let area = if flip { -t.area } else { t.area };
        let [x, z] = t.slope.map(|s| -s);
        // As the script: a slope that is not a number is kept out by the area alone.
        if area <= 0.0 || 1.0 / (x * x + 1.0 + z * z).sqrt() < up_min {
            return;
        }
        let [a, b, c] = t.p.map(|p| p.map(|v| v as f32));
        self.up.push(if flip { [a, c, b] } else { [a, b, c] });
    }

    fn fill(&mut self, t: &Triangle, row: i64, field: &Field) -> i64 {
        let Some((from, to, base)) = t.span(row, field) else {
            return 2;
        };
        if to < from {
            return 2;
        }
        let line = row as usize * field.cells[0];
        let cells = &mut self.heights[line + from as usize..=line + to as usize];
        for (col, cell) in (from..).zip(cells) {
            let y = t.height(base, col, field);
            if y > f64::from(*cell) {
                *cell = y as f32;
            }
        }
        2 + to - from + 1
    }

    /// Files up-facing triangles with a cell open to the sky until `left` or they run out; true when all are done.
    pub fn cull(&mut self, left: &mut i64) -> bool {
        let Some(field) = self.field else {
            return true;
        };
        while let Some(&up) = self.up.get(self.culled) {
            if *left <= 0 {
                return false;
            }
            let t = Triangle::new(up.map(|p| p.map(f64::from)), &field);
            let [a, b, c] = t.p;
            let middle: [f64; 3] = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.0);
            let mut open = false;
            if self.row.is_none() {
                *left -= 4;
                // A triangle smaller than a cell may hold no cell centre: ask the cell its middle is in.
                let at = field.column(middle[2], 1) as usize * field.cells[0]
                    + field.column(middle[0], 0) as usize;
                open = middle[1] >= f64::from(self.heights[at]) - field.clearance;
            }
            let mut row = self.row.unwrap_or(t.first);
            while !open && row <= t.last {
                if *left <= 0 {
                    self.row = Some(row);
                    return false;
                }
                *left -= 2;
                open = self.is_row_open(&t, row, &field, left);
                row += 1;
            }
            if open {
                self.file(&t, middle, up, &field);
            }
            self.row = None;
            self.culled += 1;
        }
        true
    }

    fn is_row_open(&self, t: &Triangle, row: i64, field: &Field, left: &mut i64) -> bool {
        let Some((from, to, base)) = t.span(row, field) else {
            return false;
        };
        let line = row as usize * field.cells[0];
        for col in from..=to {
            *left -= 1;
            let covered = f64::from(self.heights[line + col as usize]);
            if t.height(base, col, field) >= covered - field.clearance {
                return true;
            }
        }
        false
    }

    fn file(&mut self, t: &Triangle, middle: [f64; 3], corners: [[f32; 3]; 3], field: &Field) {
        let deep = self.chunks.len() / self.wide;
        let chunk = |axis: usize, n: usize| {
            let at = (middle[axis * 2] - field.min[axis]) / field.chunk;
            (at.floor() as i64).clamp(0, n as i64 - 1) as usize
        };
        let id = chunk(1, deep) * self.wide + chunk(0, self.wide);
        let [x, z] = t.slope;
        let length = (x * x + 1.0 + z * z).sqrt();
        let normal = [-x / length, 1.0 / length, -z / length].map(|v| v as f32);
        self.chunks[id].vertices.extend(corners);
        self.chunks[id].normals.extend([normal; 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT: Placement = Placement {
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
        z: [0.0, 0.0, 1.0],
        origin: [0.0; 3],
    };

    fn quad(half: f32, y: f32) -> Vec<[f32; 3]> {
        let p = |x: f32, z: f32| [x * half, y, z * half];
        vec![
            p(-1.0, -1.0),
            p(1.0, -1.0),
            p(1.0, 1.0),
            p(-1.0, -1.0),
            p(1.0, 1.0),
            p(-1.0, 1.0),
        ]
    }

    fn bake(surfaces: &[(Vec<[f32; 3]>, Placement)], budget: i64) -> SnowBake {
        let mut bake = SnowBake::default();
        bake.begin(Field {
            min: [-10.0, -10.0],
            cells: [40, 40],
            cell: 0.5,
            up_min: 0.5,
            clearance: 0.4,
            chunk: 8.0,
        });
        for (v, place) in surfaces {
            while !bake.raster(
                v.len() / 3,
                |i| v.get(i).copied(),
                place,
                &mut budget.clone(),
            ) {}
        }
        while !bake.cull(&mut budget.clone()) {}
        bake
    }

    fn corners(bake: &SnowBake) -> usize {
        bake.chunks().iter().map(|c| c.vertices.len()).sum()
    }

    #[test]
    fn a_roof_keeps_the_floor_under_it_bare() {
        let b = bake(&[(quad(2.0, 0.0), FLAT), (quad(4.0, 3.0), FLAT)], 1_000_000);
        assert_eq!(corners(&b), 6, "the roof alone");
        assert_eq!(b.heights()[20 * 40 + 20], 3.0);
        assert_eq!(b.heights()[0], OPEN);
    }

    #[test]
    fn a_ceiling_and_a_wall_take_none() {
        let mut down = quad(4.0, 3.0);
        down.reverse();
        let wall = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 5.0, 0.0]];
        assert_eq!(corners(&bake(&[(down, FLAT), (wall, FLAT)], 1000)), 0);
    }

    #[test]
    fn a_mirrored_floor_still_faces_up() {
        let mirrored = Placement {
            x: [-1.0, 0.0, 0.0],
            ..FLAT
        };
        assert_eq!(corners(&bake(&[(quad(4.0, 0.0), mirrored)], 1000)), 6);
    }

    #[test]
    fn the_budget_changes_nothing_but_the_steps() {
        let map = [(quad(9.0, 0.0), FLAT), (quad(4.0, 3.0), FLAT)];
        let (one, many) = (bake(&map, 1_000_000), bake(&map, 5));
        assert_eq!(one.heights(), many.heights());
        for (a, b) in one.chunks().iter().zip(many.chunks()) {
            assert_eq!(a.vertices, b.vertices);
        }
    }

    #[test]
    fn broken_input_is_survived() {
        let bad = vec![[f32::NAN; 3], [1.0, 0.0, 0.0], [f32::INFINITY, 0.0, 1.0]];
        let far = vec![[-1e9, 0.0, -1e9], [1e9, 0.0, -1e9], [1e9, 0.0, 1e9]];
        assert_eq!(bake(&[(bad, FLAT), (far, FLAT)], 100).heights().len(), 1600);
        assert!(SnowBake::default().cull(&mut 10));
    }
}
