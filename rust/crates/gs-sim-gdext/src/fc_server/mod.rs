//! Fatal Contact's small per-player and per-packet server work that sits beside its net bridge and bots.

pub(crate) mod chores;
mod frame;
pub(crate) mod killcam_log;
mod module;
pub(crate) mod near;
mod nodes;
pub(crate) mod quiet_peers;
mod retier;
mod rings;
mod vote;
