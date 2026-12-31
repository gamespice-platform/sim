//! Look At Me's per-tick code.

mod housed;
mod look;
#[cfg(all(feature = "net_core", feature = "net_bits"))]
pub(crate) mod net;
mod play;
mod tick;
