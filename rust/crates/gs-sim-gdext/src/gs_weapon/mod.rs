//! GameSpice Weapon's per-tick and per-shot code.

pub(crate) mod action;
pub(crate) mod ads;
mod appearance;
pub(crate) mod arsenal;
#[cfg(feature = "world_hold")]
pub(crate) mod aw_build;
#[cfg(feature = "world_hold")]
pub(crate) mod aw_dress;
pub(crate) mod aw_effects;
#[cfg(feature = "world_hold")]
pub(crate) mod aw_hold;
pub(crate) mod aw_sound;
pub(crate) mod aw_view;
mod behaviour;
#[cfg(feature = "world_hold")]
mod belt;
mod bridge;
#[cfg(feature = "weapon")]
pub(crate) mod bullet_bridge;
pub(crate) mod carry;
#[cfg(feature = "world_hold")]
mod carve;
pub(crate) mod cases;
#[cfg(feature = "world_hold")]
mod charge;
#[cfg(feature = "world_hold")]
mod cut;
pub(crate) mod definitions;
mod events;
#[cfg(feature = "world_hold")]
mod finish;
pub(crate) mod fired;
pub(crate) mod fitting;
#[cfg(feature = "world_hold")]
mod glove;
pub(crate) mod grenade;
pub(crate) mod grenade_effects;
#[cfg(feature = "world_hold")]
mod hand_cache;
#[cfg(feature = "world_hold")]
pub(crate) mod hand_model;
#[cfg(feature = "world_hold")]
mod hand_setup;
#[cfg(feature = "world_hold")]
mod hip;
#[cfg(feature = "world_hold")]
mod housing;
#[cfg(feature = "world_hold")]
mod iron;
pub(crate) mod keys;
#[cfg(feature = "audio")]
pub(crate) mod layered;
pub(crate) mod loan;
#[cfg(feature = "world_hold")]
pub(crate) mod materials;
#[cfg(feature = "world_hold")]
mod matte;
#[cfg(feature = "world_hold")]
pub(crate) mod model_cache;
#[cfg(feature = "world_hold")]
mod mount;
pub(crate) mod muzzle;
#[cfg(feature = "world_hold")]
mod optic;
#[cfg(feature = "world_hold")]
mod reach;
#[cfg(feature = "world_hold")]
mod red;
#[cfg(feature = "world_hold")]
pub(crate) mod reload;
#[cfg(feature = "world_hold")]
mod reload_begin;
#[cfg(feature = "world_hold")]
pub(crate) mod reload_phase;
pub(crate) mod sounds;
#[cfg(feature = "world_hold")]
mod stock_cut;
mod thrown_part;
#[cfg(feature = "world_hold")]
mod watched;
pub(crate) mod zee;
pub(crate) use fired::load_round;
pub(crate) use tuned::rebuild;
pub(crate) mod net_pull;
pub(crate) use net_pull::GSSimWeaponPull;
pub(crate) mod outcome;
mod picture;
#[cfg(feature = "world_hold")]
pub(crate) mod prop;
pub(crate) use picture::GSSimRigPicture;
pub(crate) mod record;
mod rig;
pub(crate) use rig::GSSimRigIdle;
#[cfg(all(feature = "motor", feature = "players", feature = "present"))]
pub(crate) use rig::idle_step;
#[cfg(feature = "present")]
pub(crate) use rig::{keep_command, record_use};
pub(crate) mod idle_for;
pub(crate) mod inventory;
pub(crate) mod lanes;
pub(crate) mod rig_hooks;
pub(crate) use rig_hooks::sprint_carry;
#[cfg(feature = "world_hold")]
pub(crate) mod measure;
pub(crate) mod rig_turn;
pub(crate) mod scope_draw;
pub(crate) mod scope_lens;
pub(crate) mod seat;
#[cfg(feature = "world_hold")]
mod sight_fit;
mod spread;
pub(crate) use spread::spread_now;
mod tuned;
pub(crate) mod turn;
pub(crate) mod uses;
pub(crate) use uses::strike;
pub(crate) mod view_hooks;
pub(crate) mod view_shot;
pub(crate) use view_shot::follow;
pub(crate) mod world_shot;

pub(crate) fn projectile_model(
    id: &godot::prelude::Variant,
) -> Option<godot::prelude::Gd<godot::classes::Node3D>> {
    #[cfg(feature = "world_hold")]
    {
        use godot::prelude::*;
        let art = zee::table()?.get(id)?.try_to::<Gd<Object>>().ok()?;
        let path = art.get("model_path");
        if path.stringify().len() == 0 {
            return None;
        }
        let mut model = model_cache::instance(&path, true)?;
        let mut transform = appearance::transform(&art, "world", true);
        transform.origin = Vector3::ZERO;
        model.set_transform(transform);
        Some(model)
    }
    #[cfg(not(feature = "world_hold"))]
    {
        let _ = id;
        None
    }
}
