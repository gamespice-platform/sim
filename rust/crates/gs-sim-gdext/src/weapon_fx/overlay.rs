//! `GSSimViewOverlay`: the second pass of a first-person view model, drawn in a viewport of its own so that no wall can
//! hide the gun. The pack's script makes the nodes; following the screen's camera, sizing and stopping the pass is here.

use godot::classes::sub_viewport::UpdateMode;
use godot::classes::{Camera3D, CanvasLayer, Engine, Environment, SubViewport, Time, Viewport};
use godot::prelude::*;
use std::cell::RefCell;

/// What `update` reports.
const OFF: i64 = 0;
const LIVE: i64 = 1;
const WANTS_ROOM: i64 = 2;
const GAVE_BACK: i64 = 3;

/// A SubViewport is never smaller than this (a 1x1 request becomes 2x2): at or under it the pass holds no real target.
const MIN_SIDE: i32 = 2;

/// One per view model with a pass.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewOverlay {
    /// The drawn-frame count the pass went live, or changed size, on.
    #[var]
    #[init(val = -1)]
    fresh_from: i64,
    /// When the pass went off, in milliseconds, or -1.
    #[var(no_set)]
    #[init(val = -1)]
    idle_since: i64,
    /// True: growing to full size needs `grant` first, so the pack can cap how many passes are.
    #[var]
    limited: bool,
    /// True: the world's environment stands in for a camera without one, and SSIL is stripped too.
    #[var]
    from_world: bool,
    granted: bool,
    was_live: bool,
    fresh_size: Vector2i,
    canvas: Option<Gd<CanvasLayer>>,
    port: Option<Gd<SubViewport>>,
    camera: Option<Gd<Camera3D>>,
    source: Option<Gd<Camera3D>>,
    env_source: Option<Gd<Environment>>,
    env_copy: Option<Gd<Environment>>,
}

fn set_mode(port: &mut Gd<SubViewport>, mode: UpdateMode) {
    // The setter calls the rendering server every time.
    if port.get_update_mode() != mode {
        port.set_update_mode(mode);
    }
}

fn picture_share(screen: &Gd<Viewport>) -> f64 {
    f64::from(screen.get_scaling_3d_scale()).clamp(0.25, 1.0)
}

/// The pass's size in pixels for that screen.
fn picture_size(screen: &Gd<Viewport>, scale: f64, to_picture: bool) -> Vector2i {
    let mut factor = scale.clamp(0.25, 1.0);
    if to_picture {
        factor *= picture_share(screen);
    }
    let full = screen.get_visible_rect().size;
    if factor >= 1.0 {
        return Vector2i::new(full.x as i32, full.y as i32);
    }
    let factor = factor as f32;
    Vector2i::new(
        (full.x * factor).round() as i32,
        (full.y * factor).round() as i32,
    )
}

/// Samples the gun's textures as the screen does. A 3D scale under 1 biases the screen's mips by log2 of it; a pass drawn
/// that small itself is told.
fn follow_sharpness(port: &mut Gd<SubViewport>, screen: &Gd<Viewport>, to_picture: bool) {
    let msaa = screen.get_msaa_3d();
    if port.get_msaa_3d() != msaa {
        port.set_msaa_3d(msaa);
    }
    let mut bias = f64::from(screen.get_texture_mipmap_bias());
    if to_picture && screen.get_scaling_3d_scale() < 1.0 {
        bias += picture_share(screen).log2();
    }
    if (f64::from(port.get_texture_mipmap_bias()) - bias).abs() > 1e-5 {
        port.set_texture_mipmap_bias(bias as f32);
    }
    let level = screen.get_anisotropic_filtering_level();
    if port.get_anisotropic_filtering_level() != level {
        port.set_anisotropic_filtering_level(level);
    }
}

fn copy_lens(to: &mut Gd<Camera3D>, from: &Gd<Camera3D>) {
    to.set_projection(from.get_projection());
    to.set_fov(from.get_fov());
    to.set_size(from.get_size());
    to.set_near(from.get_near());
    to.set_far(from.get_far());
    to.set_keep_aspect_mode(from.get_keep_aspect_mode());
    to.set_h_offset(from.get_h_offset());
    to.set_v_offset(from.get_v_offset());
    to.set_attributes(from.get_attributes().as_ref());
}

#[godot_api]
impl GSSimViewOverlay {
    /// The nodes the pack made.
    #[func]
    fn hold(&mut self, canvas: Gd<CanvasLayer>, port: Gd<SubViewport>, camera: Gd<Camera3D>) {
        crate::calls::hit("GSSimViewOverlay.hold");
        self.canvas = Some(canvas);
        self.port = Some(port);
        self.camera = Some(camera);
    }

    /// Lets the next growth to full size happen.
    #[func]
    fn grant(&mut self) {
        crate::calls::hit("GSSimViewOverlay.grant");
        self.granted = true;
    }

    /// Gives the render target back now.
    #[func]
    fn shrink(&mut self) {
        crate::calls::hit("GSSimViewOverlay.shrink");
        self.idle_since = -1;
        if let Some(port) = self.port.as_mut().filter(|p| p.is_instance_valid()) {
            port.set_size(Vector2i::ONE);
        }
    }

    #[func]
    fn update_driver(overlay: Gd<Node>, active: bool, source: Option<Gd<Camera3D>>) {
        update_pass(&overlay, active, source);
    }

    #[func]
    fn full_port_count() -> i64 {
        FULL.with_borrow_mut(|ports| {
            ports.retain(|id| Gd::<GSSimViewOverlay>::try_from_instance_id(*id).is_ok());
            ports.len() as i64
        })
    }

    #[func(gd_self)]
    fn release_port(this: Gd<Self>) {
        release(this.instance_id());
    }

    /// One frame. Only the camera the screen is drawn from gets a pass; from any other it would draw the gun small,
    /// somewhere in the world. `idle` is the seconds a pass that is off keeps its target, 0 for ever.
    /// Answers 0 off, 1 live, 2 wants room for a full-size target (see `limited`), 3 gave its target back.
    #[func]
    pub(crate) fn update(
        &mut self,
        active: bool,
        source: Option<Gd<Camera3D>>,
        scale: f64,
        to_picture: bool,
        strip: bool,
        idle: f64,
    ) -> i64 {
        crate::calls::hit("GSSimViewOverlay.update");
        let (Some(mut canvas), Some(mut port), Some(mut camera)) =
            (self.canvas.clone(), self.port.clone(), self.camera.clone())
        else {
            return OFF;
        };
        if !canvas.is_instance_valid() || !port.is_instance_valid() || !camera.is_instance_valid() {
            return OFF;
        }
        let shown = source.filter(|s| active && s.is_inside_tree() && s.is_current());
        let screen = shown.as_ref().and_then(|s| s.get_viewport());
        let (Some(source), Some(screen)) = (shown, screen) else {
            canvas.set_visible(false);
            self.was_live = false;
            self.source = None;
            set_mode(&mut port, UpdateMode::DISABLED);
            return self.release_when_idle(&port, idle);
        };
        self.idle_since = -1;
        let size = picture_size(&screen, scale, to_picture);
        let held = port.get_size();
        if size.x > 0 && size.y > 0 && held != size {
            if self.limited && !self.granted && held.x <= MIN_SIDE && size.x > MIN_SIDE {
                canvas.set_visible(false);
                set_mode(&mut port, UpdateMode::DISABLED);
                return WANTS_ROOM;
            }
            port.set_size(size);
        }
        self.granted = false;
        follow_sharpness(&mut port, &screen, to_picture);
        copy_lens(&mut camera, &source);
        let environment = self.environment_for(source.get_environment(), &screen, strip);
        camera.set_environment(environment.as_ref());
        self.was_live = true;
        camera.set_global_transform(source.get_global_transform());
        camera.set_current(true);
        canvas.set_visible(true);
        self.source = Some(source);
        self.go_live(&mut port);
        LIVE
    }

    /// Puts the pass's camera where the screen's is drawn from, just before the frame: a camera moved after `update` (a
    /// body pushed by physics) left the pass looking from the old spot, at nothing.
    #[func]
    fn follow(&mut self) {
        crate::calls::hit("GSSimViewOverlay.follow");
        if !self.was_live {
            return;
        }
        let (Some(source), Some(camera)) = (self.source.as_mut(), self.camera.as_mut()) else {
            return;
        };
        if source.is_instance_valid() && camera.is_instance_valid() && source.is_inside_tree() {
            camera.set_global_transform(source.get_global_transform_interpolated());
            camera.force_update_transform();
        }
    }
}

impl GSSimViewOverlay {
    /// Time-gated, so a gun that touches a wall now and then does not reallocate its target each time.
    fn release_when_idle(&mut self, port: &Gd<SubViewport>, idle: f64) -> i64 {
        if idle <= 0.0 || port.get_size().x <= MIN_SIDE {
            return OFF;
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        if self.idle_since < 0 {
            self.idle_since = now;
        } else if now - self.idle_since >= (idle * 1000.0) as i64 {
            self.shrink();
            return GAVE_BACK;
        }
        OFF
    }

    /// The source camera's environment as it is, unless the one in force has post effects to strip: then a copy without
    /// them, made again when the source changes and each time the pass goes live, so a setting changed meanwhile shows.
    fn environment_for(
        &mut self,
        own: Option<Gd<Environment>>,
        screen: &Gd<Viewport>,
        strip: bool,
    ) -> Option<Gd<Environment>> {
        let mut used = own.clone();
        if used.is_none() && self.from_world {
            used = screen.find_world_3d().and_then(|w| w.get_environment());
        }
        let heavy = |e: &Gd<Environment>| {
            e.is_glow_enabled()
                || e.is_ssao_enabled()
                || e.is_ssr_enabled()
                || (self.from_world && e.is_ssil_enabled())
        };
        let Some(used) = used.filter(|e| strip && heavy(e)) else {
            self.env_source = None;
            self.env_copy = None;
            return own;
        };
        if !self.was_live || self.env_copy.is_none() || self.env_source.as_ref() != Some(&used) {
            let mut copy = used.duplicate_resource();
            copy.set_glow_enabled(false);
            copy.set_ssao_enabled(false);
            copy.set_ssr_enabled(false);
            if self.from_world {
                copy.set_ssil_enabled(false);
            }
            self.env_copy = Some(copy);
            self.env_source = Some(used);
        }
        self.env_copy.clone()
    }

    /// Draws the pass on the very frame it goes live or changes size. `WHEN_VISIBLE` only draws a viewport whose texture the
    /// last frame used, so the first frame would show whatever was in that GPU memory.
    fn go_live(&mut self, port: &mut Gd<SubViewport>) {
        let drawn = i64::from(Engine::singleton().get_frames_drawn());
        let size = port.get_size();
        if port.get_update_mode() == UpdateMode::DISABLED || size != self.fresh_size {
            self.fresh_from = drawn;
            self.fresh_size = size;
        }
        let mode = if drawn == self.fresh_from {
            UpdateMode::ALWAYS
        } else {
            UpdateMode::WHEN_VISIBLE
        };
        set_mode(port, mode);
    }
}

thread_local! {
    static FULL: RefCell<Vec<InstanceId>> = const { RefCell::new(Vec::new()) };
}

fn release(id: InstanceId) {
    FULL.with_borrow_mut(|ports| ports.retain(|entry| *entry != id));
}

fn reserve(id: InstanceId, cap: usize) -> bool {
    FULL.with_borrow_mut(|ports| {
        ports.retain(|entry| Gd::<GSSimViewOverlay>::try_from_instance_id(*entry).is_ok());
        if ports.contains(&id) {
            return true;
        }
        while cap > 0 && ports.len() >= cap {
            let oldest = ports
                .iter()
                .enumerate()
                .filter_map(|(index, id)| {
                    let pass = Gd::<GSSimViewOverlay>::try_from_instance_id(*id).ok()?;
                    let state = pass.bind();
                    if state
                        .canvas
                        .as_ref()
                        .is_some_and(|canvas| canvas.is_instance_valid() && canvas.is_visible())
                    {
                        return None;
                    }
                    Some((index, state.idle_since))
                })
                .min_by_key(|(_, idle)| *idle);
            let Some((index, _)) = oldest else {
                return false;
            };
            if let Ok(mut pass) = Gd::<GSSimViewOverlay>::try_from_instance_id(ports.remove(index))
            {
                pass.bind_mut().shrink();
            }
        }
        ports.push(id);
        true
    })
}

pub(crate) fn update_pass(overlay: &Gd<Node>, active: bool, source: Option<Gd<Camera3D>>) {
    let Ok(mut driver) = overlay.get("_drawn").try_to::<Gd<GSSimViewOverlay>>() else {
        return;
    };
    let Some(settings) = overlay.get_script() else {
        return;
    };
    let scale = overlay
        .get("size_scale")
        .try_to_relaxed::<f64>()
        .unwrap_or(1.0);
    let picture = settings
        .get("size_to_picture")
        .try_to_relaxed::<bool>()
        .unwrap_or(true);
    let strip = settings
        .get("strip_post_fx")
        .try_to_relaxed::<bool>()
        .unwrap_or(true);
    let idle = settings
        .get("release_idle_sec")
        .try_to_relaxed::<f64>()
        .unwrap_or(4.0);
    let state = driver
        .bind_mut()
        .update(active, source.clone(), scale, picture, strip, idle);
    if state == GAVE_BACK {
        release(driver.instance_id());
    } else if state == WANTS_ROOM {
        let cap = settings
            .get("max_full_ports")
            .try_to_relaxed::<i64>()
            .unwrap_or(0)
            .max(0) as usize;
        if reserve(driver.instance_id(), cap) {
            let mut driver = driver.bind_mut();
            driver.grant();
            driver.update(active, source, scale, picture, strip, idle);
        }
    }
}
