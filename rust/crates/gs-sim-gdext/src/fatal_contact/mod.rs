//! Fatal Contact's own tick work, over the game's script objects.

mod late_fires;
mod net_apply;
mod net_input;
pub(crate) mod player_turn;
#[cfg(all(feature = "motor", feature = "players", feature = "unlag"))]
mod rewind;
mod shot_turn;
pub(crate) mod surf_legs;
mod toy_shots;
