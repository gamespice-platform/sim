//! `GSSimNavRoute`: GameSpice Bot's `GSBotNav.path` and `route` over one bake's polygons and its ride links, with the
//! corners `NavigationServer3D` gives. Queries only read, so path workers may share one between [method links] calls.
//! The script asks the navigation server when the class is missing or refuses.

use std::cell::RefCell;

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navroute::{Cells, Hold, RouteMesh, Scratch, Sides, Way};

/// The side that keeps off nothing.
const NOBODY: i32 = i32::MIN;

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavRoute {
    mesh: Option<Sides>,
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
    fn way(&self, side: i32, from: Vector3, to: Vector3) -> Option<Way> {
        let mesh = self.mesh.as_ref()?;
        SCRATCH.with_borrow_mut(|scratch| mesh.way(side, v3(from), v3(to), scratch))
    }

    fn answer(way: Option<Way>) -> VarDictionary {
        let mut answer = VarDictionary::new();
        if let Some(way) = way {
            answer.set("points", &packed(&way.points));
            answer.set("rides", &PackedInt32Array::from(way.rides));
        }
        answer
    }

    fn told(&self, side: i32, from: Vector3, to: Vector3) -> VarDictionary {
        let kept = self.mesh.as_ref().is_some_and(|mesh| mesh.avoids(side));
        let way = self.way(side, from, to);
        let short = kept && way.as_ref().is_some_and(|way| way.short);
        let mut answer = Self::answer(way);
        if short {
            answer.set("short", true);
        }
        answer
    }
}

#[godot_api]
impl GSSimNavRoute {
    /// Takes the polygons `polys[offsets[i]..offsets[i + 1]]` over [param vertices], joined as a map with this cell
    /// size, cell height and merge scale joins them. False, and nothing kept, on input the script must answer itself.
    #[func]
    pub(crate) fn begin(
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
        self.mesh = RouteMesh::new(&points, polys.as_slice(), offsets.as_slice(), cells)
            .ok()
            .map(Sides::new);
        self.mesh.is_some()
    }

    /// Replaces the one-way ride links, in the order the server holds them. False on unequal lengths or no mesh.
    #[func]
    pub(crate) fn links(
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
    pub(crate) fn path(&self, from: Vector3, to: Vector3) -> PackedVector3Array {
        crate::calls::hit("GSSimNavRoute.path");
        packed(&self.way(NOBODY, from, to).unwrap_or_default().points)
    }

    /// `{"points", "rides"}` as `GSBotNav.route` answers; empty when it cannot, and the script asks the server.
    #[func]
    fn route(&self, from: Vector3, to: Vector3) -> VarDictionary {
        crate::calls::hit("GSSimNavRoute.route");
        Self::answer(self.way(NOBODY, from, to))
    }

    /// Replaces the ground [param side] keeps off: the boxes from `lows[i]` to `highs[i]` that a body's feet must stay
    /// out of (none: it goes everywhere again). How many polygons it is kept off, -1 on input that is not taken. Like
    /// [method links] it must not run beside a query; the links hold for every side, whichever call comes first.
    #[func]
    pub(crate) fn avoid(
        &mut self,
        side: i32,
        lows: PackedVector3Array,
        highs: PackedVector3Array,
    ) -> i64 {
        crate::calls::hit("GSSimNavRoute.avoid");
        let Some(mesh) = self.mesh.as_mut().filter(|_| lows.len() == highs.len()) else {
            return -1;
        };
        let holds: Vec<Hold> = all(&lows).into_iter().zip(all(&highs)).collect();
        mesh.avoid(side, &holds).map_or(-1, |held| held as i64)
    }

    /// [method route] for a body of [param side], around the ground it keeps off; one that stands there is led out.
    /// Without a way it ends as near [param to] as that side may go, with `"short": true`. A side that keeps off
    /// nothing gets [method route]'s answer.
    #[func]
    fn route_for(&self, from: Vector3, to: Vector3, side: i32) -> VarDictionary {
        crate::calls::hit("GSSimNavRoute.route_for");
        self.told(side, from, to)
    }

    /// [method route_for] for a body anywhere: it begins at the point of the mesh nearest to [param from].
    #[func]
    pub(crate) fn way_from(&self, from: Vector3, to: Vector3, side: i32) -> VarDictionary {
        crate::calls::hit("GSSimNavRoute.way_from");
        let on = self
            .mesh
            .as_ref()
            .map_or(v3(from), |mesh| mesh.closest(v3(from)));
        self.told(side, Vector3::new(on.x, on.y, on.z), to)
    }

    /// Whether [param to] can be walked to from [param from], rides too, without a search; ground a side keeps off
    /// counts as walked. False without a mesh.
    #[func]
    pub(crate) fn joined(&self, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimNavRoute.joined");
        self.mesh
            .as_ref()
            .is_some_and(|mesh| mesh.joined(v3(from), v3(to)))
    }
}
