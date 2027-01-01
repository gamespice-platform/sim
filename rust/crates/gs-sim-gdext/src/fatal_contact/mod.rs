//! Fatal Contact's own tick work, over the game's script objects.

#[cfg(all(feature = "motor", feature = "audio"))]
mod audio_frame;
#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod demo_stats;
#[cfg(feature = "net_core")]
pub(crate) mod event_wire;
#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod gun_orders;
#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod gun_turns;
#[cfg(feature = "motor")]
mod inbox;
mod late_fires;
#[cfg(all(feature = "motor", feature = "net_bits"))]
pub(crate) mod link_in;
pub(crate) mod move_speed;
pub(crate) mod net_apply;
pub(crate) mod net_input;
#[cfg(all(feature = "motor", feature = "npc_ai_world"))]
pub(crate) mod npc_shot;
#[cfg(feature = "interp")]
pub(crate) mod own_command;
pub(crate) mod player_turn;
#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod posts;
pub(crate) mod receive;
#[cfg(all(feature = "motor", feature = "players", feature = "unlag"))]
mod rewind;
#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod ride_watch;
#[cfg(feature = "motor")]
pub(crate) mod send;
#[cfg(all(feature = "motor", feature = "players", feature = "unlag"))]
pub(crate) mod shot_turn;
#[cfg(all(feature = "motor", feature = "players", feature = "unlag"))]
pub(crate) mod shots;
pub(crate) mod surf_legs;
pub(crate) mod surf_turns;
mod toy_shots;
#[cfg(all(feature = "motor", feature = "players"))]
mod volume_visit;
#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod whole_turn;
