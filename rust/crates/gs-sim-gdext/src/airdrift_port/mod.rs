//! game-airdrift's tick code ported on rust-all.

mod board;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "zones",
    feature = "arms",
    feature = "net_bits",
    feature = "predict",
    feature = "figure"
))]
mod client;
pub(crate) mod course;
mod crew;
mod drops;
mod keys;
mod pass_through;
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
mod positions;
pub(crate) mod kits;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "figure"
))]
mod killcam_body;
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
mod harm;
mod hud;
#[cfg(all(feature = "hull_view", feature = "net_core"))]
pub(crate) mod hulls;
mod killer_screen;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "zones",
    feature = "arms",
    feature = "net_bits",
    feature = "predict",
    feature = "figure"
))]
mod input;
#[cfg(all(feature = "net_bits", feature = "killview"))]
mod module;
mod nav_graph;
mod nav_step;
mod present;
mod rides;
mod tails;
mod turn;
