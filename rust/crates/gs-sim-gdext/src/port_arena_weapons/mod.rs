//! arena-weapons' view code that ran in GDScript: the pose's springs and postures, and what the view model does per frame.

mod pose;
pub(crate) mod rocket_jump;
#[cfg(feature = "world_hold")]
mod view_model;
#[cfg(feature = "world_hold")]
pub(crate) mod spares;
#[cfg(feature = "world_hold")]
pub(crate) use view_model::{aim_input, show_through};
