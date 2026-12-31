//! game-airdrift's tick code ported on rust-all.

mod crew;
pub(crate) mod feet;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "zones",
    feature = "arms"
))]
pub(crate) mod game;
mod hands;
mod nav_graph;
mod present;
mod rides;
mod tails;
mod turn;
