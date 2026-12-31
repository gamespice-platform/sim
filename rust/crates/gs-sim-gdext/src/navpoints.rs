//! `GSSimNavPoints`: GameSpice NPC's `GSNpcNavData.nearest_point_where` over the data's points, bucketed the way
//! the script buckets them. Built on the first query after the points change ([method build]), read-only after,
//! so path workers may share it. The script stays the fallback (no library, the web build, or `npc_native_nav`
//! off) and gs-npc's selftest holds the two to the same index over seeded queries.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navbuild::points::PointIndex;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavPoints {
    index: Option<PointIndex>,
}

#[inline]
pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

impl GSSimNavPoints {
    /// The index, once built.
    pub(crate) fn point_index(&self) -> Option<&PointIndex> {
        self.index.as_ref()
    }
}

#[godot_api]
impl GSSimNavPoints {
    /// Buckets [param points] in cells [param bucket_size] wide (`GSNpcNavData._bucket_size`). False, and
    /// nothing kept, for a size that is not positive.
    #[func]
    pub(crate) fn build(&mut self, points: PackedVector3Array, bucket_size: f64) -> bool {
        crate::calls::hit("GSSimNavPoints.build");
        self.index = None;
        if bucket_size.is_nan() || bucket_size <= 0.0 {
            return false;
        }
        let pts = points.as_slice().iter().map(|v| v3(*v)).collect();
        self.index = Some(PointIndex::new(pts, bucket_size));
        true
    }

    /// How many points the index holds; -1 with none built.
    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimNavPoints.size");
        self.index.as_ref().map_or(-1, |x| x.points().len() as i64)
    }

    /// `GSNpcNavData.nearest_point` with [param limit] already resolved: the lowest index among the nearest
    /// points within it, or -1.
    #[func]
    pub(crate) fn nearest(&self, p: Vector3, limit: f64) -> i64 {
        crate::calls::hit("GSSimNavPoints.nearest");
        self.index
            .as_ref()
            .and_then(|x| x.nearest_by(v3(p), limit, |_| true))
            .map_or(-1, |i| i as i64)
    }

    /// [method nearest] for each of [param places], keeping those with a point within [param limit].
    #[func]
    pub(crate) fn nearest_each(&self, places: PackedVector3Array, limit: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimNavPoints.nearest_each");
        let Some(index) = self.index.as_ref() else {
            return PackedInt32Array::new();
        };
        places
            .as_slice()
            .iter()
            .filter_map(|p| index.nearest_by(v3(*p), limit, |_| true))
            .map(|i| i as i32)
            .collect()
    }

    /// Every point `nearest_point_where` could answer, nearest first, ties by the lower index: the first one
    /// the predicate accepts is its answer. Empty with none built.
    #[func]
    pub(crate) fn ranked(&self, p: Vector3, limit: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimNavPoints.ranked");
        let Some(index) = self.index.as_ref() else {
            return PackedInt32Array::new();
        };
        let mut found = Vec::new();
        index.ranked(v3(p), limit, &mut found);
        found.iter().map(|&(_, i)| i as i32).collect()
    }
}

pub(crate) fn ensure(data: &mut Gd<Object>) {
    let points = data.get("points").to::<PackedVector3Array>();
    if data.get("_indexed_count").to::<i64>() == points.len() as i64 {
        return;
    }
    let spacing = data.get("grid_spacing").to::<f64>();
    let cell = if spacing > 0.0 {
        spacing
    } else {
        data.get("point_radius").to()
    };
    let mut native = GSSimNavPoints::new_gd();
    native
        .bind_mut()
        .build(points.clone(), (cell * 2.0).max(1.0));
    data.set("_native_points", &native.to_variant());
    data.set("_indexed_count", &(points.len() as i64).to_variant());
}
