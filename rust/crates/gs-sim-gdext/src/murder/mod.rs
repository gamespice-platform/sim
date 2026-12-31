//! Murder Mystery's stand-ins: what they notice, whom they trust, where they walk and what they do
//! about doors, all of them in one call a tick (`GSSimMurderMinds`).

#[cfg(feature = "net_bits")]
mod client_frame;
mod doors;
mod gather;
mod guns;
mod hand;
mod minds;
mod minds_run;
#[cfg(feature = "net_bits")]
pub(crate) mod net;
mod roles;
pub(crate) mod tick;
mod walk;
mod world;
