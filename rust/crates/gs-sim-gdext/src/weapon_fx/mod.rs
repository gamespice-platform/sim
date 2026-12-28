//! Weapon effects drawn on the gun and shared by the weapon packs: the aim, the pull out of a wall, the charge ball,
//! the laser sight and the pass that draws the gun over a wall.

mod aim;
mod charge;
mod laser;
mod overlay;
#[cfg(feature = "arms")]
mod pull;
