//! GameSpice Weapon's per-tick and per-shot code.

mod arsenal;
mod fired;
mod grenade;
mod keys;
pub(crate) use fired::load_round;
mod net_pull;
mod outcome;
mod picture;
mod rig;
#[cfg(all(feature = "motor", feature = "players", feature = "present"))]
pub(crate) use rig::idle_step;
mod rig_turn;
mod turn;
mod uses;
