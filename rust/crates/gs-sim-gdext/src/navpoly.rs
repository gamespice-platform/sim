//! `GSSimNavPoly`: GameSpice Bot's `GSBotNav.polygon_at` and the grid half of its `snap` (`_grid_closest`) over one
//! bake's polygons. Built with [method begin] and [method file], read-only after, so path workers may share it. The
//! script stays the fallback (no library, the web build, or `GSBotNav.native_queries` off) and gs-bot's selftest
//! holds the two to the same answers.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navpoly::PolyIndex;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavPoly {
    index: Option<PolyIndex>,
}

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[godot_api]
impl GSSimNavPoly {
    /// Takes the polygons `polys[offsets[i]..offsets[i + 1]]` over [param vertices]. False, and nothing kept, on input
    /// the caller must answer in script: no polygon, offsets that do not cover `polys`, a polygon with no corner, a
    /// corner outside [param vertices], a vertex that is not finite.
    #[func]
    fn begin(
        &mut self,
        vertices: PackedVector3Array,
        polys: PackedInt32Array,
        offsets: PackedInt32Array,
    ) -> bool {
        crate::calls::hit("GSSimNavPoly.begin");
        let points: Vec<Vec3> = vertices.as_slice().iter().map(|v| v3(*v)).collect();
        self.index = PolyIndex::new(&points, polys.as_slice(), offsets.as_slice()).ok();
        self.index.is_some()
    }

    /// Files the next [param count] polygons in the grid; true when all are and the queries answer.
    #[func]
    fn file(&mut self, count: i64) -> bool {
        crate::calls::hit("GSSimNavPoly.file");
        self.index
            .as_mut()
            .is_some_and(|x| x.file(usize::try_from(count).unwrap_or(0)))
    }

    /// The nearest point of the mesh to [param at] when closer than a metre, else `Vector3.INF`.
    #[func]
    fn closest(&self, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNavPoly.closest");
        self.index
            .as_ref()
            .and_then(|x| x.closest(v3(at)))
            .map_or(Vector3::INF, |p| Vector3::new(p.x, p.y, p.z))
    }

    /// The polygon under [param at], within [param reach] metres up or down, or -1.
    #[func]
    fn polygon_at(&self, at: Vector3, reach: f64) -> i64 {
        crate::calls::hit("GSSimNavPoly.polygon_at");
        self.index
            .as_ref()
            .and_then(|x| x.polygon_at(v3(at), reach))
            .map_or(-1, |i| i as i64)
    }
}
