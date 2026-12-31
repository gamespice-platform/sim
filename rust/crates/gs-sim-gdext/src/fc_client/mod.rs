//! Fatal Contact's client side: what a present, a camera or a view of that game runs per frame or per body. Script
//! members are reached by name, so nothing here needs the game's scripts to load.

#[cfg(all(feature = "remote_render", feature = "vehicle"))]
pub(crate) mod arms;
#[cfg(feature = "remote_render")]
pub(crate) mod client_loop;
#[cfg(feature = "remote_render")]
pub(crate) mod crowd;
pub(crate) mod figure;
pub(crate) mod fire_keys;
#[cfg(feature = "remote_render")]
pub(crate) mod held;
pub(crate) mod jail;
#[cfg(all(feature = "remote_render", feature = "vehicle"))]
pub(crate) mod kill_screen;
#[cfg(feature = "remote_render")]
pub(crate) mod killcam;
pub(crate) mod offline_bots;
#[cfg(feature = "remote_render")]
pub(crate) mod own_view;
#[cfg(feature = "remote_render")]
pub(crate) mod pickup_panel;
pub(crate) mod recoil;
#[cfg(feature = "remote_render")]
pub(crate) mod spectator;
#[cfg(feature = "remote_render")]
mod tag_rules;
#[cfg(feature = "present")]
pub(crate) mod touch;
#[cfg(feature = "remote_render")]
mod touch_asks;
#[cfg(feature = "remote_render")]
pub(crate) mod view;
#[cfg(feature = "remote_render")]
pub(crate) mod view_model;
#[cfg(feature = "remote_render")]
mod view_tags;
#[cfg(feature = "remote_render")]
pub(crate) mod views;
