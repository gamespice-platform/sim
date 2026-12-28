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
mod bones;
mod corpse_floor;
mod hazards;
#[cfg(all(feature = "survivors", feature = "crowd", feature = "threat", feature = "brain"))]
mod horde;
#[cfg(feature = "volumes")]
mod mechanics;
mod scene;
mod shield;
mod turrets;
mod views;
mod view;
mod view_clips;
mod view_motion;
mod view_pose;
