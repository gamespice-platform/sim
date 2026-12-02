//! Godot Physics' separating-axis solver (`godot_collision_solver_3d_sat.cpp`) for an upright
//! capsule against the mirror's shapes: the contacts behind `rest_info` and the overlap test
//! behind `intersect_shape`. Ported line for line in the engine's f32 order: the axes each shape
//! pair tests, the support features (`get_supports`) the contacts are built from, the collector's
//! normal flip and swap, and `solve_concave`'s local cull. The mirror owns the walk over shapes.

use crate::gjk::{
    Aabb, F3, GShape, Geom, Xf, add, cross, dot, len, lsq, mul, neg, normalized, sub,
};
use crate::hull::{HullMesh, plane_normal};

/// `face_support_threshold`.
const FACE_THR: f64 = 0.9998;
/// `edge_support_threshold`; the lower bound is `sqrt(1 - t * t)`, computed in doubles.
const EDGE_THR: f64 = 0.999_999_98;
/// `_BACKFACE_NORMAL_THRESHOLD`.
const BACKFACE: f64 = -0.0002;
/// `max_supports` (and the clipper's own limit is larger).
const MAX_SUPPORTS: usize = 16;
/// `CMP_EPSILON`, `is_zero_approx`'s bound.
const CMP_EPS: f32 = 0.00001;

fn edge_lower() -> f64 {
    (1.0 - EDGE_THR * EDGE_THR).sqrt()
}

/// `Basis::xform`.
fn bx(xf: &Xf, v: F3) -> F3 {
    [dot(xf.rows[0], v), dot(xf.rows[1], v), dot(xf.rows[2], v)]
}

/// `Transform3D::xform_inv`: the transposed basis of `v - origin`.
fn xf_inv(xf: &Xf, v: F3) -> F3 {
    xf.xform_inv(sub(v, xf.origin))
}

/// `Basis::inverse().transposed()`, as rows.
fn inverse_transposed(xf: &Xf) -> [F3; 3] {
    let r = &xf.rows;
    let cofac =
        |r1: usize, c1: usize, r2: usize, c2: usize| r[r1][c1] * r[r2][c2] - r[r1][c2] * r[r2][c1];
    let co = [cofac(1, 1, 2, 2), cofac(1, 2, 2, 0), cofac(1, 0, 2, 1)];
    let det = r[0][0] * co[0] + r[0][1] * co[1] + r[0][2] * co[2];
    let s = 1.0 / det;
    let inv = [
        [co[0] * s, cofac(0, 2, 2, 1) * s, cofac(0, 1, 1, 2) * s],
        [co[1] * s, cofac(0, 0, 2, 2) * s, cofac(0, 2, 1, 0) * s],
        [co[2] * s, cofac(0, 1, 2, 0) * s, cofac(0, 0, 1, 1) * s],
    ];
    [0, 1, 2].map(|i| [inv[0][i], inv[1][i], inv[2][i]])
}

fn zero_approx(v: F3) -> bool {
    v.iter().all(|c| c.abs() < CMP_EPS)
}

/// `Plane(a, b, c)`: normal and offset.
fn plane3(a: F3, b: F3, c: F3) -> (F3, f32) {
    let n = plane_normal(a, b, c);
    (n, dot(n, a))
}

/// One shape as the solver sees it, in its own space.
#[derive(Clone, Copy)]
enum Sh<'a> {
    /// `CapsuleShape3D`: radius and whole height.
    Capsule {
        r: f32,
        h: f32,
    },
    Box(F3),
    Hull {
        verts: &'a [F3],
        extreme: usize,
        mesh: &'a HullMesh,
    },
    /// A concave shape's face as `GodotFaceShape3D`, `normal` its local plane normal.
    Face {
        v: [F3; 3],
        normal: F3,
    },
}

/// A support feature: 1 point, 2 (edge) or more (face).
struct Sup {
    pts: [F3; MAX_SUPPORTS],
    n: usize,
}

impl Sup {
    fn of(p: &[F3]) -> Sup {
        let mut pts = [[0.0; 3]; MAX_SUPPORTS];
        let n = p.len().min(MAX_SUPPORTS);
        pts[..n].copy_from_slice(&p[..n]);
        Sup { pts, n }
    }

    /// Godot's `FeatureType`: point 0, edge 1, face 2.
    fn kind(&self) -> usize {
        self.n.min(3) - 1
    }
}

/// `GodotConvexPolygonShape3D`'s support vertex: the first with the largest `n . v`.
fn argmax(verts: &[F3], n: F3) -> usize {
    let (mut best, mut max) = (0, 0.0_f32);
    for (i, v) in verts.iter().enumerate() {
        let d = dot(n, *v);
        if i == 0 || d > max {
            max = d;
            best = i;
        }
    }
    best
}

impl Sh<'_> {
    /// `project_range` along world `n` posed at `xf`.
    fn project(&self, n: F3, xf: &Xf) -> (f32, f32) {
        match *self {
            Sh::Capsule { r, h } => {
                let mut l = mul(normalized(xf.xform_inv(n)), r);
                let half = h * 0.5 - r;
                l[1] += if l[1] > 0.0 { half } else { -half };
                (dot(n, xf.xform(neg(l))), dot(n, xf.xform(l)))
            }
            Sh::Box(he) => {
                let local = xf.xform_inv(n).map(f32::abs);
                let length = dot(local, he);
                let distance = dot(n, xf.origin);
                (distance - length, distance + length)
            }
            Sh::Hull { verts, extreme, .. } if verts.len() > 3 * extreme => {
                let l = normalized(xf.xform_inv(n));
                let lo = dot(n, xf.xform(verts[argmax(verts, neg(l))]));
                let hi = dot(n, xf.xform(verts[argmax(verts, l)]));
                (lo, hi)
            }
            Sh::Hull { verts, .. } => span(verts.iter().copied(), n, xf),
            Sh::Face { v, .. } => span(v.into_iter(), n, xf),
        }
    }

    /// `get_supports` for local unit `n`.
    fn supports(&self, n: F3) -> Sup {
        match *self {
            Sh::Capsule { r, h } => {
                let d = n[1];
                let half = h * 0.5 - r;
                if half > 0.0 && f64::from(d.abs()) < edge_lower() {
                    let flat = mul(normalized([n[0], 0.0, n[2]]), r);
                    let mut a = flat;
                    let mut b = flat;
                    a[1] += half;
                    b[1] -= half;
                    Sup::of(&[a, b])
                } else {
                    let mut p = mul(n, r);
                    p[1] += if d > 0.0 { half } else { -half };
                    Sup::of(&[p])
                }
            }
            Sh::Box(he) => box_supports(he, n),
            Sh::Hull { verts, mesh, .. } => {
                let vtx = argmax(verts, n) as u32;
                for f in &mesh.faces {
                    if f64::from(dot(f.normal, n)) > FACE_THR && f.indices.contains(&vtx) {
                        let pts: Vec<F3> = f.indices.iter().map(|&i| verts[i as usize]).collect();
                        return Sup::of(&pts);
                    }
                }
                for &[a, b] in &mesh.edges {
                    let (va, vb) = (verts[a as usize], verts[b as usize]);
                    if f64::from(dot(normalized(sub(va, vb)), n).abs()) < edge_lower()
                        && (a == vtx || b == vtx)
                    {
                        return Sup::of(&[va, vb]);
                    }
                }
                Sup::of(&[verts[vtx as usize]])
            }
            Sh::Face { v, normal } => {
                if f64::from(dot(normal, n).abs()) > FACE_THR {
                    return Sup::of(&v);
                }
                let vtx = argmax(&v, n);
                for i in 0..3 {
                    let nx = (i + 1) % 3;
                    if i != vtx && nx != vtx {
                        continue;
                    }
                    if f64::from(dot(normalized(sub(v[i], v[nx])), n).abs()) < edge_lower() {
                        return Sup::of(&[v[i], v[nx]]);
                    }
                }
                Sup::of(&[v[vtx]])
            }
        }
    }
}

fn span(verts: impl Iterator<Item = F3>, n: F3, xf: &Xf) -> (f32, f32) {
    let (mut lo, mut hi) = (0.0_f32, 0.0_f32);
    for (i, v) in verts.enumerate() {
        let d = dot(n, xf.xform(v));
        if i == 0 || d > hi {
            hi = d;
        }
        if i == 0 || d < lo {
            lo = d;
        }
    }
    (lo, hi)
}

fn box_supports(he: F3, n: F3) -> Sup {
    const NEXT: [usize; 3] = [1, 2, 0];
    const NEXT2: [usize; 3] = [2, 0, 1];
    for i in 0..3 {
        let d = n[i];
        if f64::from(d.abs()) > FACE_THR {
            let neg_side = d < 0.0;
            let mut point = [0.0_f32; 3];
            point[i] = he[i];
            const SIGN: [[f32; 2]; 4] = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]];
            let mut s = [[0.0_f32; 3]; 4];
            for j in 0..4 {
                point[NEXT[i]] = SIGN[j][0] * he[NEXT[i]];
                point[NEXT2[i]] = SIGN[j][1] * he[NEXT2[i]];
                s[j] = if neg_side { neg(point) } else { point };
            }
            if neg_side {
                s.swap(1, 2);
                s.swap(0, 3);
            }
            return Sup::of(&s);
        }
    }
    for i in 0..3 {
        if f64::from(n[i].abs()) < edge_lower() {
            let mut point = he;
            if n[NEXT[i]] < 0.0 {
                point[NEXT[i]] = -point[NEXT[i]];
            }
            if n[NEXT2[i]] < 0.0 {
                point[NEXT2[i]] = -point[NEXT2[i]];
            }
            let a = point;
            point[i] = -point[i];
            return Sup::of(&[a, point]);
        }
    }
    Sup::of(&[[0, 1, 2].map(|a| if n[a] < 0.0 { -he[a] } else { he[a] })])
}

/// `_CollectorCallback`: orients each contact's normal from A's point to B's and undoes a swap.
struct Collector<'f> {
    swap: bool,
    normal: F3,
    out: &'f mut dyn FnMut(F3, F3, F3),
}

impl Collector<'_> {
    fn call(&mut self, a: F3, b: F3, n: F3) {
        let n = if dot(n, sub(b, a)) < 0.0 { neg(n) } else { n };
        if self.swap {
            (self.out)(b, a, neg(n));
        } else {
            (self.out)(a, b, n);
        }
    }
}

/// `get_closest_point_to_segment_uncapped`.
fn uncapped(p: F3, s0: F3, s1: F3) -> F3 {
    let p = sub(p, s0);
    let n = sub(s1, s0);
    let l2 = lsq(n);
    if l2 < 1e-20 {
        return s0;
    }
    add(s0, mul(n, dot(n, p) / l2))
}

/// `_generate_contacts_from_supports`.
fn from_supports<'s>(mut a: &'s Sup, mut b: &'s Sup, cb: &mut Collector) {
    if a.kind() > b.kind() {
        std::mem::swap(&mut a, &mut b);
        cb.swap = !cb.swap;
        cb.normal = neg(cb.normal);
    }
    let (pa, pb) = (&a.pts[..a.n], &b.pts[..b.n]);
    match (a.kind(), b.kind()) {
        (0, 0) => {
            let n = cb.normal;
            cb.call(pa[0], pb[0], n);
        }
        (0, 1) => {
            let n = cb.normal;
            cb.call(pa[0], uncapped(pa[0], pb[0], pb[1]), n);
        }
        (0, _) => {
            let (n, d) = plane3(pb[0], pb[1], pb[2]);
            let p = pa[0];
            cb.call(p, sub(p, mul(n, dot(n, p) - d)), n);
        }
        (1, 1) => edge_edge(pa, pb, cb),
        _ => face_face(pa, pb, cb),
    }
}

fn edge_edge(pa: &[F3], pb: &[F3], cb: &mut Collector) {
    let rel_a = sub(pa[1], pa[0]);
    let rel_b = sub(pb[1], pb[0]);
    let c = cross(cross(rel_a, rel_b), rel_b);
    if dot(rel_a, c).abs() < CMP_EPS {
        let axis = normalized(rel_a);
        let base_a = sub(pa[0], mul(axis, dot(axis, pa[0])));
        let base_b = sub(pb[0], mul(axis, dot(axis, pb[0])));
        let mut d = [
            dot(axis, pa[0]),
            dot(axis, pa[1]),
            dot(axis, pb[0]),
            dot(axis, pb[1]),
        ];
        d.sort_by(f32::total_cmp);
        let n = cb.normal;
        cb.call(
            add(base_a, mul(axis, d[1])),
            add(base_b, mul(axis, d[1])),
            n,
        );
        cb.call(
            add(base_a, mul(axis, d[2])),
            add(base_b, mul(axis, d[2])),
            n,
        );
        return;
    }
    let d = ((dot(c, pb[0]) - dot(pa[0], c)) / dot(rel_a, c)).clamp(0.0, 1.0);
    let close_a = add(pa[0], mul(rel_a, d));
    let close_b = uncapped(close_a, pb[0], pb[1]);
    let n = cross(rel_a, rel_b);
    let l = len(n);
    let n = if l > 1e-3 { mul(n, 1.0 / l) } else { cb.normal };
    cb.call(close_a, close_b, n);
}

fn face_face(pa: &[F3], pb: &[F3], cb: &mut Collector) {
    const MAX_CLIP: usize = 32;
    let mut src: Vec<F3> = pa.to_vec();
    let (plane_n, plane_d) = plane3(pb[0], pb[1], pb[2]);
    for i in 0..pb.len() {
        let i_n = (i + 1) % pb.len();
        let clip_n = normalized(cross(sub(pb[i], pb[i_n]), plane_n));
        let clip_d = dot(clip_n, pb[i]);
        let edge = src.len() == 2;
        let mut dst: Vec<F3> = Vec::with_capacity(MAX_CLIP);
        for j in 0..src.len() {
            let j_n = (j + 1) % src.len();
            let dist0 = dot(clip_n, src[j]) - clip_d;
            let dist1 = dot(clip_n, src[j_n]) - clip_d;
            if dist0 <= 0.0 && dst.len() < MAX_CLIP {
                dst.push(src[j]);
            }
            if dist0 * dist1 < 0.0 && !(edge && j != 0) && dst.len() < MAX_CLIP {
                let rel = sub(src[j_n], src[j]);
                let t = -(dot(clip_n, src[j]) - clip_d) / dot(clip_n, rel);
                dst.push(add(src[j], mul(rel, t)));
            }
        }
        src = dst;
    }
    for p in src {
        let d = dot(plane_n, p) - plane_d;
        let closest = sub(p, mul(plane_n, d));
        if dot(cb.normal, p) >= dot(cb.normal, closest) {
            continue;
        }
        cb.call(p, closest, plane_n);
    }
}

/// `SeparatorAxisTest`.
struct Sat<'a> {
    a: Sh<'a>,
    xa: Xf,
    b: Sh<'a>,
    xb: Xf,
    ma: f32,
    mb: f32,
    margin: bool,
    best_depth: f32,
    best_axis: F3,
}

impl<'a> Sat<'a> {
    fn new(a: Sh<'a>, xa: Xf, b: Sh<'a>, xb: Xf, ma: f32, mb: f32) -> Sat<'a> {
        Sat {
            a,
            xa,
            b,
            xb,
            ma,
            mb,
            margin: ma != 0.0 || mb != 0.0,
            best_depth: 1e15,
            best_axis: [0.0; 3],
        }
    }

    /// `test_axis`: false when `axis` separates.
    fn test(&mut self, axis: F3) -> bool {
        let axis = if zero_approx(axis) {
            [0.0, 1.0, 0.0]
        } else {
            axis
        };
        let (mut min_a, mut max_a) = self.a.project(axis, &self.xa);
        let (mut min_b, mut max_b) = self.b.project(axis, &self.xb);
        if self.margin {
            min_a -= self.ma;
            max_a += self.ma;
            min_b -= self.mb;
            max_b += self.mb;
        }
        // `real_t * 0.5` is a double in C++: each update rounds back to float once.
        let width = f64::from(max_a - min_a) * 0.5;
        let mid = f64::from(min_a + max_a) * 0.5;
        min_b = (f64::from(min_b) - width) as f32;
        max_b = (f64::from(max_b) + width) as f32;
        min_b = (f64::from(min_b) - mid) as f32;
        max_b = (f64::from(max_b) - mid) as f32;
        if min_b > 0.0 || max_b < 0.0 {
            return false;
        }
        if min_b < 0.0 {
            min_b = -min_b;
        }
        if max_b < min_b {
            if max_b < self.best_depth {
                self.best_depth = max_b;
                self.best_axis = axis;
            }
        } else if min_b < self.best_depth {
            self.best_depth = min_b;
            self.best_axis = neg(axis);
        }
        true
    }

    /// `generate_contacts`: whether they collide, the contacts to `out` when given.
    fn contacts(&self, swap: bool, out: Option<&mut dyn FnMut(F3, F3, F3)>) -> bool {
        if self.best_axis == [0.0; 3] {
            return false;
        }
        let Some(out) = out else {
            return true;
        };
        let best = self.best_axis;
        let mut sa = self.a.supports(normalized(self.xa.xform_inv(neg(best))));
        for p in &mut sa.pts[..sa.n] {
            *p = self.xa.xform(*p);
            if self.margin {
                *p = add(*p, mul(neg(best), self.ma));
            }
        }
        let mut sb = self.b.supports(normalized(self.xb.xform_inv(best)));
        for p in &mut sb.pts[..sb.n] {
            *p = self.xb.xform(*p);
            if self.margin {
                *p = add(*p, mul(best, self.mb));
            }
        }
        let mut cb = Collector {
            swap,
            normal: best,
            out,
        };
        from_supports(&sa, &sb, &mut cb);
        true
    }
}

/// `_collision_box_capsule`: `a` the box, `b` the capsule.
fn box_capsule(s: &mut Sat) -> bool {
    let (Sh::Box(he), Sh::Capsule { r, h }) = (s.a, s.b) else {
        return false;
    };
    let (xa, xb) = (s.xa, s.xb);
    for i in 0..3 {
        if !s.test(normalized(xa.column(i))) {
            return false;
        }
    }
    let cyl = normalized(xb.column(1));
    for i in 0..3 {
        let axis = cross(xa.column(i), cyl);
        if lsq(axis).abs() < CMP_EPS {
            continue;
        }
        if !s.test(normalized(axis)) {
            return false;
        }
    }
    for i in 0..2 {
        for j in 0..2 {
            for k in 0..2 {
                let sign = [i, j, k].map(|q| (q * 2 - 1) as f32);
                let e = [he[0] * sign[0], he[1] * sign[1], he[2] * sign[2]];
                let mut point = xa.origin;
                for (l, el) in e.iter().enumerate() {
                    point = add(point, mul(xa.column(l), *el));
                }
                // `Plane(cyl_axis).project(point)`.
                let axis = sub(point, mul(cyl, dot(cyl, point) - 0.0));
                if !s.test(normalized(axis)) {
                    return false;
                }
            }
        }
    }
    for i in 0..2 {
        let cap = mul(xb.column(1), h * 0.5 - r);
        let sphere = add(xb.origin, if i == 0 { cap } else { neg(cap) });
        let cn = xf_inv(&xa, sphere);
        let cp = xa.xform([0, 1, 2].map(|q| if cn[q] < 0.0 { -he[q] } else { he[q] }));
        let pa = normalized(sub(sphere, cp));
        if !s.test(pa) {
            return false;
        }
        for j in 0..3 {
            let axis = cross(cross(pa, xa.column(j)), xa.column(j));
            if !s.test(normalized(axis)) {
                return false;
            }
        }
    }
    true
}

/// `_collision_capsule_convex_polygon`: `a` the capsule, `b` the hull.
fn capsule_convex(s: &mut Sat) -> bool {
    let (Sh::Capsule { r, h }, Sh::Hull { verts, mesh, .. }) = (s.a, s.b) else {
        return false;
    };
    let (xa, xb) = (s.xa, s.xb);
    let bn = inverse_transposed(&xb);
    for f in &mesh.faces {
        let n = [
            dot(bn[0], f.normal),
            dot(bn[1], f.normal),
            dot(bn[2], f.normal),
        ];
        if !s.test(normalized(n)) {
            return false;
        }
    }
    for &[a, b] in &mesh.edges {
        let e = sub(bx(&xb, verts[a as usize]), bx(&xb, verts[b as usize]));
        if !s.test(normalized(cross(e, xa.column(1)))) {
            return false;
        }
    }
    for i in 0..2 {
        let cap = mul(xa.column(1), h * 0.5 - r);
        let sphere = add(xa.origin, if i == 0 { cap } else { neg(cap) });
        for &[a, b] in &mesh.edges {
            let n1 = sub(sphere, xb.xform(verts[a as usize]));
            let n2 = sub(bx(&xb, verts[a as usize]), bx(&xb, verts[b as usize]));
            if !s.test(normalized(cross(cross(n1, n2), n2))) {
                return false;
            }
        }
    }
    true
}

/// `_collision_capsule_face`: `a` the capsule, `b` the face (no backface collision).
fn capsule_face(s: &mut Sat) -> bool {
    let (Sh::Capsule { r, h }, Sh::Face { v, .. }) = (s.a, s.b) else {
        return false;
    };
    let (xa, xb) = (s.xa, s.xb);
    let vx = v.map(|p| xb.xform(p));
    let normal = normalized(cross(sub(vx[0], vx[2]), sub(vx[0], vx[1])));
    if !s.test(normal) {
        return false;
    }
    let cap = mul(xa.column(1), h * 0.5 - r);
    let flip = |a: F3| {
        if dot(a, normal) < 0.0 {
            mul(a, -1.0)
        } else {
            a
        }
    };
    for i in 0..3 {
        let e = sub(vx[i], vx[(i + 1) % 3]);
        if !s.test(flip(normalized(cross(e, cap)))) {
            return false;
        }
        let dir = flip(normalized(cross(cross(sub(xa.origin, vx[i]), cap), cap)));
        if !s.test(dir) {
            return false;
        }
        for j in 0..2 {
            let sphere = add(xa.origin, if j == 0 { cap } else { neg(cap) });
            let n1 = flip(sub(sphere, vx[i]));
            if !s.test(normalized(n1)) {
                return false;
            }
            let axis = flip(cross(cross(n1, e), e));
            if !s.test(normalized(axis)) {
                return false;
            }
        }
    }
    f64::from(dot(s.best_axis, normal)) >= BACKFACE
}

/// The query: an upright capsule at `at` (identity basis).
#[derive(Clone, Copy, Debug)]
pub struct Capsule {
    pub at: F3,
    pub radius: f32,
    pub height: f32,
}

impl Capsule {
    fn sh(&self) -> Sh<'static> {
        Sh::Capsule {
            r: self.radius,
            h: self.height,
        }
    }

    fn xf(&self) -> Xf {
        Xf {
            origin: self.at,
            ..Xf::IDENTITY
        }
    }
}

/// `GodotCollisionSolver3D::solve_static(capsule, shape)` with the query's margin `ma` (the
/// shape's is 0): whether they collide, every contact (query point, shape point, normal) to
/// `out` when given. Without `out` it stops at the first colliding face, as the engine does.
pub fn solve(
    q: &Capsule,
    shape: &GShape,
    ma: f32,
    mut out: Option<&mut dyn FnMut(F3, F3, F3)>,
) -> bool {
    let (cap, xq) = (q.sh(), q.xf());
    match &shape.geom {
        Geom::Box(he) => {
            // Box sorts before capsule: solved swapped, the margins with it.
            let mut s = Sat::new(Sh::Box(*he), shape.xf, cap, xq, 0.0, ma);
            box_capsule(&mut s) && s.contacts(true, out)
        }
        Geom::Hull {
            verts,
            extreme,
            grid,
            mesh,
        } => {
            let hull = Sh::Hull {
                verts,
                extreme: extreme.len(),
                mesh: mesh.get(verts, grid.as_ref()),
            };
            let mut s = Sat::new(cap, xq, hull, shape.xf, ma, 0.0);
            capsule_convex(&mut s) && s.contacts(false, out)
        }
        Geom::Faces(faces) => {
            let xb = shape.xf;
            let mut rel = xq;
            rel.origin = sub(rel.origin, xb.origin);
            let mut local = Aabb {
                pos: [0.0; 3],
                size: [0.0; 3],
            };
            for i in 0..3 {
                let mut axis = xb.column(i);
                let scale = 1.0 / len(axis);
                axis = mul(axis, scale);
                let (mut lo, mut hi) = cap.project(axis, &rel);
                lo -= ma;
                hi += ma;
                lo *= scale;
                hi *= scale;
                local.pos[i] = lo;
                local.size[i] = hi - lo;
            }
            let mut hit = false;
            faces.cull(&local, |f| {
                if hit && out.is_none() {
                    return;
                }
                let k = f as usize * 3;
                let v = [faces.verts[k], faces.verts[k + 1], faces.verts[k + 2]];
                let face = Sh::Face {
                    v,
                    normal: plane_normal(v[0], v[1], v[2]),
                };
                let mut s = Sat::new(cap, xq, face, xb, ma, 0.0);
                let found = capsule_face(&mut s)
                    && match out {
                        Some(ref mut f) => s.contacts(false, Some(&mut **f)),
                        None => s.contacts(false, None),
                    };
                if found {
                    hit = true;
                }
            });
            hit
        }
    }
}

/// `rest_info`'s per-shape result tracking (`_rest_cbk_result`, one result): the deepest contact
/// over every shape fed to it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rest {
    pub len: f32,
    pub point: F3,
    pub normal: F3,
    pub shape: Option<usize>,
}

impl Rest {
    /// Feeds shape `id`'s contacts at the engine's minimum margin.
    pub fn feed(&mut self, q: &Capsule, shape: &GShape, margin: f32, id: usize) {
        let mut take = |a: F3, b: F3, n: F3| {
            let l = len(sub(b, a));
            if l > self.len {
                *self = Rest {
                    len: l,
                    point: b,
                    normal: n,
                    shape: Some(id),
                };
            }
        };
        solve(q, shape, margin, Some(&mut take));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_threshold_matches_the_engine() {
        assert!((edge_lower() - 2.0e-4).abs() < 1e-6);
    }

    #[test]
    fn box_face_supports_are_wound_like_the_engine() {
        let s = box_supports([1.0, 2.0, 3.0], [0.0, -1.0, 0.0]);
        assert_eq!(s.n, 4);
        assert_eq!(s.pts[0], [1.0, -2.0, 3.0]);
    }
}
