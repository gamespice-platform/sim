//! Map solids seen from above, as one 2D mesh: each solid's footprint, ordered by height so a wall draws over its floor.

/// A solid wider than this on both axes is a sealing slab, not a building.
const SLAB: f32 = 300.0;
/// Footprints smaller than this (square metres) are not drawn.
const SPECK: f64 = 0.05;

struct Piece {
    low: f32,
    high: f32,
    ring: Vec<[f32; 2]>,
}

/// Solids added one by one, then meshed.
#[derive(Default)]
pub struct Footprints {
    pieces: Vec<Piece>,
}

/// The mesh: `vertices` are world (x, z), `heights` each vertex's solid's (lowest, highest) y.
#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<[f32; 2]>,
    pub heights: Vec<[f32; 2]>,
    pub fill: Vec<i32>,
    pub lines: Vec<i32>,
}

impl Footprints {
    /// One convex solid, by its corners in world space.
    pub fn add(&mut self, points: &[[f32; 3]]) {
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut flat: Vec<[f32; 2]> = Vec::with_capacity(points.len());
        for p in points {
            low = low.min(p[1]);
            high = high.max(p[1]);
            flat.push([p[0], p[2]]);
        }
        let ring = hull(flat);
        if ring.len() < 3 || area(&ring) < SPECK {
            return;
        }
        let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for p in &ring {
            for axis in 0..2 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        if max[0] - min[0] > SLAB && max[1] - min[1] > SLAB {
            return;
        }
        self.pieces.push(Piece { low, high, ring });
    }

    pub fn mesh(mut self) -> Mesh {
        self.pieces.sort_by(|a, b| order(a.high, b.high));
        let mut out = Mesh::default();
        for piece in &self.pieces {
            let base = out.vertices.len() as i32;
            let n = piece.ring.len() as i32;
            for p in &piece.ring {
                out.vertices.push(*p);
                out.heights.push([piece.low, piece.high]);
            }
            for i in 1..n - 1 {
                out.fill.extend_from_slice(&[base, base + i, base + i + 1]);
            }
            for i in 0..n {
                out.lines.extend_from_slice(&[base + i, base + (i + 1) % n]);
            }
        }
        out
    }
}

/// As the script's `<` orders them: -0 and 0 are equal.
fn order(a: f32, b: f32) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// The convex hull, counter-clockwise, without the repeated first point (monotone chain).
fn hull(mut points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    points.sort_by(|a, b| order(a[0], b[0]).then(order(a[1], b[1])));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(points.len() * 2);
    for &p in &points {
        while out.len() >= 2 && cross(out[out.len() - 2], out[out.len() - 1], p) <= 0.0 {
            out.pop();
        }
        out.push(p);
    }
    let lower = out.len() + 1;
    for &p in points.iter().rev().skip(1) {
        while out.len() >= lower && cross(out[out.len() - 2], out[out.len() - 1], p) <= 0.0 {
            out.pop();
        }
        out.push(p);
    }
    out.pop();
    out
}

/// Summed in f64, as the script sums it.
fn area(ring: &[[f32; 2]]) -> f64 {
    let mut sum = 0.0f64;
    for i in 1..ring.len().saturating_sub(1) {
        sum += f64::from(cross(ring[0], ring[i], ring[i + 1]));
    }
    sum.abs() * 0.5
}

#[cfg(test)]
mod tests {
    use super::Footprints;

    fn cube(x: f32, y: f32, size: f32) -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        for i in 0..8u32 {
            let at = |bit: u32| if i & bit != 0 { size } else { 0.0 };
            out.push([x + at(1), y + at(2), at(4)]);
        }
        out
    }

    #[test]
    fn a_box_is_a_quad_and_the_higher_one_draws_last() {
        let mut solids = Footprints::default();
        solids.add(&cube(10.0, 5.0, 2.0));
        solids.add(&cube(0.0, 0.0, 2.0));
        solids.add(&cube(0.0, 0.0, 400.0));
        let mesh = solids.mesh();
        assert_eq!(
            (mesh.vertices.len(), mesh.fill.len(), mesh.lines.len()),
            (8, 12, 16)
        );
        assert_eq!(mesh.heights[0], [0.0, 2.0]);
        assert_eq!(mesh.heights[4], [5.0, 7.0]);
    }
}
