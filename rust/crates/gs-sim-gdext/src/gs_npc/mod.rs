//! gs-npc's own passes: what every NPC senses, whose turn it is to think, and one brain's turn.

#[cfg(feature = "npc_ai_think")]
pub(crate) mod brains;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod director;
mod reach;
mod sense;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod ticks;
#[cfg(feature = "npc_ai_think")]
mod turns;
