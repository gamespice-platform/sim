//! game-zombie-zone's drawing loops: one zombie's body, the crowd that draws them all, and the stand-ins' tick.

#[cfg(feature = "survivors")]
mod around;
#[cfg(all(
    feature = "survivors",
    feature = "brain",
    feature = "threat",
    feature = "seek"
))]
pub(crate) mod bots;
#[cfg(all(
    feature = "survivors",
    feature = "brain",
    feature = "threat",
    feature = "seek"
))]
mod bots_drive;
#[cfg(all(
    feature = "survivors",
    feature = "brain",
    feature = "threat",
    feature = "seek"
))]
mod bots_loot;
#[cfg(all(
    feature = "survivors",
    feature = "brain",
    feature = "threat",
    feature = "seek"
))]
mod bots_steer;
// The generated pack brains.
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
pub(crate) mod boards;
mod bones;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
pub(crate) mod brains;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
pub(crate) mod brains_common;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
pub(crate) mod brains_move;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
mod brains_special;
mod corpse_floor;
#[cfg(all(feature = "survivors", feature = "volumes"))]
pub(crate) mod deaths;
pub(crate) mod events;
pub(crate) mod hazards;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
pub(crate) mod horde;
#[cfg(all(feature = "survivors", feature = "volumes"))]
pub(crate) mod life;
#[cfg(all(feature = "survivors", feature = "volumes"))]
pub(crate) mod loot;
#[cfg(all(feature = "survivors", feature = "volumes", feature = "movers"))]
pub(crate) mod maker;
#[cfg(all(feature = "survivors", feature = "volumes"))]
pub(crate) mod map_events;
#[cfg(feature = "volumes")]
pub(crate) mod mechanics;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
mod mutants;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
mod mutants_brute;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
mod mutants_fly;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
mod mutants_leap;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
mod mutants_sleeper;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
mod mutants_spit;
#[cfg(all(
    feature = "survivors",
    feature = "crowd",
    feature = "threat",
    feature = "brain"
))]
pub(crate) mod pack_brain;
mod pack_view;
#[cfg(all(feature = "survivors", feature = "volumes"))]
pub(crate) mod progress;
pub(crate) mod scene;
mod shield;
#[cfg(feature = "survivors")]
pub(crate) mod shove;
pub(crate) mod turrets;
pub(crate) mod view;
mod view_clips;
mod view_motion;
mod view_pose;
pub(crate) mod views;
#[cfg(all(feature = "volumes", feature = "survivors"))]
pub(crate) mod volume_contacts;
pub(crate) mod world_view;
