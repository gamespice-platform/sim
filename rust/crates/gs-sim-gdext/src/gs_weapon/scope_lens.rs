//! `GSWeaponScopeOverlay`'s frame: the lens viewport and its camera follow the player's camera, and the overlay is
//! redrawn while it is up. The drawing itself (and its reticle hooks) stays the script's.

use godot::classes::sub_viewport::UpdateMode;
use godot::classes::viewport::Msaa;
use godot::classes::{Camera3D, Control, DisplayServer, SubViewport};
use godot::prelude::*;

fn f(of: &Gd<Control>, name: &str) -> f64 {
    let v = of.get(name);
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to::<i64>().unwrap_or(0) as f64)
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimScopeLens {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimScopeLens {
    /// The lens alone, for a caller that steps it by hand.
    #[func]
    fn sync(&self, mut overlay: Gd<Control>) {
        sync(&mut overlay);
    }

    #[func]
    fn frame(&self, mut overlay: Gd<Control>) {
        crate::calls::hit("GSSimScopeLens.frame");
        sync(&mut overlay);
        if f(&overlay, "fraction") > 0.0 {
            overlay.queue_redraw();
        }
    }
}

fn sync(overlay: &mut Gd<Control>) {
    let source = overlay
        .get("_source")
        .try_to::<Gd<Camera3D>>()
        .ok()
        .filter(|c| c.is_instance_valid());
    let port = overlay.get("_port").try_to::<Gd<SubViewport>>().ok();
    let active = f(overlay, "mode") as i64 == 1
        && f(overlay, "fraction") > 0.0
        && f(overlay, "clear") < 1.0
        && DisplayServer::singleton().get_name() != GString::from("headless");
    let Some(source) = source.filter(|_| active) else {
        if let Some(mut port) = port
            && port.get_update_mode() != UpdateMode::DISABLED
        {
            port.set_update_mode(UpdateMode::DISABLED);
        }
        return;
    };
    let (mut port, mut cam) = match (port, overlay.get("_cam").try_to::<Gd<Camera3D>>().ok()) {
        (Some(port), Some(cam)) => (port, cam),
        _ => {
            let mut port = SubViewport::new_alloc();
            port.set_name("Lens");
            port.set_msaa_3d(Msaa::DISABLED);
            port.set_transparent_background(false);
            port.set_handle_input_locally(false);
            port.set_as_audio_listener_3d(false);
            let mut cam = Camera3D::new_alloc();
            cam.set_name("LensCamera");
            port.add_child(&cam);
            overlay.add_child(&port);
            overlay.set("_port", &port.to_variant());
            overlay.set("_cam", &cam.to_variant());
            (port, cam)
        }
    };
    let size = overlay.get_size();
    // A full-size lens has the full aim's picture from the first frame instead of a new target as the scope rises.
    let raised = if overlay.get("lens_full_size").booleanize() {
        1.0
    } else {
        f(overlay, "fraction")
    };
    let side = (f64::from(size.x.min(size.y)) * f(overlay, "lens_circle") * raised) as i64;
    let side = side.clamp(64, (f(overlay, "lens_pixels") as i64).max(64)) as i32;
    let want = Vector2i::new(side, side);
    let resized = port.get_size() != want;
    if resized {
        port.set_size(want);
    }
    if !overlay.get("lens_shadows").booleanize() && port.get_positional_shadow_atlas_size() != 0 {
        port.set_positional_shadow_atlas_size(0);
    }
    if let Some(world) = source.get_world_3d() {
        port.set_world_3d(&world);
    }
    port.set_update_mode(UpdateMode::ALWAYS);
    cam.set("environment", &source.get("environment"));
    cam.set("attributes", &source.get("attributes"));
    cam.set_cull_mask(source.get_cull_mask() & !(f(overlay, "_hide_mask") as u32));
    cam.set_near(source.get_near());
    cam.set_far(source.get_far());
    cam.set_fov(source.get_fov() * f(overlay, "lens_zoom") as f32);
    cam.set_global_transform(source.get_global_transform());
    cam.set_current(true);
    // An overlay that holds the picture back until the target has been drawn is told when a new one was allocated.
    if overlay.has_method("_lens_now") && (resized || f(overlay, "_lens_armed") < 0.0) {
        let now = overlay.call("_lens_now", &[]);
        overlay.set("_lens_armed", &now);
    }
}
