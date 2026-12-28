//! `GSSimHullSweep`: `GSFpsHullBody.sweep` past the map's answer, for a single sweep a script asks between ticks. The
//! native ticks and slides do the same inside `gs_sim_motor`.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_motor::Hit;
use gs_sim_motor::slide::{Aabb, nearest_hull};

use crate::motor::{mv, packed};

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimHullSweep {
    boxes: Vec<Aabb>,
    near: Vec<Aabb>,
    near_index: Vec<usize>,
}

#[godot_api]
impl GSSimHullSweep {
    /// The hull that stops the sweep before the map does at `limit` (its fraction; above 1 for no map contact), in the
    /// layout `GSFpsBody._hit_of` reads; empty when none does.
    #[func]
    fn sweep(
        &mut self,
        boxes: AnyArray,
        from: Vector3,
        motion: Vector3,
        height: f64,
        radius: f64,
        limit: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimHullSweep.sweep");
        self.boxes.clear();
        for v in boxes.iter_shared() {
            // An entry that is no box keeps its place, so the ids after it stay right.
            let b = v.try_to::<godot::builtin::Aabb>().unwrap_or_default();
            self.boxes.push(Aabb {
                pos: mv(b.position),
                size: mv(b.size),
            });
        }
        let hull = nearest_hull(
            mv(from),
            mv(motion),
            height,
            radius,
            &self.boxes,
            &mut self.near,
            &mut self.near_index,
        );
        match hull {
            Some(h) if limit > h.fraction => packed(&h),
            _ => packed(&Hit::MISS),
        }
    }
}
