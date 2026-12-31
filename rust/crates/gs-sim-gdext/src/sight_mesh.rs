//! `GSSimSightMesh`: the mesh maths of zee-gs-weapons' sights (`gs_sim_present::sight_mesh`), for `zee_own_sight.gd`
//! and `zee_sight_cut.gd`. The scripts read the surfaces, cache per model and build the meshes.

use crate::ribbons::v;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_present::own_sight;
use gs_sim_present::sight_mesh::{self, Plane, SurfaceCut};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSightMesh {
    cut: SurfaceCut,
}

fn points(verts: &PackedVector3Array) -> Vec<Vec3> {
    verts.as_slice().iter().map(|p| v(*p)).collect()
}

fn xform(t: Transform3D) -> Xform {
    Xform {
        rows: t.basis.rows.map(v),
        origin: v(t.origin),
    }
}

/// Four floats a plane: its normal, then its distance.
fn planes(rows: &PackedFloat64Array) -> Vec<Plane> {
    rows.as_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|r| Plane {
            normal: Vec3::new(r[0] as f32, r[1] as f32, r[2] as f32),
            d: r[3],
        })
        .collect()
}

#[godot_api]
impl GSSimSightMesh {
    /// [param verts] in the order of [param index]; empty when an index is out of range.
    #[func]
    fn flat(&self, verts: PackedVector3Array, index: PackedInt32Array) -> PackedVector3Array {
        crate::calls::hit("GSSimSightMesh.flat");
        let verts = verts.as_slice();
        let whole = index.len() - index.len() % 3;
        let found: Option<Vec<Vector3>> = index.as_slice()[..whole]
            .iter()
            .map(|i| verts.get(usize::try_from(*i).ok()?).copied())
            .collect();
        PackedVector3Array::from(found.unwrap_or_default())
    }

    /// `[t_min, t_max, centre, y_max, hits]` of the triangles [param corners], or `[]` with no length along [param forward].
    #[func]
    fn sweep(
        &self,
        corners: PackedVector3Array,
        forward: Vector3,
        side: Vector3,
        steps: i64,
        depth: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimSightMesh.sweep");
        let steps = usize::try_from(steps).unwrap_or(0);
        match sight_mesh::sweep(&points(&corners), v(forward), v(side), steps, depth) {
            Some(s) => varray![
                s.t_min,
                s.t_max,
                s.centre,
                s.y_max,
                &PackedFloat32Array::from(s.hits)
            ],
            None => VarArray::new(),
        }
    }

    /// The sight the triangles [param corners] were made with, looked along [param forward] (level, normalised):
    /// `{kind, y, s, front_t, back_t}` with `post` when one shows, or `{}`.
    #[func]
    pub(crate) fn own_sight(&self, corners: PackedVector3Array, forward: Vector3) -> VarDictionary {
        crate::calls::hit("GSSimSightMesh.own_sight");
        let f = v(forward);
        let side = Vec3::new(0.0, 1.0, 0.0).cross(f).normalized();
        let mut out = VarDictionary::new();
        let Some(sight) = own_sight::own_sight(&points(&corners), f, side) else {
            return out;
        };
        out.set("kind", if sight.aperture { "aperture" } else { "post" });
        out.set("y", sight.y);
        out.set("s", sight.s);
        out.set("front_t", sight.front_t);
        out.set("back_t", sight.back_t);
        if sight.post {
            out.set("post", true);
        }
        out
    }

    /// `[min, max]` of the dot of [param dir] with [param verts], or `[]` with none.
    #[func]
    fn span(&self, verts: PackedVector3Array, dir: Vector3) -> VarArray {
        crate::calls::hit("GSSimSightMesh.span");
        match sight_mesh::span(&points(&verts), v(dir)) {
            Some((lo, hi)) => varray![lo, hi],
            None => VarArray::new(),
        }
    }

    /// How deep along [param axis] the nearest of [param verts] inside [param rows]' planes is, at or past [param from], else infinite.
    #[func]
    fn nearest_inside(
        &self,
        verts: PackedVector3Array,
        to_space: Transform3D,
        rows: PackedFloat64Array,
        eye: Vector3,
        axis: Vector3,
        from: f64,
    ) -> f64 {
        crate::calls::hit("GSSimSightMesh.nearest_inside");
        sight_mesh::nearest_inside(
            &points(&verts),
            &xform(to_space),
            &planes(&rows),
            v(eye),
            v(axis),
            from,
        )
    }

    /// Takes the region out of one surface: how many triangles it touched, or -1 when an index is out of range.
    /// The blends and [method removed_points] read this cut.
    #[func]
    fn cut(
        &mut self,
        verts: PackedVector3Array,
        index: PackedInt32Array,
        to_space: Transform3D,
        rows: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimSightMesh.cut");
        let made = SurfaceCut::new(
            &points(&verts),
            index.as_slice(),
            &xform(to_space),
            &planes(&rows),
        );
        let ok = made.is_some();
        self.cut = made.unwrap_or_default();
        if ok { self.cut.removed } else { -1 }
    }

    /// The corners of what the last cut took away.
    #[func]
    fn removed_points(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimSightMesh.removed_points");
        self.cut
            .points
            .iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }

    /// The new corners' positions, or their normals when [param unit].
    #[func]
    fn blend3(&self, src: PackedVector3Array, unit: bool) -> PackedVector3Array {
        crate::calls::hit("GSSimSightMesh.blend3");
        let src: Vec<[f32; 3]> = src.as_slice().iter().map(|p| [p.x, p.y, p.z]).collect();
        let rows = self.cut.blend(&src).into_iter();
        rows.map(|[x, y, z]| {
            let p = Vec3::new(x, y, z);
            let p = if unit { p.normalized() } else { p };
            Vector3::new(p.x, p.y, p.z)
        })
        .collect()
    }

    /// The new corners' texture coordinates.
    #[func]
    fn blend2(&self, src: PackedVector2Array) -> PackedVector2Array {
        crate::calls::hit("GSSimSightMesh.blend2");
        let src: Vec<[f32; 2]> = src.as_slice().iter().map(|p| [p.x, p.y]).collect();
        let rows = self.cut.blend(&src).into_iter();
        rows.map(|[x, y]| Vector2::new(x, y)).collect()
    }

    /// The new corners' colours.
    #[func]
    fn blend_colors(&self, src: PackedColorArray) -> PackedColorArray {
        crate::calls::hit("GSSimSightMesh.blend_colors");
        let src: Vec<[f32; 4]> = src
            .as_slice()
            .iter()
            .map(|c| [c.r, c.g, c.b, c.a])
            .collect();
        let rows = self.cut.blend(&src).into_iter();
        rows.map(|[r, g, b, a]| Color::from_rgba(r, g, b, a))
            .collect()
    }

    /// The new corners' tangents, four floats each.
    #[func]
    fn blend_tangents(&self, src: PackedFloat32Array) -> PackedFloat32Array {
        crate::calls::hit("GSSimSightMesh.blend_tangents");
        PackedFloat32Array::from(self.cut.blend_tangents(src.as_slice()))
    }
}
