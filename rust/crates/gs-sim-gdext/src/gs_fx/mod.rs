//! GameSpice FX's per-frame and per-shot code.

pub(crate) mod beacon;
pub(crate) mod beam;
pub(crate) mod blood;
pub(crate) mod body;
pub(crate) mod breaks;
pub(crate) mod bubble;
mod decal_idle;
pub(crate) mod desk;
pub(crate) mod goo;
pub(crate) mod lights;
pub(crate) mod muzzle;
pub(crate) mod shake;
pub(crate) mod sparks;
pub(crate) mod texture_tiers;

use godot::prelude::*;

/// `GSFxManager.advance`, asked of its desk itself.
pub(crate) fn manager_frame(manager: &Gd<Object>, delta: f64) {
    if let Ok(desk) = manager.get("_desk").try_to::<Gd<desk::GSSimFxDesk>>() {
        desk::GSSimFxDesk::advance(desk, delta);
    }
}

/// `GSFxBlood.advance`, asked of its decals' pool itself.
pub(crate) fn blood_frame(blood: &Gd<Object>, delta: f64) {
    let pool: Option<Gd<blood::GSSimFxBloodPool>> = blood
        .get("decals")
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|decals| decals.get("_pool").try_to().ok());
    if let Some(mut pool) = pool {
        pool.bind_mut().advance(delta);
    }
}

pub(crate) fn shake_offset(manager: &Gd<Object>) -> Vector3 {
    let Some(shake) = manager.get("shake").try_to::<Gd<Object>>().ok() else {
        return Vector3::ZERO;
    };
    let Ok(native) = shake.get("_n").try_to::<Gd<shake::GSSimFxShake>>() else {
        return Vector3::ZERO;
    };
    native.bind().offset()
}

pub(crate) fn spawn_at(manager: &Gd<Object>, id: &str, at: Vector3) {
    if let Ok(desk) = manager.get("_desk").try_to::<Gd<desk::GSSimFxDesk>>() {
        desk::GSSimFxDesk::spawn(
            desk,
            StringName::from(id),
            Transform3D::new(Basis::IDENTITY, at),
            1.0,
        );
    }
}
