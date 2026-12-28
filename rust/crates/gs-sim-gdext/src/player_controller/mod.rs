//! What gs-player-controller runs per frame and tick.

#[cfg(feature = "motor")]
pub(crate) mod batch_loop;
#[cfg(feature = "motor")]
pub(crate) mod controller_row;
mod sampler;
mod tps;
pub(crate) mod view;
pub(crate) mod view_motion;
pub(crate) mod wall_probe;
