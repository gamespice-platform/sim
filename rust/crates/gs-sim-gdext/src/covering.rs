//! `GSSimCovering`: which spot with a reach of its own is the nearest covering each of a tick's
//! points (`gs_sim_volumes::covering`). gs-map asks it which soundscape every player hears.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_volumes::covering::nearest_covering;

fn vecs(points: &PackedVector3Array) -> Vec<Vec3> {
    points
        .as_slice()
        .iter()
        .map(|p| Vec3::new(p.x, p.y, p.z))
        .collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCovering {}

#[godot_api]
impl GSSimCovering {
    /// Per point of [param points], the index of the nearest spot of [param at] no farther than its
    /// [param reach] (INF covers everywhere), the first of equals, or -1.
    #[func]
    fn nearest(
        &self,
        points: PackedVector3Array,
        at: PackedVector3Array,
        reach: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCovering.nearest");
        let best = nearest_covering(&vecs(&points), &vecs(&at), reach.as_slice());
        PackedInt32Array::from(best.as_slice())
    }
}
