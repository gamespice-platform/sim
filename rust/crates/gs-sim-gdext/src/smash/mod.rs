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
