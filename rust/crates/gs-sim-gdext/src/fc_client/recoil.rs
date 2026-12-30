//! `GSSimFcRecoil`: the camera's kick settling (`game/fc_recoil_view.gd`), for the own view and the killer's screen. A
//! shot's kick is the script's (`kick`), an event.

use crate::names::names;
use crate::roster_tick::{field, put};
use godot::prelude::*;

names!(Names {
    _recoil,
    _offset,
    _recovery,
    _yaw_sign,
    scale,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// Under this many degrees the kick is over.
const SETTLED: f32 = 0.001;
/// `GSWeaponRecoil`'s recovery before its first kick, per second.
const RECOVERY: f64 = 6.0;
/// Most of `cl_recoil_view`.
const SCALE_MOST: f64 = 5.0;

/// Settles the recoil view by `delta` seconds; the offset to add to its camera, in degrees.
pub(crate) fn settle(recoil: &Gd<Object>, delta: f64) -> Vector2 {
    NAMES.with(|n| {
        let Some(mut state) = field::<Gd<Object>>(recoil, &n._recoil) else {
            return Vector2::ZERO;
        };
        let mut offset = field::<Vector2>(&state, &n._offset).unwrap_or(Vector2::ZERO);
        if delta > 0.0 && offset != Vector2::ZERO {
            let recovery = field::<f64>(&state, &n._recovery).unwrap_or(0.0).max(0.0);
            offset *= (-recovery * delta).exp() as f32;
            if offset.length() < SETTLED {
                offset = Vector2::ZERO;
            }
            put(&mut state, &n._offset, offset);
        }
        let scale = field::<f64>(recoil, &n.scale).unwrap_or(1.0);
        let shown = offset * scale.clamp(0.0, SCALE_MOST) as f32;
        if shown.is_finite() {
            shown
        } else {
            Vector2::ZERO
        }
    })
}

/// [`settle`] for a living player; a dead one's kick is dropped.
pub(crate) fn step(recoil: &Gd<Object>, delta: f64, alive: bool) -> Vector2 {
    if alive {
        return settle(recoil, delta);
    }
    NAMES.with(|n| {
        let Some(mut state) = field::<Gd<Object>>(recoil, &n._recoil) else {
            return;
        };
        let kicked = field::<Vector2>(&state, &n._offset) != Some(Vector2::ZERO)
            || field::<f64>(&state, &n._yaw_sign) != Some(1.0);
        if kicked {
            put(&mut state, &n._offset, Vector2::ZERO);
            put(&mut state, &n._yaw_sign, 1.0);
            put(&mut state, &n._recovery, RECOVERY);
        }
    });
    Vector2::ZERO
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRecoil {}

#[godot_api]
impl GSSimFcRecoil {
    /// Settles [param recoil] by [param delta] seconds and returns the offset to add to the camera (x pitch up, y yaw,
    /// degrees). A dead player's kick is dropped.
    #[func]
    fn step(&self, recoil: Gd<Object>, delta: f64, alive: bool) -> Vector2 {
        crate::calls::hit("GSSimFcRecoil.step");
        step(&recoil, delta, alive)
    }
}
