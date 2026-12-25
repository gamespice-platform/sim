//! `GSSimVolumes`: a map's static volume boxes and, for a tick's players in one call, which stand
//! clear of all of them (`gs_sim_volumes`). A conservative prefilter: the caller skips its own
//! per-player volume scripts only where this says clear, so the script stays the rule.

use godot::prelude::*;
use gs_sim_volumes::{Bounds, VolumeSet};

fn v3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVolumes {
    set: VolumeSet,
}

impl GSSimVolumes {
    /// [`Self::clear_of`] for one point, from another class's native loop.
    pub(crate) fn is_clear(&self, point: [f32; 3], below: Vector3, above: Vector3) -> bool {
        self.set.is_clear(point, v3(below), v3(above))
    }

    /// [`Self::near_bits`] from another class's native loop.
    pub(crate) fn bits(&self, point: Vector3, below: Vector3, above: Vector3) -> i64 {
        self.set.near_bits(v3(point), v3(below), v3(above))
    }
}

#[godot_api]
impl GSSimVolumes {
    /// Forgets every box (a new map).
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimVolumes.clear");
        self.set.clear();
    }

    /// Adds one volume (a negative size is flipped, as `AABB.abs()`).
    #[func]
    fn add_box(&mut self, aabb: Aabb) {
        crate::calls::hit("GSSimVolumes.add_box");
        self.set
            .add(Bounds::from_position_size(v3(aabb.position), v3(aabb.size)));
    }

    /// Adds every box of [param boxes].
    #[func]
    fn add_boxes(&mut self, boxes: Array<Aabb>) {
        crate::calls::hit("GSSimVolumes.add_boxes");
        for b in boxes.iter_shared() {
            self.set
                .add(Bounds::from_position_size(v3(b.position), v3(b.size)));
        }
    }

    /// Adds one volume with [param bits] for [method near_bits].
    #[func]
    fn add_masked(&mut self, aabb: Aabb, bits: i64) {
        crate::calls::hit("GSSimVolumes.add_masked");
        self.set.add_masked(
            Bounds::from_position_size(v3(aabb.position), v3(aabb.size)),
            bits,
        );
    }

    /// The bits of every volume [param point] is near, or-ed together: near as in [method clear_of], and
    /// every bit for a point that is not finite.
    #[func]
    fn near_bits(&self, point: Vector3, below: Vector3, above: Vector3) -> i64 {
        crate::calls::hit("GSSimVolumes.near_bits");
        self.set.near_bits(v3(point), v3(below), v3(above))
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimVolumes.count");
        self.set.len() as i64
    }

    /// One byte per point of [param points]: 1 where it lies outside every volume grown by [param below]
    /// under its low corner and [param above] over its high one (a face counts as near), 0 where it does
    /// not or the point is not finite.
    #[func]
    fn clear_of(
        &self,
        points: PackedVector3Array,
        below: Vector3,
        above: Vector3,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimVolumes.clear_of");
        let pts: Vec<[f32; 3]> = points.as_slice().iter().map(|v| v3(*v)).collect();
        let out = self.set.clear_of(&pts, v3(below), v3(above));
        PackedByteArray::from(out.as_slice())
    }

    /// The indices, in order, of the boxes some upright column touches: feet at [param feet], as tall as
    /// [param heights]. For a caller that then runs its exact test on those boxes only.
    #[func]
    fn touched(&self, feet: PackedVector3Array, heights: PackedFloat32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimVolumes.touched");
        let at: Vec<[f32; 3]> = feet.as_slice().iter().map(|v| v3(*v)).collect();
        PackedInt32Array::from(self.set.touched(&at, heights.as_slice()).as_slice())
    }
}
