//! `GSSimNavPoly`: GameSpice Bot's `GSBotNav.polygon_at` and the grid half of its `snap` (`_grid_closest`) over one
//! bake's polygons. Built with [method begin] and [method file], read-only after, so path workers may share it. The
//! script has no copy of it. `GSSimBotNavPrep` (`gs_bot/nav_prep.rs`) makes one with the islands known, which
//! [method on_island] needs.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navpoly::PolyIndex;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavPoly {
    index: Option<PolyIndex>,
    /// Per polygon: its island, when the maker knows them.
    island_of: Vec<i32>,
}

impl GSSimNavPoly {
    /// An index already filed, and the island of each of its polygons.
    pub(crate) fn of(index: PolyIndex, island_of: Vec<i32>) -> Gd<Self> {
        Gd::from_object(Self {
            index: Some(index),
            island_of,
        })
    }

    /// The island under `at`, within a metre up or down, or -1.
    pub(crate) fn island_at(&self, at: Vec3) -> i32 {
        self.island_within(at, 1.0)
    }

    /// The island under `at`, within `reach` metres up or down, or -1.
    pub(crate) fn island_within(&self, at: Vec3, reach: f64) -> i32 {
        self.index
            .as_ref()
            .and_then(|x| x.polygon_at(at, reach))
            .and_then(|i| self.island_of.get(i).copied())
            .unwrap_or(-1)
    }

    /// The nearest point of the mesh to `at` when closer than a metre.
    pub(crate) fn near(&self, at: Vec3) -> Option<Vec3> {
        self.index.as_ref().and_then(|x| x.closest(at))
    }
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
        self.island_of.clear();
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
    pub(crate) fn closest(&self, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNavPoly.closest");
        self.index
            .as_ref()
            .and_then(|x| x.closest(v3(at)))
            .map_or(Vector3::INF, |p| Vector3::new(p.x, p.y, p.z))
    }

    /// The polygon under [param at], within [param reach] metres up or down, or -1.
    #[func]
    pub(crate) fn polygon_at(&self, at: Vector3, reach: f64) -> i64 {
        crate::calls::hit("GSSimNavPoly.polygon_at");
        self.index
            .as_ref()
            .and_then(|x| x.polygon_at(v3(at), reach))
            .map_or(-1, |i| i as i64)
    }

    /// The triangles of [param islands] by grid cell, as `GSSimAhead.set_course` takes a course's landing.
    #[func]
    fn island_triangles(&self, islands: PackedInt32Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimNavPoly.island_triangles");
        let wanted = islands.as_slice();
        self.index
            .as_ref()
            .map_or_else(PackedFloat64Array::new, |x| {
                PackedFloat64Array::from(x.triangle_rows(|i| {
                    self.island_of
                        .get(i)
                        .is_some_and(|own| wanted.contains(own))
                }))
            })
    }

    /// Whether [param at] is over island [param island], within [param reach] metres up or down. False when this was
    /// not made with the islands.
    #[func]
    pub(crate) fn on_island(&self, island: i32, at: Vector3, reach: f64) -> bool {
        crate::calls::hit("GSSimNavPoly.on_island");
        self.index
            .as_ref()
            .is_some_and(|x| x.stands(v3(at), reach, |i| self.island_of.get(i) == Some(&island)))
    }
}
