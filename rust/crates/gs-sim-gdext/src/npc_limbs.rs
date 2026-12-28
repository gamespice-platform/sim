//! `GSSimNpcLimbs`: which of an NPC's limbs a shot's point is in (gs-npc's `GSNpcLimbs.limb_at`).
//!
//! The script gathers each intact limb's polyline (its bones are scene reads); the distances and the pick
//! are one call.

use godot::prelude::*;
use gs_sim_math::Vec3;

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// From `p` to the segment `a`-`b`.
fn segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let length = ab.length_squared() as f64;
    if length <= 0.000001 {
        return p.distance_to(a) as f64;
    }
    let t = ((p - a).dot(ab) as f64 / length).clamp(0.0, 1.0);
    p.distance_to(a + ab.scale(t)) as f64
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcLimbs {}

#[godot_api]
impl GSSimNpcLimbs {
    /// Limb `i` is the next `counts[i]` points with radius `radii[i]`. The index of the limb holding
    /// `point` most deeply, or -1; a later limb has to be 5 cm deeper, so listed order breaks a tie.
    #[func]
    fn pick(
        points: PackedVector3Array,
        counts: PackedInt32Array,
        radii: PackedFloat64Array,
        point: Vector3,
    ) -> i64 {
        crate::calls::hit("GSSimNpcLimbs.pick");
        let points = points.as_slice();
        let p = v3(point);
        let mut from = 0usize;
        let mut best = -1i64;
        let mut best_gap = 0.0f64;
        for (i, (&count, &radius)) in counts.as_slice().iter().zip(radii.as_slice()).enumerate() {
            let to = (from + count.max(0) as usize).min(points.len());
            let line = &points[from..to];
            from = to;
            let mut near = f64::INFINITY;
            for (j, &a) in line.iter().enumerate() {
                let b = line[(j + 1).min(line.len() - 1)];
                near = near.min(segment(p, v3(a), v3(b)));
            }
            let gap = near - radius;
            if gap <= 0.0 && (best < 0 || gap < best_gap - 0.05) {
                best = i as i64;
                best_gap = gap;
            }
        }
        best
    }
}
