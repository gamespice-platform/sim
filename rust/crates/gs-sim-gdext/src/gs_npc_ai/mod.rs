//! gs-npc-ai's per-tick code.

#[cfg(feature = "npc_ai_avoid")]
mod avoid;
pub(crate) mod npc;
#[cfg(feature = "npc_ai_sched")]
mod sched;
