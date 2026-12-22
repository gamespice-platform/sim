//! gs-vehicle's `GSVehicleDebris.carve`: which triangles of a mesh have their middle inside a box, and the box of
//! the ones that do. `f32` in the engine's order, so both ends pick the same triangles.

use gs_sim_math::Vec3;

/// The region that is cut out, and the bounds of everything cut so far, over any number of surfaces.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cutter {
    at: Vec3,
    size: Vec3,
    bounds: Option<(Vec3, Vec3)>,
}

/// One surface's indices, sorted into the ones that stay and the ones that come off.
#[derive(Clone, Debug, Default)]
pub struct Split {
    pub kept: Vec<i32>,
    pub cut: Vec<i32>,
}

impl Cutter {
    pub fn new(at: Vec3, size: Vec3) -> Self {
        Self {
            at,
            size,
            bounds: None,
        }
    }

    /// Position and size of the box round every cut corner; zero when nothing was cut.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.bounds.unwrap_or_default()
    }

    /// Sorts the triangles of one surface; an empty `idx` takes the corners in order. A triangle naming a corner that
    /// is not there is dropped.
    pub fn split(&mut self, verts: &[Vec3], idx: &[i32]) -> Split {
        let mut out = Split::default();
        if idx.is_empty() {
            let n = i32::try_from(verts.len()).unwrap_or(i32::MAX);
            for k in 0..n / 3 {
                self.sort([k * 3, k * 3 + 1, k * 3 + 2], verts, &mut out);
            }
        }
        for tri in idx.as_chunks::<3>().0 {
            self.sort(*tri, verts, &mut out);
        }
        out
    }

    fn sort(&mut self, tri: [i32; 3], verts: &[Vec3], out: &mut Split) {
        let corner = |i: i32| usize::try_from(i).ok().and_then(|i| verts.get(i)).copied();
        let (Some(a), Some(b), Some(c)) = (corner(tri[0]), corner(tri[1]), corner(tri[2])) else {
            return;
        };
        if self.has(((a + b) + c).div_scalar(3.0)) {
            out.cut.extend_from_slice(&tri);
            for p in [a, b, c] {
                self.grow(p);
            }
        } else {
            out.kept.extend_from_slice(&tri);
        }
    }

    fn has(&self, p: Vec3) -> bool {
        let end = self.at + self.size;
        !(p.x < self.at.x
            || p.y < self.at.y
            || p.z < self.at.z
            || p.x > end.x
            || p.y > end.y
            || p.z > end.z)
    }

    /// `AABB.expand`: the end is the position plus the size, rounded again each time as the engine does.
    fn grow(&mut self, p: Vec3) {
        let Some((at, size)) = self.bounds else {
            self.bounds = Some((p, Vec3::default()));
            return;
        };
        let end = at + size;
        let lo = Vec3::new(at.x.min(p.x), at.y.min(p.y), at.z.min(p.z));
        let hi = Vec3::new(end.x.max(p.x), end.y.max(p.y), end.z.max(p.z));
        self.bounds = Some((lo, hi - lo));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad() -> Vec<Vec3> {
        [0.0, 10.0]
            .iter()
            .flat_map(|&x| {
                [
                    Vec3::new(x, 0.0, 0.0),
                    Vec3::new(x + 1.0, 0.0, 0.0),
                    Vec3::new(x, 1.0, 0.0),
                ]
            })
            .collect()
    }

    #[test]
    fn a_triangle_goes_by_its_middle() {
        let mut c = Cutter::new(Vec3::new(9.0, -1.0, -1.0), Vec3::new(3.0, 3.0, 2.0));
        let s = c.split(&quad(), &[]);
        assert_eq!((s.kept, s.cut), (vec![0, 1, 2], vec![3, 4, 5]));
        assert_eq!(
            c.bounds(),
            (Vec3::new(10.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0))
        );
    }

    #[test]
    fn a_missing_corner_drops_the_triangle() {
        let mut c = Cutter::new(Vec3::default(), Vec3::new(1.0, 1.0, 1.0));
        let s = c.split(&quad(), &[0, 1, 99, 0, 1, 2, 4]);
        assert_eq!((s.kept.len(), s.cut), (0, vec![0, 1, 2]));
    }
}
