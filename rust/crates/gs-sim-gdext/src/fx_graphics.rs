//! `GSSimFxGraphics`: the frame of gs-fx's `GSFxGraphics`. The script hears of a new camera, and of a dynamic resolution
//! step when that is on.

use godot::classes::{Engine, Viewport};
use godot::prelude::*;

/// `GSFxGraphics.DYN_PERIOD`.
const DYN_PERIOD: f64 = 0.5;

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
        let viewport = match node.get("viewport").try_to::<Gd<Viewport>>() {
            Ok(own) => Some(own),
            Err(_) => node.get_viewport(),
        };
        let Some(viewport) = viewport else {
            return;
        };
        let camera = viewport.get_camera_3d().map(|c| c.instance_id());
        let held = node.get("_camera").try_to::<Gd<Camera3D>>().ok();
        if camera != held.map(|c| c.instance_id()) {
            node.call("_apply_camera", &[viewport.to_variant()]);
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
            node.call("step_dynamic", &[fps.to_variant()]);
        }
    }
}
