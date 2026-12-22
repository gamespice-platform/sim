//! `GSSimCameraCrowd`: which of a crowd stand at a camera or on the line to what it watches
//! (`GSCameraFade._analytic`, GameSpice Core), each taken as an upright capsule.
//!
//! A sphere test drops most of a crowd; the few left are decided by the engine's own `Geometry3D`,
//! the calls the script makes, so both sides pick the same bodies. Drawing only.

use godot::classes::Geometry3D;
use godot::prelude::*;

/// Metres the sphere test keeps beyond the capsule, so rounding never drops a body the exact test takes.
const SLACK: f32 = 0.05;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCameraCrowd {}

/// The point of the segment `a`-`b` nearest `p`.
fn nearest(p: Vector3, a: Vector3, b: Vector3) -> Vector3 {
    let along = b - a;
    let len2 = along.length_squared();
    if len2 < 1e-12 {
        return a;
    }
    a + along * ((p - a).dot(along) / len2).clamp(0.0, 1.0)
}

#[godot_api]
impl GSSimCameraCrowd {
    #[constant]
    const API: i64 = 1;

    /// Of [param bodies], those within [param near] of [param camera] or [param line] of the segment to [param line_end]
    /// ([param line] below 0 for no line), in order: twice the index, plus 1 for one at the camera.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn hits(
        &self,
        bodies: VarArray,
        camera: Vector3,
        line_end: Vector3,
        near: f64,
        line: f64,
        radius: f64,
        height: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCameraCrowd.hits");
        let mut out = PackedInt32Array::new();
        let geometry = Geometry3D::singleton();
        let low = Vector3::UP * radius as f32;
        let high = Vector3::UP * (height - radius).max(radius) as f32;
        let (middle, half) = ((low + high) * 0.5, (high - low).length() * 0.5);
        let reach = near.max(line).max(0.0) as f32 + radius as f32 + half + SLACK;
        let end = if line < 0.0 { camera } else { line_end };
        for (i, body) in bodies.iter_shared().enumerate() {
            let Ok(body) = body.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if !body.is_instance_valid() || !body.is_inside_tree() || !body.is_visible() {
                continue;
            }
            let feet = body.get_global_position();
            let centre = feet + middle;
            if centre.distance_to(nearest(centre, camera, end)) > reach {
                continue;
            }
            let (a, b) = (feet + low, feet + high);
            let on_axis = geometry.get_closest_point_to_segment(camera, a, b);
            if f64::from(on_axis.distance_to(camera)) < near + radius {
                out.push(i as i32 * 2 + 1);
                continue;
            }
            if line < 0.0 {
                continue;
            }
            let pair = geometry.get_closest_points_between_segments(camera, line_end, a, b);
            if f64::from(pair[0].distance_to(pair[1])) < line + radius {
                out.push(i as i32 * 2);
            }
        }
        out
    }
}
