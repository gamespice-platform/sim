//! `GSWeaponScopeOverlay`'s frame: the lens viewport and its camera follow the player's camera, and the overlay is
//! redrawn while it is up. The view and the draw pass share the ocular projection.

use godot::builtin::math::ApproxEq;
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
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or(0) as f64)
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

    #[func]
    pub(crate) fn follow_arena(overlay: Gd<Control>, view: Gd<Object>) {
        arena(overlay, view)
    }

    /// Takes the scope's look from [param view] for this frame. A weapon with its scope down, or none, costs three reads.
    #[func(gd_self)]
    fn follow(_this: Gd<Self>, overlay: Gd<Control>, view: Gd<Object>) {
        crate::calls::hit("GSSimScopeLens.follow");
        follow(overlay.upcast(), view);
    }
}

struct Readings {
    style: Variant,
    shown: Variant,
    clear: Variant,
    scale: Variant,
    zoom: Variant,
    points: Option<[Vector3; 2]>,
    offset: Vector2,
}

pub(super) fn ocular_points(mut view: Gd<Object>) -> Option<[Vector3; 2]> {
    #[cfg(all(feature = "world_hold", feature = "net_history"))]
    if let Some(row) = crate::view_frame::scope(&view, true) {
        return row.points;
    }
    let row = crate::any_dict::element(&view.call("scope_ocular_points", &[]));
    Some([row.get("centre")?.to(), row.get("edge")?.to()])
}

fn read(view: &mut Gd<Object>, arena: bool) -> Readings {
    if let Some((style, shown, clear, scale, zoom)) = super::zee::aim::scope(view) {
        return Readings {
            style,
            shown: shown.to_variant(),
            clear: clear.to_variant(),
            scale: scale.to_variant(),
            zoom: zoom.to_variant(),
            points: None,
            offset: Vector2::ZERO,
        };
    }
    #[cfg(all(feature = "world_hold", feature = "net_history"))]
    if let Some(scope) = crate::view_frame::scope(view, arena) {
        return Readings {
            style: scope.style,
            shown: scope.shown.to_variant(),
            clear: scope.clear.to_variant(),
            scale: scope.scale.to_variant(),
            zoom: scope.zoom.to_variant(),
            points: scope.points,
            offset: scope.offset,
        };
    }
    let style = view.call("scope_style", &[]);
    let shown = view.call("scope_fraction", &[]);
    let clear = if view.has_method("scope_clear") {
        view.call("scope_clear", &[])
    } else {
        0.0.to_variant()
    };
    let scale = view.call("scope_lens_scale", &[]);
    let zoom = view.call("aim_fov_scale", &[]);
    let points = if arena && view.has_method("scope_ocular_points") {
        let row = crate::any_dict::element(&view.call("scope_ocular_points", &[]));
        row.get("centre")
            .zip(row.get("edge"))
            .map(|(centre, edge)| [centre.to(), edge.to()])
    } else {
        None
    };
    let offset = if arena && points.is_none() && view.has_method("scope_offset") {
        view.call("scope_offset", &[]).to()
    } else {
        Vector2::ZERO
    };
    Readings {
        style,
        shown,
        clear,
        scale,
        zoom,
        points,
        offset,
    }
}

pub(crate) fn follow(mut overlay: Gd<Object>, mut view: Gd<Object>) {
    let row = read(&mut view, false);
    apply(&mut overlay, &view, &row)
}

fn apply(overlay: &mut Gd<Object>, view: &Gd<Object>, row: &Readings) {
    let style = &row.style;
    let shown = &row.shown;
    let id = view.instance_id().to_i64().to_variant();
    let every_frame = overlay.get("_style_every_frame").booleanize();
    // An older view model has no `scope_mode`: the overlay's own stands.
    let mode = view.get("scope_mode");
    if !mode.is_nil() {
        overlay.set("mode", &mode);
    }
    if float(shown) <= 0.0
        && num(overlay, "fraction") <= 0.0
        && !every_frame
        && overlay.get("_rest_view") == id
        && is_same(style, &overlay.get("_rest_style"))
    {
        return;
    }
    overlay.set("_rest_view", &id);
    overlay.set("_rest_style", style);
    overlay.set("fraction", shown);
    overlay.set("lens_scale", &row.scale);
    overlay.set("clear", &row.clear);
    overlay.set("lens_zoom", &row.zoom);
    let hash = i64::from(style.hash_u32()).to_variant();
    if hash == overlay.get("_style_hash") && !every_frame {
        return;
    }
    overlay.set("_style_hash", &hash);
    let mut followed = false;
    for (key, value) in crate::any_dict::element(style).iter_shared() {
        if key.get_type() != VariantType::STRING {
            continue;
        }
        let name = key.to_string();
        overlay.set(name.as_str(), &value);
        followed |= FOLLOWED.contains(&name.as_str());
    }
    overlay.set("_style_every_frame", &followed.to_variant());
}

fn arena(mut overlay: Gd<Control>, mut view: Gd<Object>) {
    let row = read(&mut view, true);
    let id = view.instance_id().to_i64().to_variant();
    let style = crate::any_dict::element(&row.style);
    if overlay.get("_down_view") == id
        && is_same(&row.style, &overlay.get("_down_style"))
        && !style.contains_key("mode")
        && f(&overlay, "fraction") <= 0.0
        && float(&row.shown) <= 0.0
    {
        let mode = view.get("scope_mode");
        if !mode.is_nil() {
            overlay.set("mode", &mode)
        }
        return;
    }
    overlay.set("_down_view", &id);
    overlay.set("_down_style", &row.style);
    let hash = i64::from(row.style.hash_u32()).to_variant();
    if overlay.get("_own_style_hash") != hash {
        overlay.set("_own_style_hash", &hash);
        let mut own = overlay.get("_own_style").to::<VarDictionary>();
        for key in style.keys_array().iter_shared() {
            if let Ok(name) = key.try_to_relaxed::<GString>()
                && !own.contains_key(&key)
            {
                let value = overlay.get(&StringName::from(&name));
                if !value.is_nil() {
                    own.set(&key, &value)
                }
            }
        }
        for (key, value) in own.iter_shared() {
            overlay.set(&StringName::from(&key.stringify()), &value);
        }
    }
    apply(&mut overlay.clone().upcast(), &view, &row);
    overlay.set(
        "_body_view",
        &row.points.as_ref().map(|_| view.clone()).to_variant(),
    );
    let clear = overlay.get("clear");
    overlay.set("_shade_clear", &clear);
    if row.points.is_some() {
        overlay.set("clear", &0.0f64.to_variant())
    }
    let size = overlay.get_size();
    let fraction = f(&overlay, "fraction");
    if let Ok(camera) = overlay.get("_source").try_to::<Gd<Camera3D>>()
        && size.y > 0.0
    {
        let share = f64::from(size.x.min(size.y) / size.y)
            * f(&overlay, "lens_circle")
            * f(&overlay, "lens_scale");
        let share = if fraction > 0.0 {
            row.points
                .and_then(|points| radius(&camera, &overlay, points))
                .map_or(share, |r| 2.0 * r / f64::from(size.y))
        } else {
            share
        };
        let fov = f64::from(camera.get_fov());
        let zoom = if fov <= 0.0 || fov >= 179.0 {
            float(&row.zoom)
        } else {
            let half = (fov.to_radians() * 0.5).tan() * float(&row.zoom) * share;
            (2.0 * half.atan()).to_degrees() / fov
        };
        overlay.set("lens_zoom", &zoom.to_variant())
    }
    if row.points.is_some() && fraction > 0.0 {
        overlay.queue_redraw()
    }
    let old = overlay.get("motion").to::<Vector2>();
    if !row.offset.approx_eq(&old) {
        overlay.set("motion", &row.offset.to_variant());
        overlay.queue_redraw()
    }
}

fn radius(camera: &Gd<Camera3D>, overlay: &Gd<Control>, points: [Vector3; 2]) -> Option<f64> {
    if !camera.is_inside_tree() || camera.is_position_behind(points[0]) {
        return None;
    }
    let viewport = camera.get_viewport()?.get_visible_rect().size;
    let size = overlay.get_size();
    let at = |point: Vector3| {
        let xy = camera.unproject_position(point);
        if viewport.x <= 0.0 || viewport.y <= 0.0 {
            xy
        } else {
            xy / viewport * size
        }
    };
    let pixels = f64::from(at(points[0]).distance_to(at(points[1])))
        .max(f64::from(size.y) * f(overlay, "body_min_radius"));
    (pixels > 0.5).then_some(pixels)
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
        if !overlay.get("_lens_armed").is_nil() && f(overlay, "_lens_armed") >= 0. {
            overlay.set("_lens_armed", &(-1i64).to_variant());
        }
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
    if !overlay.get("_lens_armed").is_nil() && (resized || f(overlay, "_lens_armed") < 0.0) {
        let now = if overlay.has_method("_lens_now") {
            overlay.call("_lens_now", &[])
        } else {
            super::scope_draw::frame(overlay).to_variant()
        };
        overlay.set("_lens_armed", &now);
    }
}
