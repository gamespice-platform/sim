//! The face and edge lists Godot's `ConvexHullComputer` gives a `ConvexPolygonShape3D`, rebuilt
//! from the hull's vertices (`shape_get_data` returns only those). The SAT rest and overlap tests
//! ([`crate::sat`]) need them: a face per supporting plane, its vertices clockwise seen from
//! outside so `Plane(v0, v1, v2)` faces out (coplanar triangles merged, as the computer merges
//! them), and every edge once with `a < b`.
//!
//! The computer snaps every point to an integer grid first ([`Grid`]) and merges two triangles
//! only when they are exactly coplanar there, so a sloped quad whose corners round apart stays two
//! faces. With the grid known (the shape's own points, [`Grid::of`]) the planes here are found
//! with the same exact integer test; without it, with a float tolerance.

use std::sync::OnceLock;

use crate::gjk::{F3, cross, normalized, sub};

/// One face: Godot's `Plane(v[i0], v[i1], v[i2]).normal` and its vertex indices.
#[derive(Clone, Debug, PartialEq)]
pub struct HullFace {
    pub normal: F3,
    pub indices: Vec<u32>,
}

/// A hull's faces and edges.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HullMesh {
    pub faces: Vec<HullFace>,
    pub edges: Vec<[u32; 2]>,
}

/// A hull's mesh, built on first use (rest and overlap tests only; casts never need it). Two
/// cells compare equal: the mesh is a function of the vertices and grid beside it.
#[derive(Clone, Debug, Default)]
pub struct MeshCell(OnceLock<HullMesh>);

impl PartialEq for MeshCell {
    fn eq(&self, _: &MeshCell) -> bool {
        true
    }
}

impl MeshCell {
    pub fn get(&self, verts: &[F3], grid: Option<&Grid>) -> &HullMesh {
        self.0.get_or_init(|| match grid {
            Some(g) => HullMesh::of_grid(verts, g),
            None => HullMesh::of(verts),
        })
    }
}

/// Godot's `ConvexHullInternal::compute` grid: each axis of the points' bounds spread over 10216
/// steps (`scaling` per step, its sign shared by all three axes), every point truncated onto it
/// from the bounds' low corner. `points` holds the integer coordinates of the hull's vertices
/// (world axis order), one per vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub scaling: F3,
    pub points: Vec<[i32; 3]>,
}

/// `Vector3::max_axis_index` / `min_axis_index`.
fn max_axis(s: F3) -> usize {
    if s[0] < s[1] {
        if s[1] < s[2] { 2 } else { 1 }
    } else if s[0] < s[2] {
        2
    } else {
        0
    }
}

fn min_axis(s: F3) -> usize {
    if s[0] < s[1] {
        if s[0] < s[2] { 0 } else { 2 }
    } else if s[1] < s[2] {
        1
    } else {
        2
    }
}

impl Grid {
    /// The grid Godot builds `verts` (the server's hull vertices) on from `points` (the shape's
    /// points as set, `ConvexPolygonShape3D.points`), in `f32` step for step. Each vertex is
    /// matched to the points it is rebuilt from (`k * scaling + center`, bit for bit); `None`
    /// when a vertex matches no point or points on two grid cells.
    pub fn of(verts: &[F3], points: &[F3]) -> Option<Grid> {
        let first = *points.first()?;
        // AABB::expand_to, position and size.
        let (mut pos, mut size) = (first, [0.0_f32; 3]);
        for p in &points[1..] {
            let mut begin = pos;
            let mut end = [pos[0] + size[0], pos[1] + size[1], pos[2] + size[2]];
            for a in 0..3 {
                if p[a] < begin[a] {
                    begin[a] = p[a];
                }
                if p[a] > end[a] {
                    end[a] = p[a];
                }
            }
            pos = begin;
            size = [end[0] - begin[0], end[1] - begin[1], end[2] - begin[2]];
        }
        let max = max_axis(size);
        let mut min = min_axis(size);
        if min == max {
            min = (max + 1) % 3;
        }
        let med = 3 - max - min;
        let mut scaling = size.map(|x| x / 10216.0);
        if (med + 1) % 3 != max {
            scaling = scaling.map(|x| -x);
        }
        let inv = scaling.map(|x| if x != 0.0 { 1.0 / x } else { x });
        let cell = |p: &F3| -> [i32; 3] {
            // `(int32_t)` truncates; Rust's `as` does too (and saturates, never seen here).
            [0, 1, 2].map(|a| ((p[a] - pos[a]) * inv[a]) as i32)
        };
        let rebuilt = |k: [i32; 3]| -> F3 { [0, 1, 2].map(|a| k[a] as f32 * scaling[a] + pos[a]) };
        let bits = |v: F3| v.map(f32::to_bits);
        let mut cells: Vec<([u32; 3], [i32; 3])> = points
            .iter()
            .map(|p| {
                let k = cell(p);
                (bits(rebuilt(k)), k)
            })
            .collect();
        cells.sort_unstable();
        cells.dedup();
        let mut out = Vec::with_capacity(verts.len());
        for v in verts {
            let key = bits(*v);
            let at = cells.partition_point(|c| c.0 < key);
            let k = cells.get(at).filter(|c| c.0 == key)?.1;
            if cells.get(at + 1).is_some_and(|c| c.0 == key) {
                return None;
            }
            out.push(k);
        }
        Some(Grid {
            scaling,
            points: out,
        })
    }
}

type D3 = [f64; 3];

fn d3(a: F3) -> D3 {
    a.map(f64::from)
}

fn dsub(a: D3, b: D3) -> D3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn ddot(a: D3, b: D3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn dcross(a: D3, b: D3) -> D3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Godot's `Plane(a, b, c).normal`.
pub fn plane_normal(a: F3, b: F3, c: F3) -> F3 {
    normalized(cross(sub(a, c), sub(a, b)))
}

impl HullMesh {
    /// The supporting planes of `verts` (hull vertices) on Godot's integer grid: a plane holds
    /// exactly the vertices whose grid points lie on it, as the hull computer merges faces.
    pub fn of_grid(verts: &[F3], grid: &Grid) -> HullMesh {
        let g: Vec<[i64; 3]> = grid.points.iter().map(|k| k.map(i64::from)).collect();
        if g.len() != verts.len() {
            return HullMesh::of(verts);
        }
        let n = g.len();
        let isub = |a: [i64; 3], b: [i64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let idot = |a: [i64; 3], b: [i64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let icross = |a: [i64; 3], b: [i64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        // A grid normal `c` is `det(D) D^-1 n` for the world normal `n`, `D = diag(1 / scaling)`:
        // back in world space it is `c / scaling`, flipped when the axes' signs multiply to -1.
        let sc = grid.scaling;
        let flip = sc.iter().filter(|x| **x < 0.0).count() % 2 == 1;
        let sign = if flip { -1 } else { 1 };
        let world = |c: [i64; 3]| -> D3 {
            let w = [0, 1, 2].map(|a| {
                let s = f64::from(sc[a]);
                if s != 0.0 {
                    (sign * c[a]) as f64 / s
                } else {
                    (sign * c[a]) as f64
                }
            });
            let l = ddot(w, w).sqrt();
            w.map(|x| x / l)
        };
        let mut planes: Vec<(D3, Vec<u32>)> = Vec::new();
        for i in 0..n {
            for j in i + 1..n {
                for k in j + 1..n {
                    let (i3, j3, k3) = (i as u32, j as u32, k as u32);
                    if planes
                        .iter()
                        .any(|p| p.1.contains(&i3) && p.1.contains(&j3) && p.1.contains(&k3))
                    {
                        continue;
                    }
                    let c = icross(isub(g[j], g[i]), isub(g[k], g[i]));
                    if c == [0; 3] {
                        continue;
                    }
                    let (mut above, mut below) = (false, false);
                    let mut on = Vec::new();
                    for (q, p) in g.iter().enumerate() {
                        let s = sign * idot(c, isub(*p, g[i]));
                        above |= s > 0;
                        below |= s < 0;
                        if above && below {
                            break;
                        }
                        if s == 0 {
                            on.push(q as u32);
                        }
                    }
                    if above && below {
                        continue;
                    }
                    let nrm = world(c);
                    if above {
                        planes.push((nrm.map(|x| -x), on));
                    } else {
                        planes.push((nrm, on.clone()));
                        if !below {
                            // A flat hull: both sides are faces.
                            planes.push((nrm.map(|x| -x), on));
                        }
                    }
                }
            }
        }
        HullMesh::from_planes(verts, planes)
    }

    /// The supporting planes of `verts` (hull vertices), each with the vertices on it.
    pub fn of(verts: &[F3]) -> HullMesh {
        let v: Vec<D3> = verts.iter().map(|p| d3(*p)).collect();
        let n = v.len();
        let mut extent = 0.0_f64;
        for p in &v {
            for q in &v {
                for a in 0..3 {
                    extent = extent.max((p[a] - q[a]).abs());
                }
            }
        }
        let eps = (extent * 1e-5).max(1e-7);
        // Planes found: outward unit normal, offset, the vertices on it.
        let mut planes: Vec<(D3, f64, Vec<u32>)> = Vec::new();
        for i in 0..n {
            for j in i + 1..n {
                for k in j + 1..n {
                    let (i3, j3, k3) = (i as u32, j as u32, k as u32);
                    if planes
                        .iter()
                        .any(|p| p.2.contains(&i3) && p.2.contains(&j3) && p.2.contains(&k3))
                    {
                        continue;
                    }
                    let c = dcross(dsub(v[j], v[i]), dsub(v[k], v[i]));
                    let l = ddot(c, c).sqrt();
                    if l <= eps * extent {
                        continue;
                    }
                    let nrm = c.map(|x| x / l);
                    let d = ddot(nrm, v[i]);
                    let (mut above, mut below) = (false, false);
                    for p in &v {
                        let s = ddot(nrm, *p) - d;
                        above |= s > eps;
                        below |= s < -eps;
                        if above && below {
                            break;
                        }
                    }
                    if above && below {
                        continue;
                    }
                    let on: Vec<u32> = (0..n as u32)
                        .filter(|&q| (ddot(nrm, v[q as usize]) - d).abs() <= eps)
                        .collect();
                    if above {
                        planes.push((nrm.map(|x| -x), -d, on));
                    } else {
                        planes.push((nrm, d, on.clone()));
                        if !below {
                            // A flat hull: both sides are faces.
                            planes.push((nrm.map(|x| -x), -d, on));
                        }
                    }
                }
            }
        }
        HullMesh::from_planes(verts, planes.into_iter().map(|p| (p.0, p.2)).collect())
    }

    /// The faces for `planes` (outward unit normal, the vertices on it) and their edges.
    fn from_planes(verts: &[F3], planes: Vec<(D3, Vec<u32>)>) -> HullMesh {
        let v: Vec<D3> = verts.iter().map(|p| d3(*p)).collect();
        let mut mesh = HullMesh::default();
        for (nrm, on) in planes {
            let mut indices = wind(&v, nrm, on);
            if indices.len() < 3 {
                continue;
            }
            // Godot's ConvexHullComputer claims a face from its lowest vertex and lists it from that
            // vertex's clockwise predecessor, so the plane is `Plane(prev, lowest, next)`.
            let len = indices.len();
            let low = (0..len).min_by_key(|&q| indices[q]).unwrap_or(0);
            indices.rotate_left((low + len - 1) % len);
            let [a, b, c] = [0, 1, 2].map(|q| verts[indices[q] as usize]);
            for q in 0..indices.len() {
                let (x, y) = (indices[q], indices[(q + 1) % indices.len()]);
                let e = [x.min(y), x.max(y)];
                if !mesh.edges.contains(&e) {
                    mesh.edges.push(e);
                }
            }
            mesh.faces.push(HullFace {
                normal: plane_normal(a, b, c),
                indices,
            });
        }
        mesh
    }
}

/// The face's vertices clockwise seen from outside (along `-nrm`), so `Plane(v0, v1, v2)` faces
/// along `nrm`.
fn wind(v: &[D3], nrm: D3, on: Vec<u32>) -> Vec<u32> {
    let mut centre = [0.0; 3];
    for &q in &on {
        for a in 0..3 {
            centre[a] += v[q as usize][a] / on.len() as f64;
        }
    }
    let Some(&first) = on.first() else {
        return on;
    };
    let u = dsub(v[first as usize], centre);
    let w = dcross(nrm, u);
    let mut keyed: Vec<(f64, u32)> = on
        .iter()
        .map(|&q| {
            let r = dsub(v[q as usize], centre);
            // Clockwise around `nrm`: the angle measured the other way.
            (-ddot(r, w).atan2(ddot(r, u)), q)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, q)| q).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Vec<F3> {
        (0..8)
            .map(|k| {
                [
                    if k & 1 == 0 { -1.0 } else { 1.0 },
                    if k & 2 == 0 { -1.0 } else { 1.0 },
                    if k & 4 == 0 { -1.0 } else { 1.0 },
                ]
            })
            .collect()
    }

    #[test]
    fn cube_has_six_outward_quads_and_twelve_edges() {
        let m = HullMesh::of(&cube());
        assert_eq!(m.faces.len(), 6);
        assert_eq!(m.edges.len(), 12);
        let v = cube();
        for f in &m.faces {
            assert_eq!(f.indices.len(), 4);
            let p = v[f.indices[0] as usize];
            // Outward: the centre (origin) is behind every face.
            assert!(f.normal.iter().zip(p).map(|(a, b)| a * b).sum::<f32>() > 0.0);
            assert!(f.normal.iter().map(|a| a.abs()).fold(0.0, f32::max) > 0.999);
        }
    }

    fn outward(m: &HullMesh, v: &[F3]) {
        let n = v.len() as f32;
        let centre = [0, 1, 2].map(|a| v.iter().map(|p| p[a]).sum::<f32>() / n);
        for f in &m.faces {
            let p = v[f.indices[0] as usize];
            let d: f32 = (0..3).map(|a| f.normal[a] * (p[a] - centre[a])).sum();
            assert!(d > 0.0, "face {f:?} faces in");
        }
    }

    #[test]
    fn grid_of_a_cube_is_its_corners() {
        let v = cube();
        let g = Grid::of(&v, &v).expect("every corner sits on a grid point");
        for (p, k) in v.iter().zip(&g.points) {
            for a in 0..3 {
                assert_eq!(k[a] != 0, p[a] > 0.0, "{p:?} {k:?}");
                assert!(k[a] == 0 || k[a].abs() == 10216, "{k:?}");
            }
        }
        let m = HullMesh::of_grid(&v, &g);
        assert_eq!(m, HullMesh::of(&v));
        outward(&m, &v);
    }

    #[test]
    fn grid_of_unmatched_vertices_is_none() {
        let v = cube();
        let mut off = v.clone();
        off[3][1] += 0.001;
        assert!(Grid::of(&off, &v).is_none());
    }

    /// A slanted top whose fourth corner is a thousandth of a grid step off the plane of the
    /// other three: the float tolerance calls it one quad, Godot's exact grid test two triangles.
    /// (The side under the shifted corner is a full grid step off, so both split that one.)
    #[test]
    fn a_quad_off_the_grid_plane_stays_two_triangles() {
        let k: Vec<[i32; 3]> = vec![
            [0, 0, 0],
            [1000, -1, 0],
            [0, 0, 10216],
            [1001, -1, 10216],
            [500, -3000, 0],
            [500, -3000, 10216],
        ];
        for scaling in [
            [1e-4, 1e-4, 1e-4],
            [-1e-4, -1e-4, -1e-4],
            [2e-4, -1e-4, 1e-4],
        ] {
            let v: Vec<F3> = k
                .iter()
                .map(|p| [0, 1, 2].map(|a| p[a] as f32 * scaling[a] + 1.0))
                .collect();
            let grid = Grid {
                scaling,
                points: k.clone(),
            };
            let exact = HullMesh::of_grid(&v, &grid);
            let loose = HullMesh::of(&v);
            assert_eq!(loose.faces.len(), 6, "{scaling:?}");
            assert_eq!(exact.faces.len(), 7, "{scaling:?}");
            assert!(exact.faces.iter().filter(|f| f.indices.len() == 3).count() == 6);
            outward(&exact, &v);
            outward(&loose, &v);
            assert_eq!(exact.edges.len(), 11);
        }
    }

    #[test]
    fn tetrahedron_has_four_triangles() {
        let v = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let m = HullMesh::of(&v);
        assert_eq!(m.faces.len(), 4);
        assert_eq!(m.edges.len(), 6);
        let centre = [0.25, 0.25, 0.25];
        for f in &m.faces {
            let p = v[f.indices[0] as usize];
            let d: f32 = (0..3).map(|a| f.normal[a] * (p[a] - centre[a])).sum();
            assert!(d > 0.0);
        }
    }
}
