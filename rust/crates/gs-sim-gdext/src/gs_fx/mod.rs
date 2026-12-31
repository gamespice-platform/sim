//! GameSpice FX's per-frame and per-shot code.

mod beacon;
mod beam;
mod blood;
mod decal_idle;
mod desk;
pub(crate) mod goo;
pub(crate) mod lights;
pub(crate) mod muzzle;
mod shake;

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
