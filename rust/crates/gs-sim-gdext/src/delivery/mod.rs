//! mg-dangerous-delivery's own tick: the trucks on the road, the ones roaming the depot, the boulders and the
//! liquid in a tank.

mod action;
mod boulder;
mod choice;
mod controls;
pub(crate) mod drive;
mod frame;
pub(crate) mod game;
pub(crate) mod hazards;
mod hud;
mod input;
pub(crate) mod module;
#[cfg(all(feature = "net_core", feature = "net_bits"))]
pub(crate) mod net;
mod nodes;
mod skill;
pub(crate) mod slosh;
pub(crate) mod sound;
pub(crate) mod stand_in;
pub(crate) mod tick;
mod traffic;
mod trip;
pub(crate) mod view;
mod weather;
