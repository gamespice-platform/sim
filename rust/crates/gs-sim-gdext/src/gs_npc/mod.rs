//! gs-npc's own passes: what every NPC senses, whose turn it is to think, and one brain's turn.

#[cfg(feature = "npc_ai_think")]
pub(crate) mod brains;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod director;
#[cfg(feature = "npc_ai_think")]
mod drive;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod events;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod paths;
pub(crate) mod reach;
#[cfg(all(feature = "navbuild", feature = "npc_ai_think"))]
pub(crate) mod search;
mod sense;
pub(crate) use sense::GSSimNpcSenses;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod spawning;
#[cfg(feature = "npc_ai_think")]
mod steps;
#[cfg(feature = "npc_ai_think")]
mod sync;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod ticks;
#[cfg(feature = "npc_ai_think")]
mod turns;
