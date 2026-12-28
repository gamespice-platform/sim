//! A skinned mesh's surface as gs-player-char's dead bodies read it (`GSSkinSurfaces._read`), and the
//! triangles some of its bones move, skinned where they are posed (`GSPlayerBodyBreak.bake_bones`),
//! in the script's order and precision: vectors in `f32`, the weights' total in `f64`.

use std::collections::{HashMap, HashSet};

use gs_sim_math::{Vec3, Xform};

/// One surface's arrays, sorted by the bind that moves each vertex most.
pub struct SkinSurface {
    verts: Vec<Vec3>,
    normals: Vec<Vec3>,
    bones: Vec<i32>,
    weights: Vec<f32>,
    index: Vec<i32>,
    per: usize,
    /// The bind of each vertex's greatest weight, the first of equals.
    pub strongest: Vec<i32>,
    /// Per bind, the first index of every triangle whose first corner it moves most.
    pub by_bind: Vec<Vec<i32>>,
    /// Per bind, every third vertex it moves most.
    pub samples: Vec<Vec<Vec3>>,
}

/// The skin's binds for one bake.
pub struct Binds<'a> {
    /// Per bind, whether it has a bone to follow.
    pub found: &'a [bool],
    /// Per bind, whether its triangles are taken.
    pub wanted: &'a [bool],
    pub to_world: Xform,
}

/// The corners a bake took: each one's source vertex, world place and normal.
#[derive(Default)]
pub struct Baked {
    pub source: Vec<usize>,
    pub at: Vec<Vec3>,
    pub facing: Vec<Vec3>,
}

impl SkinSurface {
    /// `None` when the arrays do not fit together; the script reads those itself.
    pub fn new(
        verts: Vec<Vec3>,
        normals: Vec<Vec3>,
        bones: Vec<i32>,
        weights: Vec<f32>,
        index: Vec<i32>,
    ) -> Option<Self> {
        let per = bones.len().checked_div(verts.len())?;
        let fits = |i: &i32| usize::try_from(*i).is_ok_and(|i| i < verts.len());
        if per == 0 || weights.len() < verts.len() * per || !index.iter().all(fits) {
            return None;
        }
        let strongest: Vec<i32> = (0..verts.len())
            .map(|v| {
                let mut best = v * per;
                for k in v * per..(v + 1) * per {
                    if weights[k] > weights[best] {
                        best = k;
                    }
                }
                bones[best]
            })
            .collect();
        let binds = strongest.iter().max().map_or(0, |top| (top + 1).max(0)) as usize;
        let mut by_bind = vec![Vec::new(); binds];
        for (t, corners) in index.as_chunks::<3>().0.iter().enumerate() {
            if let Ok(bind) = usize::try_from(strongest[corners[0] as usize]) {
                by_bind[bind].push((t * 3) as i32);
            }
        }
        let mut samples = vec![Vec::new(); binds];
        for v in (0..verts.len()).step_by(3) {
            if let Ok(bind) = usize::try_from(strongest[v]) {
                samples[bind].push(verts[v]);
            }
        }
        Some(Self {
            verts,
            normals,
            bones,
            weights,
            index,
            per,
            strongest,
            by_bind,
            samples,
        })
    }

    /// The triangles whose three corners the wanted binds move most. `pose` gives a bind's bone
    /// pose times its bind pose and is asked once per bind used; `middle` gathers the corners' sum.
    pub fn bake(
        &self,
        binds: &Binds,
        middle: &mut Vec3,
        mut pose: impl FnMut(usize) -> Xform,
    ) -> Baked {
        let taken = |v: usize| {
            usize::try_from(self.strongest[v])
                .is_ok_and(|b| binds.wanted.get(b).copied().unwrap_or(false))
        };
        let mut poses: Vec<Option<Xform>> = vec![None; binds.found.len()];
        // Each vertex skinned once, though about six triangles share it.
        let mut seen: Vec<Option<(Vec3, Vec3)>> = vec![None; self.verts.len()];
        let mut out = Baked::default();
        for (tris, _) in self
            .by_bind
            .iter()
            .zip(binds.wanted)
            .filter(|(_, wanted)| **wanted)
        {
            for &t in tris {
                let corners = [0, 1, 2].map(|c| self.index[t as usize + c] as usize);
                if !taken(corners[1]) || !taken(corners[2]) {
                    continue;
                }
                for v in corners {
                    let (at, facing) = *seen[v].get_or_insert_with(|| {
                        let skinned = self.skinning(v, binds.found, &mut poses, &mut pose);
                        let normal = self.normals.get(v).copied();
                        let normal = normal.unwrap_or(Vec3::new(0.0, 1.0, 0.0));
                        (
                            binds.to_world.xform(skinned.xform(self.verts[v])),
                            binds
                                .to_world
                                .mul(&skinned)
                                .basis_xform(normal)
                                .normalized(),
                        )
                    });
                    out.source.push(v);
                    out.at.push(at);
                    out.facing.push(facing);
                    *middle = *middle + at;
                }
            }
        }
        out
    }

    /// A vertex's weighted bone poses, in skeleton space.
    fn skinning(
        &self,
        v: usize,
        found: &[bool],
        poses: &mut [Option<Xform>],
        pose: &mut impl FnMut(usize) -> Xform,
    ) -> Xform {
        let zero = Vec3::new(0.0, 0.0, 0.0);
        let mut rows = [zero; 3];
        let mut origin = zero;
        let mut total = 0.0_f64;
        for k in v * self.per..(v + 1) * self.per {
            let w = f64::from(self.weights[k]);
            if w <= 0.0 {
                continue;
            }
            let Ok(bind) = usize::try_from(self.bones[k]) else {
                continue;
            };
            if !found.get(bind).copied().unwrap_or(false) {
                continue;
            }
            let t = *poses[bind].get_or_insert_with(|| pose(bind));
            for (row, add) in rows.iter_mut().zip(t.rows) {
                *row = *row + add.scale(w);
            }
            origin = origin + t.origin.scale(w);
            total += w;
        }
        if total <= 0.0 {
            return Xform::IDENTITY;
        }
        Xform {
            rows: rows.map(|row| row.div_scalar(total)),
            origin: origin.div_scalar(total),
        }
    }
}

/// The lids over where a bake cut the mesh: triangle corners and their outward normals, in the
/// bakes' own space. A cut edge is one a taken triangle shares with a triangle left behind, so a
/// hole the mesh already had (a sleeve, a hem) stays open. Vertices at one place count as one, so a
/// UV seam is no cut. Each cut is closed to the middle of its own edges.
#[must_use]
pub fn caps(bakes: &[(&SkinSurface, &Baked)]) -> (Vec<Vec3>, Vec<Vec3>) {
    let mut ids: HashMap<[u32; 3], usize> = HashMap::new();
    let mut id = |p: Vec3| {
        let next = ids.len();
        *ids.entry([p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
            .or_insert(next)
    };
    let mut all = HashSet::new();
    let mut taken = HashSet::new();
    let mut edges = Vec::new();
    for (surface, baked) in bakes {
        let at_rest: Vec<usize> = surface.verts.iter().map(|p| id(*p)).collect();
        for tri in surface.index.as_chunks::<3>().0 {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                all.insert((at_rest[tri[a] as usize], at_rest[tri[b] as usize]));
            }
        }
        for (tri, at) in baked
            .source
            .as_chunks::<3>()
            .0
            .iter()
            .zip(baked.at.as_chunks::<3>().0)
        {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let edge = (at_rest[tri[a]], at_rest[tri[b]]);
                taken.insert(edge);
                edges.push((edge, at[a], at[b]));
            }
        }
    }
    edges.retain(|((a, b), _, _)| !taken.contains(&(*b, *a)) && all.contains(&(*b, *a)));

    // The cuts, apart: a neck and a wrist each close on their own middle.
    let mut parent: HashMap<usize, usize> = HashMap::new();
    fn root(parent: &mut HashMap<usize, usize>, mut i: usize) -> usize {
        while let Some(&up) = parent.get(&i).filter(|&&up| up != i) {
            let over = parent.get(&up).copied().unwrap_or(up);
            parent.insert(i, over);
            i = over;
        }
        i
    }
    for ((a, b), _, _) in &edges {
        let (a, b) = (root(&mut parent, *a), root(&mut parent, *b));
        parent.insert(a, b);
        parent.entry(b).or_insert(b);
    }
    let mut middles: HashMap<usize, (Vec3, f64)> = HashMap::new();
    for ((a, _), from, to) in &edges {
        let middle = middles
            .entry(root(&mut parent, *a))
            .or_insert((Vec3::new(0.0, 0.0, 0.0), 0.0));
        *middle = (middle.0 + (*from + *to).scale(0.5), middle.1 + 1.0);
    }

    let mut verts = Vec::with_capacity(edges.len() * 3);
    let mut normals = Vec::with_capacity(edges.len() * 3);
    for ((a, _), from, to) in &edges {
        let (sum, count) = middles[&root(&mut parent, *a)];
        let middle = sum.div_scalar(count);
        // Against the taken triangle's edge, as the triangle left behind ran it; front is clockwise.
        let normal = (middle - *to).cross(*from - *to);
        if normal.length_squared() <= 0.0 {
            continue;
        }
        verts.extend([*to, *from, middle]);
        normals.extend([normal.normalized(); 3]);
    }
    (verts, normals)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// Two triangles: bind 0 moves the first, bind 1 the second.
    fn surface() -> SkinSurface {
        let verts = (0..6).map(|i| v(i as f32, 0.0, 0.0)).collect();
        let bones = vec![0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 0];
        let weights = [0.75, 0.25].repeat(6);
        SkinSurface::new(verts, Vec::new(), bones, weights, (0..6).collect()).unwrap()
    }

    #[test]
    fn a_surface_is_sorted_by_its_strongest_binds() {
        let s = surface();
        assert_eq!(s.strongest, [0, 0, 0, 1, 1, 1]);
        assert_eq!(s.by_bind, [vec![0], vec![3]]);
        assert_eq!([s.samples[0].len(), s.samples[1].len()], [1, 1]);
    }

    #[test]
    fn a_cut_is_lidded_and_a_hole_the_mesh_had_is_not() {
        let (a, b, c, d) = (
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(0.0, 1.0, 0.0),
            v(0.0, 0.0, 1.0),
        );
        // Three faces of a tetrahedron on bind 0; the fourth, when there is one, on bind 1.
        let lids = |faces: &[[Vec3; 3]]| {
            let verts: Vec<Vec3> = faces.concat();
            let n = verts.len();
            let bones = (0..n).map(|i| i32::from(i >= 9)).collect();
            let index = (0..).take(n).collect();
            let s = SkinSurface::new(verts, Vec::new(), bones, vec![1.0; n], index).unwrap();
            let binds = Binds {
                found: &[true, true],
                wanted: &[true, false],
                to_world: Xform::IDENTITY,
            };
            let mut middle = v(0.0, 0.0, 0.0);
            let baked = s.bake(&binds, &mut middle, |_| Xform::IDENTITY);
            caps(&[(&s, &baked)])
        };
        let open = [[a, b, c], [a, d, b], [a, c, d]];
        assert!(lids(&open).0.is_empty(), "a hole the mesh had stays open");

        let (at, normals) = lids(&[open[0], open[1], open[2], [b, d, c]]);
        assert_eq!(at.len(), 9, "a fan over the three cut edges");
        for normal in normals {
            let out = normal.x + normal.y + normal.z;
            assert!(out > 0.0, "the lid faces out of the piece: {out}");
        }
    }

    #[test]
    fn a_bake_takes_the_wanted_binds_triangles_where_they_are_posed() {
        let binds = Binds {
            found: &[true, true],
            wanted: &[false, true],
            to_world: Xform::IDENTITY,
        };
        let mut middle = v(0.0, 0.0, 0.0);
        let mut asked = 0;
        let baked = surface().bake(&binds, &mut middle, |bind| {
            asked += 1;
            Xform {
                origin: v(0.0, bind as f32 * 4.0, 0.0),
                ..Xform::IDENTITY
            }
        });
        assert_eq!(baked.source, [3, 4, 5]);
        assert_eq!(asked, 2);
        assert_eq!((baked.at[0].x, baked.at[0].y), (3.0, 3.0));
        assert_eq!((middle.x, middle.y), (12.0, 9.0));
    }

    #[test]
    fn arrays_that_do_not_fit_are_refused() {
        let one = || vec![v(0.0, 0.0, 0.0)];
        assert!(SkinSurface::new(one(), one(), vec![0], vec![1.0], vec![1]).is_none());
        assert!(SkinSurface::new(one(), one(), vec![0], vec![], vec![0]).is_none());
        assert!(SkinSurface::new(vec![], vec![], vec![], vec![], vec![]).is_none());
    }
}
