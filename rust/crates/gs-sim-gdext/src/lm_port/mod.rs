//! Look At Me's per-tick code.

#[cfg(all(
    feature = "net_core",
    feature = "net_bits",
    any(
        feature = "interp",
        feature = "net_history",
        feature = "predict",
        feature = "snapshot"
    )
))]
mod client;
mod housed;
mod look;
#[cfg(all(feature = "net_core", feature = "net_bits"))]
pub(crate) mod net;
mod play;
mod tick;
mod voice;
pub(crate) mod world;
