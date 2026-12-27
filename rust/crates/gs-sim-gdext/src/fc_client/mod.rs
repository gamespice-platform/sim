//! Fatal Contact's client side: what a present, a camera or a view of that game runs per frame or per body. Script
//! members are reached by name, so nothing here needs the game's scripts to load.

#[cfg(feature = "remote_render")]
pub(crate) mod crowd;
pub(crate) mod figure;
#[cfg(feature = "remote_render")]
pub(crate) mod held;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present"
))]
pub(crate) mod own_view;
#[cfg(feature = "remote_render")]
pub(crate) mod view;
