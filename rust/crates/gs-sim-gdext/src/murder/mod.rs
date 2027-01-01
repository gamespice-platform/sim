//! Murder Mystery's stand-ins: what they notice, whom they trust, where they walk and what they do
//! about doors, all of them in one call a tick (`GSSimMurderMinds`).

pub(crate) mod attack;
mod body;
#[cfg(feature = "net_bits")]
mod client_effects;
#[cfg(feature = "net_bits")]
mod client_frame;
mod clock;
mod doors;
mod gather;
mod guns;
mod hand;
#[cfg(feature = "figure")]
mod killcam;
mod minds;
mod minds_run;
#[cfg(feature = "net_bits")]
pub(crate) mod net;
#[cfg(feature = "net_bits")]
mod player;
mod roles;
#[cfg(feature = "net_bits")]
mod shot_view;
pub(crate) mod tick;
mod walk;
mod world;
