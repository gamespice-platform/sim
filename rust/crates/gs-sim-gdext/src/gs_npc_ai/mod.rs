//! gs-npc-ai's per-tick code.

#[cfg(feature = "npc_ai_avoid")]
mod avoid;
#[cfg(feature = "npc_ai_tree")]
mod machine;
pub(crate) mod npc;
#[cfg(feature = "npc_ai_sched")]
mod sched;
#[cfg(feature = "npc_ai_world")]
mod squad;
#[cfg(feature = "npc_ai_tree")]
mod utility;
