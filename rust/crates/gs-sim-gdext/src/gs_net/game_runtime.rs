//! Shared game runtime nodes.
mod editor;
pub(crate) mod http;
pub(crate) mod layers;
mod prewarm;
mod props;
pub(crate) mod workbench;

#[cfg(feature = "net_core")]
pub(crate) mod avatar;
