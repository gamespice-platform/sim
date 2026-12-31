//! What gs-player-controller runs per frame and tick.

#[cfg(feature = "motor")]
pub(crate) mod batch_loop;
#[cfg(feature = "motor")]
pub(crate) mod batch_rows;
#[cfg(feature = "motor")]
pub(crate) use crate::fps_bodies as bodies;
#[cfg(feature = "motor")]
pub(crate) mod clocks;
pub(crate) mod controller_draw;
#[cfg(feature = "motor")]
pub(crate) mod controller_row;
#[cfg(feature = "volumes")]
pub(crate) mod drive;
#[cfg(feature = "volumes")]
pub(crate) mod intent;
#[cfg(feature = "volumes")]
mod nodes;
#[cfg(feature = "motor")]
pub(crate) mod queries;
pub(crate) mod sampler;
#[cfg(feature = "motor")]
pub(crate) mod step;
pub(crate) mod tps;
pub(crate) mod view;
pub(crate) mod view_motion;
pub(crate) mod wall_probe;
