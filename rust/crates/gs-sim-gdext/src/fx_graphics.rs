//! `GSSimFxGraphics`: the frame of gs-fx's `GSFxGraphics`. The script hears of a new camera, and of a prop distance
//! that dynamic resolution changed.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

mod quality;
use godot::classes::display_server::VSyncMode;
use godot::classes::{Camera3D, DisplayServer, Engine, Viewport};
use godot::prelude::*;
pub(crate) use quality::queue;

/// `GSFxGraphics.DYN_PERIOD`.
const DYN_PERIOD: f64 = 0.5;
/// How far one step moves the 3D resolution.
const DYN_STEP: f64 = 0.05;
/// `GSFxGraphics.DYN_FLOOR`.
const DYN_FLOOR: f64 = 0.5;
/// The smallest share of the prop distance, and one step of it.
const SHARE_FLOOR: f64 = 0.4;
const SHARE_STEP: f64 = 0.1;

/// The viewport the node's settings are for.
fn viewport_of(node: &Gd<Node>) -> Option<Gd<Viewport>> {
    match node.get("viewport").try_to::<Gd<Viewport>>() {
        Ok(own) => Some(own),
        Err(_) => node.get_viewport(),
    }
}

fn setting(node: &Gd<Node>, key: &str) -> f64 {
    node.get("values")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|v| v.get(&StringName::from(key).to_variant()))
        .map_or(0.0, |v| {
            v.try_to::<f64>()
                .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
                .unwrap_or(0.0)
        })
}

/// The frame rate dynamic resolution aims at: the setting, never above the frame cap or, with V-Sync, the screen.
fn dynamic_target(node: &Gd<Node>) -> f64 {
    let mut target = setting(node, "target_fps");
    let cap = Engine::singleton().get_max_fps();
    if cap > 0 {
        target = target.min(f64::from(cap));
    }
    let display = DisplayServer::singleton();
    if display.get_name() != "headless" && display.window_get_vsync_mode() != VSyncMode::DISABLED {
        let hz = f64::from(display.screen_get_refresh_rate());
        if hz > 0.0 {
            target = target.min(hz);
        }
    }
    target.max(1.0)
}

/// One dynamic resolution step: under 92% of the target lowers the 3D resolution (and, once at the floor, the prop
/// distance); over 110% gives the prop distance back, then the resolution, never above the render scale.
fn step(mut node: Gd<Node>, fps: f64) {
    let top = setting(&node, "render_scale").clamp(DYN_FLOOR, 2.0);
    let target = dynamic_target(&node);
    let scale: f64 = node.get("dyn_scale").try_to_relaxed().unwrap_or(1.0);
    let share: f64 = node.get("dyn_prop_share").try_to_relaxed().unwrap_or(1.0);
    let (mut next, mut reach) = (scale, share);
    if fps < target * 0.92 {
        if scale * top > DYN_FLOOR + 0.001 {
            next = (scale - DYN_STEP).max(DYN_FLOOR / top);
        } else if share > SHARE_FLOOR {
            reach = (share - SHARE_STEP).max(SHARE_FLOOR);
        }
    } else if fps > target * 1.1 {
        if share < 1.0 {
            reach = (share + SHARE_STEP).min(1.0);
        } else if scale < 1.0 {
            next = (scale + DYN_STEP).min(1.0);
        }
    }
    if next != scale {
        node.set("dyn_scale", &next.to_variant());
    }
    if reach != share {
        node.set("dyn_prop_share", &reach.to_variant());
        quality::refresh(&mut node);
    }
    if let Some(mut viewport) = viewport_of(&node) {
        viewport.set_scaling_3d_scale((top * next) as f32);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxGraphics {
    clock: f64,
}

#[godot_api]
impl GSSimFxGraphics {
    /// `GSFxGraphics._process`.
    #[func(gd_self)]
    fn frame(mut this: Gd<Self>, mut node: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimFxGraphics.frame");
        let Some(viewport) = viewport_of(&node) else {
            return;
        };
        let camera = viewport.get_camera_3d().map(|c| c.instance_id());
        let held = node.get("_camera").try_to::<Gd<Camera3D>>().ok();
        if camera != held.map(|c| c.instance_id()) {
            quality::camera(&mut node, &viewport);
        }
        let on = node
            .get("values")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|v| v.get(&StringName::from("dynamic_resolution").to_variant()))
            .is_some_and(|v| v.booleanize());
        if !on {
            return;
        }
        let clock = this.bind().clock + delta;
        let due = clock >= DYN_PERIOD;
        this.bind_mut().clock = if due { 0.0 } else { clock };
        if due {
            let fps = Engine::singleton().get_frames_per_second();
            step(node, fps);
        }
    }

    /// One dynamic resolution step of [param node], a GSFxGraphics, for a measured [param fps].
    #[func]
    fn step_dynamic(&self, node: Gd<Node>, fps: f64) {
        crate::calls::hit("GSSimFxGraphics.step_dynamic");
        step(node, fps);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFxGraphicsNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimFxGraphicsNode {}
#[godot_api]
impl INode for GSSimFxGraphicsNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if let Ok(frame) = node.get("_frame").try_to::<Gd<GSSimFxGraphics>>() {
            GSSimFxGraphics::frame(frame, node, delta);
        }
    }
}
