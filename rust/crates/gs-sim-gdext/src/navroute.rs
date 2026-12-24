//! `GSSimNavRoute`: GameSpice Bot's `GSBotNav.path` and `route` over one bake's polygons and its ride links, with the
//! corners `NavigationServer3D` gives. Queries only read, so path workers may share one between [method links] calls.
//! The script asks the navigation server when the class is missing or refuses.

use std::cell::RefCell;

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navroute::{Cells, RouteMesh, Scratch, Way};

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavRoute {
    mesh: Option<RouteMesh>,
}

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn all(points: &PackedVector3Array) -> Vec<Vec3> {
    points.as_slice().iter().map(|&v| v3(v)).collect()
}

fn packed(points: &[Vec3]) -> PackedVector3Array {
    points.iter().map(|p| Vector3::new(p.x, p.y, p.z)).collect()
}

impl GSSimNavRoute {
    fn way(&self, from: Vector3, to: Vector3) -> Option<Way> {
        let mesh = self.mesh.as_ref()?;
        SCRATCH.with_borrow_mut(|scratch| mesh.way(v3(from), v3(to), scratch))
    }
}

#[godot_api]
impl GSSimNavRoute {
    /// Takes the polygons `polys[offsets[i]..offsets[i + 1]]` over [param vertices], joined as a map with this cell
    /// size, cell height and merge scale joins them. False, and nothing kept, on input the script must answer itself.
    #[func]
    fn begin(
        &mut self,
        vertices: PackedVector3Array,
        polys: PackedInt32Array,
        offsets: PackedInt32Array,
        cell_size: f64,
        cell_height: f64,
        merge_scale: f64,
    ) -> bool {
        crate::calls::hit("GSSimNavRoute.begin");
        let cells = Cells {
            size: cell_size as f32,
            height: cell_height as f32,
            merge: merge_scale as f32,
        };
        let points = all(&vertices);
        self.mesh = RouteMesh::new(&points, polys.as_slice(), offsets.as_slice(), cells).ok();
        self.mesh.is_some()
    }

    /// Replaces the one-way ride links, in the order the server holds them. False on unequal lengths or no mesh.
    #[func]
    fn links(
        &mut self,
        from: PackedVector3Array,
        to: PackedVector3Array,
        ids: PackedInt32Array,
        costs: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimNavRoute.links");
        self.mesh.as_mut().is_some_and(|mesh| {
            mesh.set_links(&all(&from), &all(&to), ids.as_slice(), costs.as_slice())
        })
    }

    /// The corners from [param from] to [param to]; empty when there is no way.
    #[func]
    fn path(&self, from: Vector3, to: Vector3) -> PackedVector3Array {
        crate::calls::hit("GSSimNavRoute.path");
        packed(&self.way(from, to).unwrap_or_default().points)
    }

    /// `{"points", "rides"}` as `GSBotNav.route` answers; empty when it cannot, and the script asks the server.
    #[func]
    fn route(&self, from: Vector3, to: Vector3) -> VarDictionary {
        crate::calls::hit("GSSimNavRoute.route");
        let mut answer = VarDictionary::new();
        if let Some(way) = self.way(from, to) {
            answer.set("points", &packed(&way.points));
            answer.set("rides", &PackedInt32Array::from(way.rides));
        }
        answer
    }
}
