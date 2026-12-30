//! Fatal Contact's own tick work, over the game's script objects.

#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod demo_stats;
#[cfg(all(feature = "motor", feature = "players"))]
pub(crate) mod gun_orders;
#[cfg(all(feature = "motor", feature = "players"))]
mod gun_turns;
mod late_fires;
pub(crate) mod move_speed;
mod net_apply;
mod net_input;
#[cfg(feature = "interp")]
mod own_command;
pub(crate) mod player_turn;
#[cfg(all(feature = "motor", feature = "players"))]
mod posts;
mod receive;
#[cfg(all(feature = "motor", feature = "players", feature = "unlag"))]
mod rewind;
#[cfg(all(feature = "motor", feature = "players"))]
mod ride_watch;
#[cfg(all(feature = "motor", feature = "players", feature = "unlag"))]
mod shot_turn;
#[cfg(all(feature = "motor", feature = "players", feature = "unlag"))]
mod shots;
pub(crate) mod surf_legs;
pub(crate) mod surf_turns;
mod toy_shots;
#[cfg(all(feature = "motor", feature = "players"))]
mod volume_visit;
#[cfg(all(feature = "motor", feature = "players"))]
mod whole_turn;
