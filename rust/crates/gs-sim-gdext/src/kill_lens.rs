//! `GSSimKillLens`: a kill replay's lens held off the wall behind its eye, and the recoil of the shots it replays
//! (Fatal Contact's `_clear_lens` and `_kick`). A lens that is inside a wall even so is the script's to step out.

use godot::classes::{
    Camera3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    PhysicsShapeQueryParameters3D, SphereShape3D,
};
use godot::prelude::*;
use gs_sim_math::{Vec3, clampf, maxf, minf};
use gs_sim_present::lens::Push;

/// Metres behind the eye the lens is swept from (`FcKillPov.CLEAR_BACK`), and its radius.
const BACK: f64 = 0.6;
const RADIUS: f64 = 0.12;
/// How fast the lens returns once the wall is gone, metres per second.
const EASE: f64 = 6.0;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

struct Probe {
    ball: Gd<PhysicsShapeQueryParameters3D>,
    ray: Gd<PhysicsRayQueryParameters3D>,
    position: Variant,
}

impl Probe {
    fn new() -> Self {
        let mut shape = SphereShape3D::new_gd();
        shape.set_radius(RADIUS as f32);
        let mut ball = PhysicsShapeQueryParameters3D::new_gd();
        ball.set_shape(&shape);
        ball.set_collide_with_areas(false);
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collide_with_areas(false);
        Self {
            ball,
            ray,
            position: "position".to_variant(),
        }
    }

    /// `GSCameraProbe.clear_length`: how far the lens goes from `from` to `to` before it meets something.
    fn clear_length(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        from: Vector3,
        to: Vector3,
    ) -> f64 {
        let offset = to - from;
        let length = f64::from(offset.length());
        if length < 0.0001 {
            return length;
        }
        self.ball
            .set_transform(Transform3D::new(Basis::IDENTITY, from));
        self.ball.set_motion(offset);
        let mut safe = length;
        if let Some(part) = space.cast_motion(&self.ball).get(0) {
            safe = clampf(f64::from(part), 0.0, 1.0) * length;
        }
        self.ray.set_from(from);
        self.ray.set_to(to);
        if let Some(hit) = space.intersect_ray(&self.ray).get(&self.position) {
            let at: Vector3 = hit.to();
            safe = minf(
                safe,
                maxf(f64::from(v(from).distance_to(v(at))) - RADIUS, 0.0),
            );
        }
        safe
    }

    /// `GSCameraProbe.is_inside`.
    fn inside(&mut self, space: &mut Gd<PhysicsDirectSpaceState3D>, at: Vector3) -> bool {
        self.ball
            .set_transform(Transform3D::new(Basis::IDENTITY, at));
        self.ball.set_motion(Vector3::ZERO);
        !space
            .intersect_shape_ex(&self.ball)
            .max_results(1)
            .done()
            .is_empty()
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillLens {
    probe: Option<Probe>,
    push: Push,
}

#[godot_api]
impl GSSimKillLens {
    /// Holds [param camera] off the walls of [param mask]. False when it is inside one even so: nothing moved, and the
    /// script finds the way out and hands it to [method settle].
    #[func]
    fn clear(&mut self, camera: Gd<Camera3D>, mask: i64, delta: f64) -> bool {
        crate::calls::hit("GSSimKillLens.clear");
        let Some(mut space) = camera
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state())
        else {
            return true;
        };
        let probe = self.probe.get_or_insert_with(Probe::new);
        probe.ball.set_collision_mask(mask as u32);
        probe.ray.set_collision_mask(mask as u32);
        let view = camera.get_global_transform();
        let forward = (-view.basis.col_c()).normalized_or_zero();
        let back = view.origin - forward * BACK as f32;
        let along = probe.clear_length(&mut space, back, view.origin);
        let placed = back + forward * along as f32;
        if probe.inside(&mut space, placed) {
            return false;
        }
        self.settle(camera, placed, delta);
        true
    }

    /// Moves [param camera] towards [param want]: at once when that is further off, eased when it is nearer.
    #[func]
    fn settle(&mut self, mut camera: Gd<Camera3D>, want: Vector3, delta: f64) {
        crate::calls::hit("GSSimKillLens.settle");
        let at = camera.get_global_position();
        let push = self.push.step(v(want - at), EASE, delta);
        camera.set_global_position(at + Vector3::new(push.x, push.y, push.z));
    }

    /// Turns [param camera] by a shot's [param punch] (degrees up and across) and narrows it by [param zoom].
    #[func]
    fn kick(&self, mut camera: Gd<Camera3D>, punch: Vector2, zoom: f64) {
        crate::calls::hit("GSSimKillLens.kick");
        if punch.is_finite() {
            camera.rotate_object_local(Vector3::RIGHT, f64::from(punch.x).to_radians() as f32);
            camera.global_rotate(Vector3::UP, f64::from(punch.y).to_radians() as f32);
        }
        let fov = f64::from(camera.get_fov()) * zoom;
        camera.set_fov(fov as f32);
    }

    /// The replay ended: the next one starts from its own eye.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimKillLens.reset");
        self.push = Push::default();
    }
}
