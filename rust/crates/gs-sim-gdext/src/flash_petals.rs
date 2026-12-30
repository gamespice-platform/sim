//! A procedural muzzle flash's crossed petals: where each quad sits, worked out for a whole shot in one call.

use godot::global::randf_range;
use godot::prelude::*;

use crate::shot_crowd::GSSimShotCrowd;

/// The widest a first-person petal is drawn, in metres.
const FIRST_PERSON_WIDE: f32 = 0.08;

#[godot_api(secondary)]
impl GSSimShotCrowd {
    /// The transforms of `count` unit quads crossed along the barrel at `muzzle`: Y along the barrel, X across it.
    /// `size` is the flash's, `length` the class's petal length; `first_person_scale` shrinks an own-view petal.
    #[func]
    pub(crate) fn petals(
        muzzle: Transform3D,
        count: i64,
        size: f32,
        length: f32,
        sniper: bool,
        first_person: bool,
        first_person_scale: f32,
    ) -> Array<Transform3D> {
        crate::calls::hit("GSSimShotCrowd.petals");
        let forward = -muzzle.basis.col_c().normalized();
        let up = if forward.dot(Vector3::UP).abs() < 0.98 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        let across = forward.cross(up).normalized();
        let mut out = Array::new();
        for i in 0..count {
            let x = across.rotated(forward, std::f32::consts::PI * i as f32 / count as f32);
            let jitter = randf_range(0.85, 1.2) as f32;
            let mut long = 0.16 * size * length * jitter;
            // The length cap alone leaves a launcher's petals a disc over its sight, so the own view caps the width too.
            let mut wide = 0.05 * size;
            if first_person {
                long = long.min(if sniper { 0.45 } else { 0.2 }) * first_person_scale;
                wide = wide.min(FIRST_PERSON_WIDE) * first_person_scale;
            } else {
                long = long.min(if sniper { 0.22 } else { 0.14 });
            }
            out.push(Transform3D::new(
                Basis::from_cols(x * wide, forward * long, x.cross(forward)),
                muzzle.origin + forward * (long * 0.5),
            ));
        }
        out
    }
}
