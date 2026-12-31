//! Weapon effects drawn on the gun and shared by the weapon packs: the aim, the pull out of a wall, the charge ball,
//! the laser sight, a reload's magazine and its step, and the pass that draws the gun over a wall.

pub(crate) mod aim;
pub(crate) mod charge;
pub(crate) mod laser;
mod magazine;
pub(crate) mod overlay;
#[cfg(feature = "arms")]
mod pull;
#[cfg(feature = "arms")]
mod push;
pub(crate) mod reload_step;
pub(crate) mod world_round;
