//! `GSSimFpsView`: a first-person camera written once a rendered frame. gs-player-controller's `GSFpsView` holds the
//! tuning and the nodes.

use crate::killview_roster::names;
use crate::stock::Stock;

static VIEW: Stock = Stock::new("gs_fps_view.gd", &["apply"]);

pub(super) fn draw(mut view: Gd<Object>, state: Variant, motor: Variant, delta: f64) {
    if VIEW.own(&view) != 0 || !VIEW.extends(&view) {
        view.call("apply", &[state, motor, delta.to_variant()]);
        return;
    }
    if !view.get("_ready_ok").booleanize() {
        return;
    }
    let (Ok(state), Ok(motor), Ok(mut native)) = (
        state.try_to::<Gd<Object>>(),
        motor.try_to::<Gd<Object>>(),
        view.get("_native").try_to::<Gd<GSSimFpsView>>(),
    ) else {
        return;
    };
    native.bind_mut().apply(view, motor, state, delta);
}
use crate::player_controller::view_motion::GSSimFpsViewMotion;
use crate::roster_tick::{field, vec3};
use godot::classes::Camera3D;
use godot::prelude::*;
use std::f32::consts::TAU;

const POSITION: usize = 0;
const VELOCITY: usize = 3;
const MODE: usize = 9;
const YAW: usize = 12;
const BLOCK: usize = 30;
/// How fast the bob settles in the air, per second.
const BOB_SETTLE: f32 = 8.0;

names! {
    _f, base_fov, bob_amount, bob_cycles_per_metre, bob_sway, external_angles, external_fov_scale, external_offset,
    eye_response, pitch, smooth_step_up, step_smooth_time,
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFpsView {
    body: Option<Gd<Node3D>>,
    head: Option<Gd<Node3D>>,
    camera: Option<Gd<Camera3D>>,
    #[init(val = GSSimFpsViewMotion::new_gd())]
    motion: Gd<GSSimFpsViewMotion>,
    eye_height: f32,
    step_offset: f32,
    bob_phase: f32,
    bob: Vector2,
    bob_pitch: f32,
    #[init(val = Names::new())]
    names: Names,
}

impl GSSimFpsView {
    /// Steps the walk cycle by the distance travelled; in the air it settles.
    fn step_bob(&mut self, view: &Gd<Object>, f: &[f64], delta: f32) {
        let k = &self.names;
        let amount = field::<f64>(view, &k.bob_amount).unwrap_or(0.0) as f32;
        if amount <= 0.0 {
            self.bob = Vector2::ZERO;
            self.bob_pitch = 0.0;
            return;
        }
        if f[MODE] != 0.0 {
            let settle = 1.0 - (-BOB_SETTLE * delta).exp();
            self.bob = self.bob.lerp(Vector2::ZERO, settle);
            self.bob_pitch += (0.0 - self.bob_pitch) * settle;
            return;
        }
        let cycles = field::<f64>(view, &k.bob_cycles_per_metre).unwrap_or(0.0) as f32;
        let sway = field::<f64>(view, &k.bob_sway).unwrap_or(0.0) as f32;
        let speed = (f[VELOCITY] as f32).hypot(f[VELOCITY + 2] as f32);
        self.bob_phase = (self.bob_phase + speed * delta * cycles * TAU).rem_euclid(TAU);
        // Two footfalls a stride, one sway.
        self.bob = Vector2::new(
            self.bob_phase.sin() * amount * sway,
            -(self.bob_phase * 2.0).sin().abs() * amount,
        );
        self.bob_pitch = self.bob_phase.sin() * amount * 8.0;
    }
}

#[godot_api]
impl GSSimFpsView {
    /// The nodes [method apply] writes; [param head] may be null, and the camera then carries the eye height.
    #[func]
    fn bind_nodes(
        &mut self,
        body: Option<Gd<Node3D>>,
        head: Option<Gd<Node3D>>,
        camera: Option<Gd<Camera3D>>,
    ) {
        crate::calls::hit("GSSimFpsView.bind_nodes");
        self.body = body;
        self.head = head;
        self.camera = camera;
    }

    /// Draws [param state] (interpolated) on the bound nodes, as [param view] is tuned.
    #[func]
    fn apply(&mut self, view: Gd<Object>, motor: Gd<Object>, state: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFpsView.apply");
        let Some(block) = field::<PackedFloat64Array>(&state, &self.names._f) else {
            return;
        };
        let f = block.as_slice();
        let Some(mut camera) = self.camera.clone() else {
            return;
        };
        if f.len() < BLOCK {
            return;
        }
        let dt = delta as f32;
        // Yaw only (pitching would tilt the collider), in world space because the controller writes global_position.
        if let Some(body) = &mut self.body {
            let yaw = (f[YAW] as f32).to_radians();
            body.set_global_basis(Basis::from_axis_angle(Vector3::UP, yaw));
        }
        if let Some(eye) = crate::script_answers::eye(&motor, &state) {
            let target = eye.y - vec3(f, POSITION).y;
            if self.eye_height <= 0.0 {
                self.eye_height = target;
            }
            let response = field::<f64>(&view, &self.names.eye_response).unwrap_or(0.0) as f32;
            self.eye_height += (target - self.eye_height) * (1.0 - (-response * dt).exp());
        }
        let smooth = field(&view, &self.names.smooth_step_up).unwrap_or(false);
        let over = field::<f64>(&view, &self.names.step_smooth_time).unwrap_or(0.0) as f32;
        self.step_offset = if smooth && over > 0.0 {
            (self.step_offset - dt / over).max(0.0)
        } else {
            0.0
        };
        self.motion.bind_mut().ease(&view, f, delta);
        self.step_bob(&view, f, dt);

        let k = &self.names;
        let offset: Vector3 = field(&view, &k.external_offset).unwrap_or_default();
        let angles: Vector3 = field(&view, &k.external_angles).unwrap_or_default();
        let moved = self.motion.bind();
        let height = self.eye_height - self.step_offset + moved.motion.dip + self.bob.y + offset.y;
        if let Some(head) = &mut self.head {
            head.set_position(Vector3::new(offset.x + self.bob.x, height, offset.z));
        } else {
            camera.set_position(Vector3::new(self.bob.x, height, 0.0));
        }
        let pitch = field::<f64>(&state, &k.pitch).unwrap_or(0.0) as f32;
        let nod = moved.motion.pitch(&moved.tuning) + self.bob_pitch;
        let lean = moved.motion.roll(moved.tuning.roll_limit);
        camera.set_rotation(Vector3::new(
            (pitch + nod + angles.x).to_radians(),
            angles.y.to_radians(),
            (lean + angles.z).to_radians(),
        ));
        let base = field::<f64>(&view, &k.base_fov).unwrap_or(0.0) as f32;
        let scale = field::<f64>(&view, &k.external_fov_scale).unwrap_or(1.0);
        let scale = if scale.is_finite() {
            scale.clamp(0.01, 1.0) as f32
        } else {
            1.0
        };
        camera.set_fov((base + moved.motion.fov) * scale);
    }

    /// Kicks the eye down for a touchdown at [param impact] metres a second.
    #[func]
    fn note_landing(&mut self, view: Gd<Object>, impact: f64) {
        crate::calls::hit("GSSimFpsView.note_landing");
        self.motion.bind_mut().note_landing(view, impact);
    }

    /// Holds the eye back by a step up of [param height] metres, paid back by [method apply].
    #[func]
    pub(crate) fn note_step_up(&mut self, height: f64) {
        crate::calls::hit("GSSimFpsView.note_step_up");
        self.step_offset = (self.step_offset + height as f32).min(1.0);
    }

    /// Drops all smoothing.
    #[func]
    fn snap(&mut self) {
        crate::calls::hit("GSSimFpsView.snap");
        self.eye_height = 0.0;
        self.step_offset = 0.0;
        self.bob_phase = 0.0;
        self.bob = Vector2::ZERO;
        self.bob_pitch = 0.0;
        self.motion.bind_mut().motion = Default::default();
    }

    /// The eased cues, for a test or a HUD.
    #[func]
    fn cues(&self) -> Gd<GSSimFpsViewMotion> {
        crate::calls::hit("GSSimFpsView.cues");
        self.motion.clone()
    }

    /// The eye height, step offset and vertical bob as last drawn, in metres.
    #[func]
    fn heights(&self) -> Vector3 {
        crate::calls::hit("GSSimFpsView.heights");
        Vector3::new(self.eye_height, self.step_offset, self.bob.y)
    }
}
