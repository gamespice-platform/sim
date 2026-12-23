//! The mesh maths of zee-gs-weapons' sights: where a model's own sight is (`zee_own_sight.gd`) and the cone cut out
//! of what stands in the aim line (`zee_sight_cut.gd`). Run once per model, over every triangle of it.
//! Engine vector math in `f32` and script floats in `f64`, in the script's order, so both give the same bits.

use gs_sim_math::{Vec3, Xform, lerp_f32, maxf, minf};

/// The mesh seen from its side: its extent along the sight line, and the first hit from behind at each height.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sweep {
    pub t_min: f64,
    pub t_max: f64,
    pub centre: f64,
    pub y_max: f64,
    pub hits: Vec<f32>,
}

/// The script's `_scan`: three corners per triangle, cut at its middle along `side`, swept from the top down over
/// `depth` of its length in `steps` heights. `None` for a mesh with no length along `forward`.
pub fn sweep(
    corners: &[Vec3],
    forward: Vec3,
    side: Vec3,
    steps: usize,
    depth: f64,
) -> Option<Sweep> {
    let (mut t_min, mut t_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut s_min, mut s_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut y_max = f64::NEG_INFINITY;
    for p in corners {
        let t = f64::from(p.dot(forward));
        let s = f64::from(p.dot(side));
        t_min = minf(t_min, t);
        t_max = maxf(t_max, t);
        s_min = minf(s_min, s);
        s_max = maxf(s_max, s);
        y_max = maxf(y_max, f64::from(p.y));
    }
    let length = t_max - t_min;
    if length <= 0.0 || !length.is_finite() || steps == 0 {
        return None;
    }
    let centre = (s_min + s_max) * 0.5;
    let dy = depth * length / steps as f64;
    let mut hits = vec![f32::INFINITY; steps];
    for tri in corners.as_chunks::<3>().0 {
        if let Some(seg) = slice(tri, forward, side, centre) {
            walk(&mut hits, seg, y_max, dy);
        }
    }
    Some(Sweep {
        t_min,
        t_max,
        centre,
        y_max,
        hits,
    })
}

/// One triangle cut by the plane at `s` along `side`: `[t1, y1, t2, y2]`.
fn slice(tri: &[Vec3], forward: Vec3, side: Vec3, s: f64) -> Option<[f32; 4]> {
    let mut points = [[0.0f32; 2]; 3];
    let mut found = 0;
    for k in 0..3 {
        let (a, b) = (tri[k], tri[(k + 1) % 3]);
        let sa = f64::from(a.dot(side)) - s;
        let sb = f64::from(b.dot(side)) - s;
        if sa * sb > 0.0 || sa == sb {
            continue;
        }
        let p = lerp(a, b, sa / (sa - sb));
        points[found] = [p.dot(forward), p.y];
        found += 1;
    }
    let [a, b, _] = points;
    (found >= 2 && a != b).then_some([a[0], a[1], b[0], b[1]])
}

/// Puts one segment's hits into the heights it spans, one step wider each side for float rounding.
fn walk(hits: &mut [f32], seg: [f32; 4], y_max: f64, dy: f64) {
    let [x, y, z, w] = seg.map(f64::from);
    if y == w {
        return;
    }
    let first = (((y_max - maxf(y, w)) / dy - 0.5).ceil() as i64 - 1).max(0);
    let last = (((y_max - minf(y, w)) / dy - 0.5).floor() as i64 + 1).min(hits.len() as i64 - 1);
    for i in first..=last {
        let at = y_max - dy * (i as f64 + 0.5);
        if (y - at) * (w - at) > 0.0 {
            continue;
        }
        let hit = &mut hits[i as usize];
        *hit = minf(f64::from(*hit), x + (z - x) * ((at - y) / (w - y))) as f32;
    }
}

fn lerp(a: Vec3, b: Vec3, weight: f64) -> Vec3 {
    let w = weight as f32;
    Vec3::new(
        lerp_f32(a.x, b.x, w),
        lerp_f32(a.y, b.y, w),
        lerp_f32(a.z, b.z, w),
    )
}

/// The least and greatest dot of `dir` with `verts`; `None` with none.
pub fn span(verts: &[Vec3], dir: Vec3) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in verts {
        let d = f64::from(v.dot(dir));
        lo = minf(lo, d);
        hi = maxf(hi, d);
    }
    (lo <= hi).then_some((lo, hi))
}

/// A side of the region: a point is inside when `normal.dot(p) - d <= 0` for every one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f64,
}

impl Plane {
    fn over(&self, p: Vec3) -> f64 {
        f64::from(self.normal.dot(p)) - self.d
    }

    fn misses(&self, p: Vec3) -> bool {
        f64::from(self.normal.dot(p)) > self.d
    }
}

/// How deep along `axis` the nearest of `verts` inside the region is, at or past `from`; infinite with none.
pub fn nearest_inside(
    verts: &[Vec3],
    to_space: &Xform,
    planes: &[Plane],
    eye: Vec3,
    axis: Vec3,
    from: f64,
) -> f64 {
    let mut best = f64::INFINITY;
    for v in verts {
        let p = to_space.xform(*v);
        let d = f64::from((p - eye).dot(axis));
        if d < from || d >= best || planes.iter().any(|plane| plane.over(p) > 0.0) {
            continue;
        }
        best = d;
    }
    best
}

/// A surface with the region taken out: each new corner is a source triangle and its weights on that triangle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceCut {
    corners: Vec<([usize; 3], Vec3)>,
    pub removed: i64,
    /// The corners of what was taken away.
    pub points: Vec<Vec3>,
}

impl SurfaceCut {
    /// The script's `_cut_surface` (an empty `index` is the corners in order); `None` when an index is out of range.
    pub fn new(verts: &[Vec3], index: &[i32], to_space: &Xform, planes: &[Plane]) -> Option<Self> {
        let world: Vec<Vec3> = verts.iter().map(|v| to_space.xform(*v)).collect();
        let mut out = Self::default();
        let count = if index.is_empty() {
            verts.len()
        } else {
            index.len()
        };
        let at = |i: usize| match index.get(i) {
            Some(id) => usize::try_from(*id).ok(),
            None => Some(i),
        };
        for i in (0..count / 3).map(|t| t * 3) {
            let ids = [at(i)?, at(i + 1)?, at(i + 2)?];
            let p = [
                *world.get(ids[0])?,
                *world.get(ids[1])?,
                *world.get(ids[2])?,
            ];
            out.triangle(ids, p, planes);
        }
        Some(out)
    }

    fn triangle(&mut self, ids: [usize; 3], p: [Vec3; 3], planes: &[Plane]) {
        let whole = vec![
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        if planes.iter().any(|q| p.iter().all(|c| q.misses(*c))) {
            self.fan(ids, &whole);
            return;
        }
        let mut poly = whole.clone();
        let mut pieces = Vec::new();
        for plane in planes {
            let (outside, inside) = split(&poly, &p, plane);
            if !outside.is_empty() {
                pieces.push(outside);
            }
            poly = inside;
            if poly.is_empty() {
                self.fan(ids, &whole);
                return;
            }
        }
        self.removed += 1;
        self.points.extend(poly.iter().map(|b| weigh(&p, *b)));
        for piece in &pieces {
            self.fan(ids, piece);
        }
    }

    fn fan(&mut self, ids: [usize; 3], piece: &[Vec3]) {
        for k in 1..piece.len().saturating_sub(1) {
            for b in [piece[0], piece[k], piece[k + 1]] {
                self.corners.push((ids, b));
            }
        }
    }

    /// One attribute of the new corners, blended in `f32` as the engine's vectors and colours are.
    pub fn blend<const N: usize>(&self, src: &[[f32; N]]) -> Vec<[f32; N]> {
        let row = |i: usize| src.get(i).copied().unwrap_or([0.0; N]);
        self.corners
            .iter()
            .map(|(ids, b)| {
                let [p, q, r] = ids.map(row);
                std::array::from_fn(|k| p[k] * b.x + q[k] * b.y + r[k] * b.z)
            })
            .collect()
    }

    /// Four floats a vertex, blended in `f64` as the script does over a packed array.
    pub fn blend_tangents(&self, src: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.corners.len() * 4);
        for (ids, b) in &self.corners {
            for k in 0..4 {
                let [p, q, r] = ids.map(|i| src.get(4 * i + k).copied().map_or(0.0, f64::from));
                let sum = p * f64::from(b.x) + q * f64::from(b.y) + r * f64::from(b.z);
                out.push(sum as f32);
            }
        }
        out
    }
}

fn weigh(p: &[Vec3; 3], b: Vec3) -> Vec3 {
    Vec3::new(
        p[0].x * b.x + p[1].x * b.y + p[2].x * b.z,
        p[0].y * b.x + p[1].y * b.y + p[2].y * b.z,
        p[0].z * b.x + p[1].z * b.y + p[2].z * b.z,
    )
}

/// Splits a convex polygon of weights on `p` by a plane: outside, inside; a side under three corners is empty.
fn split(poly: &[Vec3], p: &[Vec3; 3], plane: &Plane) -> (Vec<Vec3>, Vec<Vec3>) {
    let (mut outside, mut inside) = (Vec::new(), Vec::new());
    for (k, a) in poly.iter().enumerate() {
        let b = poly[(k + 1) % poly.len()];
        let fa = plane.over(weigh(p, *a));
        let fb = plane.over(weigh(p, b));
        if fa > 0.0 {
            outside.push(*a);
        } else {
            inside.push(*a);
        }
        if (fa > 0.0) != (fb > 0.0) {
            let c = lerp(*a, b, fa / (fa - fb));
            outside.push(c);
            inside.push(c);
        }
    }
    let keep = |side: Vec<Vec3>| if side.len() >= 3 { side } else { Vec::new() };
    (keep(outside), keep(inside))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);
    const SIDE: Vec3 = Vec3::new(-1.0, 0.0, 0.0);

    #[test]
    fn a_ramp_is_hit_further_forward_the_higher_the_height() {
        // One triangle across x = 0, rising from the back (z 0) to the front (z -1).
        let tri = [
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, -1.0),
        ];
        let got = sweep(&tri, FORWARD, SIDE, 10, 1.0).expect("a sweep");
        assert_eq!(
            (got.t_min, got.t_max, got.centre, got.y_max),
            (0.0, 1.0, 0.0, 1.0)
        );
        for (i, hit) in got.hits.iter().enumerate() {
            let y = 1.0 - 0.1 * (i as f32 + 0.5);
            assert!((hit - y).abs() < 1e-6, "{i}: {hit}");
        }
    }

    #[test]
    fn nothing_to_sweep() {
        assert_eq!(sweep(&[], FORWARD, SIDE, 10, 1.0), None);
        let flat = [Vec3::default(); 3];
        assert_eq!(sweep(&flat, FORWARD, SIDE, 10, 1.0), None);
        assert_eq!(span(&[], FORWARD), None);
    }

    /// The half space x <= 0.
    fn left() -> [Plane; 1] {
        [Plane {
            normal: Vec3::new(1.0, 0.0, 0.0),
            d: 0.0,
        }]
    }

    #[test]
    fn a_cut_keeps_the_part_outside() {
        let verts = [
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0),
        ];
        let cut = SurfaceCut::new(&verts, &[0, 1, 2], &Xform::IDENTITY, &left()).expect("in range");
        assert_eq!(cut.removed, 1);
        let kept = cut.blend(&verts.map(|v| [v.x, v.y, v.z]));
        assert_eq!(kept.len(), 6);
        assert!(kept.iter().all(|v| v[0] >= -1e-6), "{kept:?}");
        assert!(cut.points.iter().all(|v| v.x <= 1e-6));
        assert_eq!(cut.blend_tangents(&[1.0; 12]).len(), 24);
    }

    #[test]
    fn a_triangle_clear_of_the_region_stays_whole() {
        let verts = [1.0, 2.0, 3.0].map(|x| Vec3::new(x, x * x, 0.0));
        let cut = SurfaceCut::new(&verts, &[], &Xform::IDENTITY, &left()).expect("in range");
        assert_eq!(cut.removed, 0);
        assert_eq!(
            cut.blend(&verts.map(|v| [v.x, v.y])),
            verts.map(|v| [v.x, v.y])
        );
        assert_eq!(
            SurfaceCut::new(&verts, &[0, 1, 3], &Xform::IDENTITY, &left()),
            None
        );
    }

    #[test]
    fn the_nearest_inside_is_past_the_start() {
        let verts = [-5.0, -3.0, -1.0].map(|z| Vec3::new(-1.0, 0.0, z));
        let near = |from| {
            nearest_inside(
                &verts,
                &Xform::IDENTITY,
                &left(),
                Vec3::default(),
                FORWARD,
                from,
            )
        };
        assert_eq!((near(0.0), near(2.0)), (1.0, 3.0));
        assert_eq!(near(6.0), f64::INFINITY);
        assert_eq!(span(&verts, FORWARD), Some((1.0, 5.0)));
    }
}
