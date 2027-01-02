//! `GS2DCameraRig`'s frame. The zoom and clamp are `GSCameraZoom2D`'s arithmetic.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::{Camera2D, Engine, ICamera2D, Node2D};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

static RIG: Stock = Stock::new(
    "gs_2d_camera_rig.gd",
    &["_follow", "_zoom", "_clamp", "_target_radius"],
);
const FOLLOW: u32 = 1;
const ZOOM: u32 = 1 << 1;
const CLAMP: u32 = 1 << 2;
const RADIUS: u32 = 1 << 3;

names!(Keys {
    target = "_target",
    arena = "_arena",
    zoom_target = "_zoom_target",
    follow_sec,
    zoom_with_size,
    reference_radius,
    base_zoom,
    zoom_exponent,
    min_zoom,
    max_zoom,
    zoom_sec,
    clamp_to_arena,
    bounds,
    state,
    radius,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// How far of the way `delta` takes something that needs `whole` seconds.
fn share(delta: f64, whole: f64) -> f64 {
    if whole <= 0.0 {
        1.0
    } else {
        (delta / whole).clamp(0.0, 1.0)
    }
}

pub(super) fn step(mut rig: Gd<Camera2D>, delta: f64) {
    let at = rig.clone().upcast::<Object>();
    #[cfg(all(feature = "net_bits", feature = "hunger", feature = "motor2d"))]
    let radius = if HUNGRY.extends(&at) {
        Some(crate::gs_net::hungry::camera::step(&rig))
    } else {
        None
    };
    #[cfg(not(all(feature = "net_bits", feature = "hunger", feature = "motor2d")))]
    let radius = None;
    let (follows, zooms, clamps) = KEYS.with(|keys| {
        (
            held::<Node2D>(&at, &keys.target).is_some(),
            read::<bool>(&at, &keys.zoom_with_size),
            read::<bool>(&at, &keys.clamp_to_arena),
        )
    });
    if !follows {
        return;
    }
    let own = RIG.own(&at);
    if own & FOLLOW != 0 {
        rig.call("_follow", &[delta.to_variant()]);
    } else {
        follow(rig.clone(), delta);
    }
    if zooms {
        if own & ZOOM != 0 {
            rig.call("_zoom", &[delta.to_variant()]);
        } else {
            zoom_with_radius(rig.clone(), delta, radius);
        }
    }
    if clamps {
        if own & CLAMP != 0 {
            rig.call("_clamp", &[]);
        } else {
            clamp(rig);
        }
    }
}

pub(super) fn follow(mut rig: Gd<Camera2D>, delta: f64) {
    KEYS.with(|keys| {
        let at = rig.clone().upcast::<Object>();
        let Some(target) = held::<Node2D>(&at, &keys.target) else {
            return;
        };
        let to = target.get_global_position();
        let whole: f64 = read(&at, &keys.follow_sec);
        let next = if whole <= 0.0 {
            to
        } else {
            rig.get_global_position()
                .lerp(to, share(delta, whole) as f32)
        };
        rig.set_global_position(next);
    });
}

pub(super) fn zoom(rig: Gd<Camera2D>, delta: f64) {
    zoom_with_radius(rig, delta, None)
}
fn zoom_with_radius(mut rig: Gd<Camera2D>, delta: f64, radius: Option<f64>) {
    let mut at = rig.clone().upcast::<Object>();
    let radius = if let Some(radius) = radius {
        radius
    } else if RIG.own(&at) & RADIUS != 0 {
        rig.call("_target_radius", &[])
            .try_to_relaxed()
            .unwrap_or(0.0)
    } else {
        target_radius(&rig)
    };
    KEYS.with(|keys| {
        let number = |name| read::<f64>(&at, name);
        let mut target = number(&keys.zoom_target);
        if radius > 0.0 {
            let (reference, base) = (number(&keys.reference_radius), number(&keys.base_zoom));
            target = base;
            if reference > 0.0 {
                target *= (reference / radius.max(0.001)).powf(number(&keys.zoom_exponent));
            }
            target = target.max(number(&keys.min_zoom));
            let most = number(&keys.max_zoom);
            if most > 0.0 {
                target = target.min(most);
            }
        }
        let now = f64::from(rig.get_zoom().x);
        let weight = share(delta, number(&keys.zoom_sec));
        let next = if weight >= 1.0 {
            target
        } else {
            now + (target - now) * weight
        } as f32;
        write(&mut at, &keys.zoom_target, target);
        rig.set_zoom(Vector2::new(next, next));
    });
}

pub(super) fn target_radius(rig: &Gd<Camera2D>) -> f64 {
    KEYS.with(|keys| {
        let at = rig.clone().upcast::<Object>();
        held::<Object>(&at, &keys.target)
            .and_then(|target| held::<Object>(&target, &keys.state))
            .map_or(0.0, |state| read(&state, &keys.radius))
    })
}

pub(super) fn clamp(mut rig: Gd<Camera2D>) {
    KEYS.with(|keys| {
        let at = rig.clone().upcast::<Object>();
        let Some(arena) = held::<Object>(&at, &keys.arena) else {
            return;
        };
        let bounds: Rect2 = read(&arena, &keys.bounds);
        if bounds.size == Vector2::ZERO {
            return;
        }
        let zoom = rig.get_zoom();
        let view = rig.get_viewport_rect().size;
        let (end, now) = (bounds.position + bounds.size, rig.get_global_position());
        let axis = |view: f32, zoom: f32, low: f32, high: f32, now: f32| {
            let half = view * 0.5 / zoom.abs().max(0.001);
            let (from, to) = (low + half, high - half);
            // A view wider than the arena sits in its middle.
            if from > to {
                (low + high) * 0.5
            } else {
                now.clamp(from, to)
            }
        };
        rig.set_global_position(Vector2::new(
            axis(view.x, zoom.x, bounds.position.x, end.x, now.x),
            axis(view.y, zoom.y, bounds.position.y, end.y, now.y),
        ));
    });
}

#[cfg(all(feature = "net_bits", feature = "hunger", feature = "motor2d"))]
static HUNGRY: Stock = Stock::new("hungry_camera.gd", &[]);
#[derive(GodotClass)]
#[class(base=Camera2D,init,tool)]
pub struct GSSim2DCameraNode {
    base: Base<Camera2D>,
}
#[godot_api]
impl ICamera2D for GSSim2DCameraNode {
    fn process(&mut self, delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let rig = self.to_gd().upcast::<Camera2D>();
        let _free = self.base_mut();
        step(rig, delta);
    }
}
