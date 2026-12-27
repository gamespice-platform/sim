//! `GSSimKillLens`: a kill replay's lens held off the wall behind its eye, and the recoil of the shots it replays
//! (Fatal Contact's `_clear_lens` and `_kick`). A lens that is inside a wall even so is the script's to step out.

use godot::classes::Camera3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::lens::Push;

use crate::camera_sweep::Sweep;

/// Metres behind the eye the lens is swept from (`FcKillPov.CLEAR_BACK`), and its radius.
const BACK: f64 = 0.6;
const RADIUS: f64 = 0.12;
/// How fast the lens returns once the wall is gone, metres per second.
const EASE: f64 = 6.0;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillLens {
    probe: Option<Sweep>,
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
        let probe = self.probe.get_or_insert_with(Sweep::new);
        probe.aim(RADIUS, mask as u32);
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
