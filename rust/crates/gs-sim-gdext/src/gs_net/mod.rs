//! gs-net's per-frame and per-snapshot code ported on rust-all.

#[cfg(all(feature = "airdrift", feature = "net_bits"))]
pub(crate) mod airdrift;
#[cfg(all(feature = "net_core", feature = "net_bits"))]
mod arena_join;
#[cfg(all(feature = "net_core", feature = "net_bits"))]
pub(crate) mod arena_roster;
#[cfg(feature = "net_core")]
pub(crate) mod batch_calls;
#[cfg(feature = "net_core")]
pub(crate) mod browser;
#[cfg(feature = "interp")]
pub(crate) mod buffer;
#[cfg(feature = "interp")]
pub(crate) mod buffer_calls;
#[cfg(feature = "net_bits")]
pub(crate) mod chat;
mod chat_client;
mod chat_filter;
mod chat_relay;
pub(crate) mod chat_router;
pub(crate) mod chat_runtime;
#[cfg(feature = "snapshot")]
pub(crate) mod codec_state;
mod content;
pub(crate) use content::platform::service;
#[cfg(feature = "net_bits")]
pub(crate) mod death;
pub(crate) mod drop_mirror;
#[cfg(feature = "net_core")]
pub(crate) mod game_io;
#[cfg(feature = "net_core")]
pub(crate) mod game_link;
#[cfg(any(feature = "snapshot", feature = "predict"))]
pub(crate) mod game_player_work;
pub(crate) mod game_runtime;
#[cfg(feature = "net_core")]
pub(crate) mod game_wire;
#[cfg(feature = "net_history")]
pub(crate) mod history_roster;
#[cfg(all(
    feature = "net_bits",
    any(feature = "deathrun", feature = "hull_view", feature = "playlot")
))]
#[cfg_attr(not(any(feature = "deathrun", feature = "playlot")), allow(dead_code))]
pub(crate) mod hull_samples;
#[cfg(all(feature = "net_bits", feature = "hunger", feature = "motor2d"))]
pub(crate) mod hungry;
#[cfg(feature = "net_bits")]
pub(crate) mod input_path;
#[cfg(any(
    feature = "buses",
    all(feature = "course", feature = "hazards", feature = "net_bits"),
    feature = "deathrun",
    feature = "witches",
    all(
        feature = "brain",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits"
    )
))]
pub(crate) mod match_link;
pub(crate) mod moderation;
pub(crate) mod player_work;
#[cfg(all(feature = "playlot", feature = "net_bits"))]
pub(crate) mod playlot;
#[cfg(feature = "predict")]
pub(crate) mod predict_roster;
#[cfg(feature = "net_core")]
pub(crate) mod profile;
#[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
pub(crate) mod prop_hunt;
#[cfg(feature = "net_core")]
pub(crate) mod receive;
#[cfg(feature = "net_core")]
pub(crate) mod registry;
#[cfg(any(feature = "snapshot", feature = "predict"))]
pub(crate) mod seat_behaviour;
mod security;
#[cfg(feature = "snapshot")]
pub(crate) mod server_roster;
#[cfg(feature = "net_bits")]
pub(crate) mod spectate;
#[cfg(feature = "vehicle")]
pub(crate) mod vehicle;

#[cfg(all(
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "coin_grab"
))]
pub(crate) mod template;

#[cfg(feature = "net_core")]
pub(crate) mod peers;
#[cfg(feature = "net_core")]
pub(crate) mod schema;

#[cfg(feature = "net_core")]
mod spawner;

#[cfg(feature = "net_core")]
mod behaviour;

#[cfg(feature = "net_core")]
mod declarations;

pub(crate) mod query;

mod p2p;
