//! Shared game runtime nodes.
mod editor;
mod http;
pub(super) mod layers;
mod prewarm;
mod props;
mod workbench;

#[cfg(feature = "net_core")]
pub(crate) mod avatar;
