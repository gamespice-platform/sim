//! The face and edge lists Godot's `ConvexHullComputer` gives a `ConvexPolygonShape3D`, rebuilt
//! from the hull's vertices (`shape_get_data` returns only those). The SAT rest and overlap tests
//! ([`crate::sat`]) need them: a face per supporting plane, its vertices clockwise seen from
//! outside so `Plane(v0, v1, v2)` faces out (coplanar triangles merged, as the computer merges
//! them), and every edge once with `a < b`.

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
/// cells compare equal: the mesh is a function of the vertices beside it.
#[derive(Clone, Debug, Default)]
pub struct MeshCell(OnceLock<HullMesh>);

impl PartialEq for MeshCell {
    fn eq(&self, _: &MeshCell) -> bool {
        true
    }
}

impl MeshCell {
    pub fn get(&self, verts: &[F3]) -> &HullMesh {
        self.0.get_or_init(|| HullMesh::of(verts))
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
        let mut mesh = HullMesh::default();
        for (nrm, _, on) in planes {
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
