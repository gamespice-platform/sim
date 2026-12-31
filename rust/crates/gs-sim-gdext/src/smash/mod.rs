//! Smash Copter's stand-ins: where they walk, whom they shoot and what they press, all of them in
//! one call a tick (`GSSimCopterMinds`).

mod minds;

#[cfg(all(
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd"
))]
pub(crate) mod game;
#[cfg(all(
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd"
))]
pub(crate) mod walk;
#[cfg(all(
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd"
))]
mod world;

#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
pub(crate) mod net;

#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
mod camera;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
mod held;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
mod frame;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
mod input;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
pub(crate) mod module;

#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd"
))]
mod cannon;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd"
))]
pub(crate) mod impacts;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd"
))]
mod specials;

#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
mod hud;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
mod ticker;
#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
mod heard;
