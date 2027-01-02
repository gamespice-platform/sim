//! Camera recoil for the local player and the killer's screen.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::num;
use crate::stock::Stock;

#[cfg(feature = "remote_render")]
mod confirmed;
#[cfg(feature = "remote_render")]
pub(crate) mod death;
mod effects;
mod killview;
mod local;
#[cfg(feature = "remote_render")]
mod remote;
mod used;

static KICK: Stock = Stock::new("gs_weapon_recoil.gd", &["kick_outcome", "kick"]);

#[cfg(feature = "remote_render")]
use crate::names::names;
#[cfg(feature = "remote_render")]
use crate::roster_tick::{field, put};
use godot::prelude::*;

#[cfg(feature = "remote_render")]
names!(Names {
    _recoil,
    _offset,
    _recovery,
    _yaw_sign,
    scale,
});

#[cfg(feature = "remote_render")]
thread_local! {
    static NAMES: Names = Names::default();
}

/// Under this many degrees the kick is over.
#[cfg(feature = "remote_render")]
const SETTLED: f32 = 0.001;
/// `GSWeaponRecoil`'s recovery before its first kick, per second.
#[cfg(feature = "remote_render")]
const RECOVERY: f64 = 6.0;
/// Most of `cl_recoil_view`.
#[cfg(feature = "remote_render")]
const SCALE_MOST: f64 = 5.0;

pub(crate) fn kick_spring(spring: &mut Gd<Object>, shot: &Gd<Object>) {
    let own = KICK.own(spring);
    if !KICK.extends(spring) || own & 1 != 0 {
        spring.call("kick_outcome", vslice![*shot]);
        return;
    }
    let kick = shot.get("recoil").to::<Vector2>();
    if kick == Vector2::ZERO {
        return;
    }
    let recovery = num(shot, "recoil_recovery");
    let signed = shot.get("recoil_signed").booleanize();
    if !signed && own & 2 != 0 {
        spring.call("kick", vslice![kick.x, kick.y, recovery]);
        return;
    }
    let mut offset = spring.get("_offset").to::<Vector2>();
    offset.x = (offset.x + kick.x).min(num(spring, "max_pitch") as f32);
    if signed {
        offset.y += kick.y;
    } else {
        let sign = num(spring, "_yaw_sign");
        offset.y += kick.y * sign as f32;
        spring.set("_yaw_sign", &(-sign).to_variant());
    }
    spring.set("_offset", &offset.to_variant());
    if recovery >= 0.0 {
        spring.set("_recovery", &recovery.to_variant());
    }
}
/// Settles the recoil view by `delta` seconds; the offset to add to its camera, in degrees.
#[cfg(feature = "remote_render")]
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
#[cfg(feature = "remote_render")]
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
pub struct GSSimFcRecoil {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcRecoil {
    /// Settles [param recoil] by [param delta] seconds and returns the offset to add to the camera (x pitch up, y yaw,
    /// degrees). A dead player's kick is dropped.
    #[cfg(feature = "remote_render")]
    #[func]
    fn step(&self, recoil: Gd<Object>, delta: f64, alive: bool) -> Vector2 {
        crate::calls::hit("GSSimFcRecoil.step");
        step(&recoil, delta, alive)
    }
}
