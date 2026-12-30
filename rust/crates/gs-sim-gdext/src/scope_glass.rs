//! `GSSimScopeGlass`: the live lens in a scope's ocular (fc-weapons' `aw_scope_glass.gd`), a frame at a time: whether it
//! is seen, the size of its picture, when it renders and where its camera looks.

use godot::builtin::AnyArray;
use godot::classes::sub_viewport::UpdateMode;
use godot::classes::{Camera3D, Engine, Node3D, SubViewport};
use godot::prelude::*;

use crate::game_frame::float;

/// Frames the glass stays after it is no longer seen: the HUD follows a frame late and its picture needs one more.
const HANDOFF_FRAMES: i64 = 2;
/// The picture's side: the most, the least, and what it is rounded up to.
const RESOLUTION: i64 = 384;
const MIN_RESOLUTION: i64 = 128;
const RESOLUTION_STEP: f64 = 64.0;

/// The scripts' dials: the aim the lens is live from, and a test's frame number (below 0: the engine's).
#[derive(Clone, Copy)]
pub(crate) struct Dials {
    pub(crate) live_from: f64,
    pub(crate) test_frame: i64,
}

impl Dials {
    fn frame(self) -> i64 {
        if self.test_frame >= 0 {
            self.test_frame
        } else {
            i64::from(Engine::singleton().get_frames_drawn())
        }
    }
}

fn meta_num(node: &Gd<Node3D>, name: &str, default: f64) -> f64 {
    if node.has_meta(name) {
        float(&node.get_meta(name))
    } else {
        default
    }
}

/// Whether the glass is seen, kept up a little longer than `drawn` and `surround` say.
pub(crate) fn shown_through(
    root: &mut Gd<Node3D>,
    drawn: bool,
    body: bool,
    surround: f64,
    dials: Dials,
) -> bool {
    if !drawn {
        return false;
    }
    let frame = dials.frame();
    if !(body && surround >= 1.0) {
        root.set_meta("lens_seen", &frame.to_variant());
        return true;
    }
    root.has_meta("lens_seen")
        && frame - meta_num(root, "lens_seen", 0.0) as i64 <= HANDOFF_FRAMES
}

pub(crate) fn side_for(pixels: f64) -> i64 {
    let side = (pixels.max(1.0) / RESOLUTION_STEP).ceil() * RESOLUTION_STEP;
    (side as i64).clamp(MIN_RESOLUTION, RESOLUTION)
}

/// How many pixels wide the lens is on the camera's screen.
fn lens_pixels(root: &Gd<Node3D>, main: &Gd<Camera3D>) -> f64 {
    let eye = main.get_global_transform().affine_inverse();
    let depth = -f64::from((eye * root.get_global_position()).z);
    if depth <= 0.001 {
        return RESOLUTION as f64;
    }
    let grown = f64::from(root.get_global_transform().basis.get_scale().x);
    let radius = meta_num(root, "radius", 0.0) * grown;
    let Some(screen) = main.get_viewport() else {
        return RESOLUTION as f64;
    };
    let height = f64::from(screen.get_visible_rect().size.y);
    radius / (depth * (f64::from(main.get_fov()).to_radians() * 0.5).tan()) * height
}

/// Sizes the port to what the last full aim needed and marks the frame; true when it did. Only at the hip or with no
/// picture yet: a new size is an undrawn target.
fn size_port(
    root: &mut Gd<Node3D>,
    port: &mut Gd<SubViewport>,
    main: &Gd<Camera3D>,
    aim: f64,
    live: bool,
    frame: i64,
) -> bool {
    if aim >= 0.999 {
        let side = side_for(lens_pixels(root, main));
        root.set_meta("lens_full_side", &side.to_variant());
    }
    let side = meta_num(root, "lens_full_side", RESOLUTION as f64) as i32;
    if root.has_meta("lens_armed") && (live || port.get_size().x == side) {
        return false;
    }
    port.set_size(Vector2i::new(side, side));
    root.set_meta("lens_armed", &frame.to_variant());
    true
}

/// Shows the disc in place of the baked lens, or the other way round.
fn show_picture(root: &Gd<Node3D>, ready: bool) {
    if let Some(mut disc) = root.try_get_node_as::<Node3D>("Disc") {
        disc.set_visible(ready);
    }
    if !root.has_meta("baked") {
        return;
    }
    let Ok(baked) = root.get_meta("baked").try_to::<AnyArray>() else {
        return;
    };
    for part in baked.iter_shared() {
        let part = part.try_to::<Option<Gd<Object>>>().ok().flatten();
        let live = part.filter(|p| p.is_instance_valid());
        if let Some(mut part) = live.and_then(|p| p.try_cast::<Node3D>().ok()) {
            part.set_visible(!ready);
        }
    }
}

/// One frame of the lens. Returns its camera when that still needs the scene's environment, which the script makes once.
pub(crate) fn update(
    root: &mut Gd<Node3D>,
    main: Option<Gd<Camera3D>>,
    fov_scale: f64,
    shown: bool,
    aim: f64,
    dials: Dials,
) -> Option<Gd<Camera3D>> {
    root.set_visible(shown);
    let mut port = root.try_get_node_as::<SubViewport>("Port")?;
    let main = main.filter(|m| shown && m.is_current() && root.is_visible_in_tree());
    let live = main.is_some() && aim >= dials.live_from;
    let frame = dials.frame();
    let sized = match &main {
        Some(main) => size_port(root, &mut port, main, aim, live, frame),
        None => false,
    };
    show_picture(
        root,
        live && frame > meta_num(root, "lens_armed", 0.0) as i64,
    );
    let draws = live || sized;
    port.set_update_mode(if draws {
        UpdateMode::ONCE
    } else {
        UpdateMode::DISABLED
    });
    let main = main.filter(|_| draws)?;
    let mut camera = port.try_get_node_as::<Camera3D>("Lens")?;
    // The camera looks down the tube from the ocular: the disc's own transform without its scale.
    let at = root.get_global_transform();
    camera.set_global_transform(Transform3D::new(at.basis.orthonormalized(), at.origin));
    let by = if fov_scale > 0.0 { fov_scale } else { 1.0 };
    let half = (f64::from(main.get_fov()).to_radians() * 0.5).tan() * by;
    let fov = (2.0 * half.atan()).to_degrees().clamp(1.0, 120.0);
    camera.set_fov(fov as f32);
    if camera.get_environment().is_some() {
        return None;
    }
    let world = main.get_world_3d().and_then(|w| w.get_environment());
    (main.get_environment().is_some() || world.is_some()).then_some(camera)
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimScopeGlass {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimScopeGlass {
    /// `aw_scope_glass.gd`'s `update`; the returned camera, if any, still needs an environment.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn update(
        mut root: Gd<Node3D>,
        main: Option<Gd<Camera3D>>,
        fov_scale: f64,
        shown: bool,
        aim: f64,
        live_from: f64,
        test_frame: i64,
    ) -> Option<Gd<Camera3D>> {
        crate::calls::hit("GSSimScopeGlass.update");
        let dials = Dials {
            live_from,
            test_frame,
        };
        update(&mut root, main, fov_scale, shown, aim, dials)
    }

    /// `aw_scope_glass.gd`'s `shown_through`.
    #[func]
    fn shown_through(
        mut root: Gd<Node3D>,
        drawn: bool,
        body: bool,
        surround: f64,
        test_frame: i64,
    ) -> bool {
        crate::calls::hit("GSSimScopeGlass.shown_through");
        let dials = Dials {
            live_from: 0.0,
            test_frame,
        };
        shown_through(&mut root, drawn, body, surround, dials)
    }

    /// The picture's side for a lens this many pixels wide on screen.
    #[func]
    fn side_for(pixels: f64) -> i64 {
        crate::calls::hit("GSSimScopeGlass.side_for");
        side_for(pixels)
    }
}
