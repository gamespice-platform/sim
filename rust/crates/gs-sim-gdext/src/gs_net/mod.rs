//! gs-net's per-frame and per-snapshot code ported on rust-all.

#[cfg(feature = "interp")]
pub(crate) mod buffer;
#[cfg(feature = "interp")]
mod buffer_calls;
#[cfg(feature = "snapshot")]
pub(crate) mod codec_state;
#[cfg(feature = "net_history")]
mod history_roster;
#[cfg(any(feature = "buses", feature = "deathrun", feature = "witches"))]
pub(crate) mod match_link;
#[cfg(any(feature = "snapshot", feature = "predict"))]
pub(crate) mod game_player_work;
#[cfg(any(feature = "snapshot", feature = "predict"))]
mod seat_behaviour;
pub(crate) mod player_work;
#[cfg(feature = "predict")]
mod predict_roster;
#[cfg(feature = "snapshot")]
mod server_roster;
#[cfg(feature = "snapshot")]
mod receive;
