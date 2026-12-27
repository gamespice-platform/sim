//! gs-net's per-frame and per-snapshot code ported on rust-all.

#[cfg(feature = "interp")]
pub(crate) mod buffer;
#[cfg(feature = "interp")]
mod buffer_calls;
