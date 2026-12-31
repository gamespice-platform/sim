//! `GSWeaponScopeOverlay`'s frame: the lens viewport and its camera follow the player's camera, and the overlay is
//! redrawn while it is up. The drawing itself (and its reticle hooks) stays the script's.

use godot::classes::sub_viewport::UpdateMode;
use godot::classes::viewport::Msaa;
use godot::classes::{Camera3D, Control, DisplayServer, SubViewport};
use godot::global::is_same;
use godot::prelude::*;

use crate::game_frame::{float, num};

/// What `follow` sets every frame: a style that names one of these is applied every frame, not only when it changed.
const FOLLOWED: [&str; 5] = ["fraction", "lens_scale", "mode", "clear", "lens_zoom"];

fn f(of: &Gd<Control>, name: &str) -> f64 {
    let v = of.get(name);
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to::<i64>().unwrap_or(0) as f64)
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimScopeLens {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimScopeLens {
    /// The lens alone, for a caller that steps it by hand.
    #[func]
    fn sync(&self, mut overlay: Gd<Control>) {
        sync(&mut overlay);
    }

    #[func]
    pub(crate) fn frame(&self, mut overlay: Gd<Control>) {
        crate::calls::hit("GSSimScopeLens.frame");
        sync(&mut overlay);
        if f(&overlay, "fraction") > 0.0 {
            overlay.queue_redraw();
        }
    }

    /// Takes the scope's look from [param view] for this frame. A weapon with its scope down, or none, costs three reads.
    #[func(gd_self)]
    fn follow(_this: Gd<Self>, overlay: Gd<Control>, view: Gd<Object>) {
        crate::calls::hit("GSSimScopeLens.follow");
        follow(overlay.upcast(), view);
    }
}

fn follow(mut overlay: Gd<Object>, mut view: Gd<Object>) {
    let shown = view.call("scope_fraction", &[]);
    let style = view.call("scope_style", &[]);
    let id = view.instance_id().to_i64().to_variant();
    let every_frame = overlay.get("_style_every_frame").booleanize();
    // An older view model has no `scope_mode`: the overlay's own stands.
    let mode = view.get("scope_mode");
    if !mode.is_nil() {
        overlay.set("mode", &mode);
    }
    if float(&shown) <= 0.0
        && num(&overlay, "fraction") <= 0.0
        && !every_frame
        && overlay.get("_rest_view") == id
        && is_same(&style, &overlay.get("_rest_style"))
    {
        return;
    }
    overlay.set("_rest_view", &id);
    overlay.set("_rest_style", &style);
    overlay.set("fraction", &shown);
    overlay.set("lens_scale", &view.call("scope_lens_scale", &[]));
    let clear = if view.has_method("scope_clear") {
        view.call("scope_clear", &[])
    } else {
        0.0.to_variant()
    };
    overlay.set("clear", &clear);
    overlay.set("lens_zoom", &view.call("aim_fov_scale", &[]));
    let hash = i64::from(style.hash_u32()).to_variant();
    if hash == overlay.get("_style_hash") && !every_frame {
        return;
    }
    overlay.set("_style_hash", &hash);
    let mut followed = false;
    for (key, value) in crate::any_dict::element(&style).iter_shared() {
        if key.get_type() != VariantType::STRING {
            continue;
        }
        let name = key.to_string();
        overlay.set(name.as_str(), &value);
        followed |= FOLLOWED.contains(&name.as_str());
    }
    overlay.set("_style_every_frame", &followed.to_variant());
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
        && DisplayServer::singleton().get_name() != "headless";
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
