//! GameSpice Weapon's per-tick and per-shot code.

mod arsenal;
mod bridge;
mod fired;
mod grenade;
mod keys;
pub(crate) use fired::load_round;
pub(crate) use tuned::rebuild;
mod net_pull;
pub(crate) use net_pull::GSSimWeaponPull;
mod outcome;
mod picture;
mod rig;
pub(crate) use rig::GSSimRigIdle;
#[cfg(all(feature = "motor", feature = "players", feature = "present"))]
pub(crate) use rig::idle_step;
mod idle_for;
mod rig_hooks;
mod rig_turn;
mod scope_lens;
mod seat;
mod spread;
mod tuned;
mod turn;
mod uses;
pub(crate) mod view_hooks;
