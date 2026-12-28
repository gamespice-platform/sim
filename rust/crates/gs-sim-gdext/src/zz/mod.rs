//! game-zombie-zone's drawing loops: one zombie's body, the crowd that draws them all, and the stand-ins' tick.

#[cfg(all(feature = "survivors", feature = "brain", feature = "threat", feature = "seek"))]
mod bots;
#[cfg(all(feature = "survivors", feature = "brain", feature = "threat", feature = "seek"))]
mod bots_drive;
#[cfg(all(feature = "survivors", feature = "brain", feature = "threat", feature = "seek"))]
mod bots_loot;
#[cfg(all(feature = "survivors", feature = "brain", feature = "threat", feature = "seek"))]
mod bots_steer;
#[cfg(feature = "survivors")]
mod around;
// The generated pack brains.
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
pub(crate) mod pack_brain;
mod bones;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
pub(crate) mod brains;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
pub(crate) mod brains_move;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod brains_common;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod brains_special;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod mutants;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod mutants_brute;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod mutants_fly;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod mutants_leap;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod mutants_sleeper;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod mutants_spit;
mod corpse_floor;
mod events;
mod hazards;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod horde;
#[cfg(feature = "volumes")]
mod mechanics;
mod scene;
mod shield;
mod turrets;
mod pack_view;
mod views;
mod view;
mod view_clips;
mod view_motion;
mod view_pose;
