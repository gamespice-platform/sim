//! Fatal Contact's small per-player and per-packet server work that sits beside its net bridge and bots.

pub(crate) mod chores;
mod frame;
mod killcam_log;
mod quiet_peers;
mod retier;
