//! `GSSimKillLens`: a kill replay's lens held off the wall behind its eye, and the recoil of the shots it replays
//! (Fatal Contact's kill view). A lens that is inside a wall even so steps out to the nearest clear point.

use godot::classes::{Camera3D, PhysicsDirectSpaceState3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::lens::Push;

use crate::camera_sweep::Sweep;

/// Metres behind the eye the lens is swept from (`FcKillPov.CLEAR_BACK`), and its radius.
const BACK: f64 = 0.6;
const RADIUS: f64 = 0.12;
/// How fast the lens returns once the wall is gone, metres per second.
const EASE: f64 = 6.0;
/// The way out of a wall: directions tried around the eye, metres a step, and how far it looks.
const WAYS: usize = 16;
const STEP: f64 = 0.12;
const REACH: f64 = 1.2;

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
    /// Holds [param camera] off the walls of [param mask] (0: none).
    #[func(rename = clear)]
    fn clear_script(&mut self, camera: Gd<Camera3D>, mask: i64, delta: f64) {
        crate::calls::hit("GSSimKillLens.clear");
        self.clear(camera, mask, delta);
    }

    /// Where a lens at [param eye] looking along [param dir] may stand clear of the solids of [param mask].
    #[func]
    fn clear_eye(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        eye: Vector3,
        dir: Vector3,
        mask: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimKillLens.clear_eye");
        self.clear_point(&mut space, eye, dir, mask)
    }

    /// Turns [param camera] by a shot's [param punch] (degrees up and across) and narrows it by [param zoom].
    #[func(rename = kick)]
    fn kick_script(&self, camera: Gd<Camera3D>, punch: Vector2, zoom: f64) {
        crate::calls::hit("GSSimKillLens.kick");
        kick(camera, punch, zoom);
    }

    /// The replay ended: the next one starts from its own eye.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimKillLens.reset");
        self.push = Push::default();
    }
}

impl GSSimKillLens {
    pub(crate) fn rest(&mut self) {
        self.push = Push::default();
    }

    pub(crate) fn clear(&mut self, mut camera: Gd<Camera3D>, mask: i64, delta: f64) {
        if mask == 0 || !camera.is_inside_tree() {
            return;
        }
        let Some(mut space) = camera
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state())
        else {
            return;
        };
        let at = camera.get_global_position();
        let dir = -camera.get_global_basis().col_c();
        let want = self.clear_point(&mut space, at, dir, mask);
        // Out at once when that is further off, eased back when it is nearer.
        let push = self.push.step(v(want - at), EASE, delta);
        camera.set_global_position(at + Vector3::new(push.x, push.y, push.z));
    }

    fn clear_point(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        eye: Vector3,
        dir: Vector3,
        mask: i64,
    ) -> Vector3 {
        let probe = self.probe.get_or_insert_with(Sweep::new);
        probe.aim(RADIUS, mask as u32);
        let forward = dir.normalized_or_zero();
        let back = eye - forward * BACK as f32;
        let along = probe.clear_length(space, back, eye);
        let placed = back + forward * along as f32;
        if probe.inside(space, placed) {
            return step_out(probe, space, eye, forward).unwrap_or(placed);
        }
        placed
    }
}

/// The nearest clear point around [param eye]: level first, back along the look before sideways before ahead, then up.
fn step_out(
    probe: &mut Sweep,
    space: &mut Gd<PhysicsDirectSpaceState3D>,
    eye: Vector3,
    forward: Vector3,
) -> Option<Vector3> {
    let level = Vector3::new(forward.x, 0.0, forward.z);
    let flat = if level.length() > 0.001 {
        level.normalized()
    } else {
        Vector3::FORWARD
    };
    let mut ways: Vec<Vector3> = (0..WAYS)
        .map(|i| {
            let angle = std::f64::consts::TAU * i as f64 / WAYS as f64;
            -flat.rotated(Vector3::UP, angle as f32)
        })
        .collect();
    ways.sort_by(|a, b| b.dot(-flat).total_cmp(&a.dot(-flat)));
    ways.push(Vector3::UP);
    let mut reach = STEP;
    while reach <= REACH + 0.001 {
        for way in &ways {
            let at = eye + *way * reach as f32;
            if !probe.inside(space, at) {
                return Some(at);
            }
        }
        reach += STEP;
    }
    None
}

pub(crate) fn kick(mut camera: Gd<Camera3D>, punch: Vector2, zoom: f64) {
    if punch.is_finite() {
        camera.rotate_object_local(Vector3::RIGHT, f64::from(punch.x).to_radians() as f32);
        camera.global_rotate(Vector3::UP, f64::from(punch.y).to_radians() as f32);
    }
    let fov = f64::from(camera.get_fov()) * zoom;
    camera.set_fov(fov as f32);
}
