//! `GSSimMeshCut`: a mesh's triangles sorted by a box (`gs_sim_present::cut`), for gs-vehicle's
//! `GSVehicleDebris.carve`. The script reads the surfaces and makes the two meshes.

use crate::ribbons::v;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::cut::{Cutter, Split};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMeshCut {
    cutter: Cutter,
    split: Split,
}

#[godot_api]
impl GSSimMeshCut {
    /// Starts a new mesh: the triangles whose middle is inside [param region] come off.
    #[func]
    fn begin(&mut self, region: Aabb) {
        crate::calls::hit("GSSimMeshCut.begin");
        self.cutter = Cutter::new(v(region.position), v(region.size));
        self.split = Split::default();
    }

    /// Sorts one surface (an empty [param idx] is its corners in order); true when any triangle comes off.
    #[func]
    fn split(&mut self, verts: PackedVector3Array, idx: PackedInt32Array) -> bool {
        crate::calls::hit("GSSimMeshCut.split");
        let verts: Vec<Vec3> = verts.as_slice().iter().map(|p| v(*p)).collect();
        self.split = self.cutter.split(&verts, idx.as_slice());
        !self.split.cut.is_empty()
    }

    /// The last surface's indices that stay.
    #[func]
    fn kept(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimMeshCut.kept");
        PackedInt32Array::from(self.split.kept.as_slice())
    }

    /// The last surface's indices that come off.
    #[func]
    fn cut(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimMeshCut.cut");
        PackedInt32Array::from(self.split.cut.as_slice())
    }

    /// The box round every corner that came off since [method begin].
    #[func]
    fn bounds(&self) -> Aabb {
        crate::calls::hit("GSSimMeshCut.bounds");
        let (at, size) = self.cutter.bounds();
        Aabb::new(
            Vector3::new(at.x, at.y, at.z),
            Vector3::new(size.x, size.y, size.z),
        )
    }
}
