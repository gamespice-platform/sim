//! gs-npc-ai's per-tick code.
#[cfg(feature = "npc_ai_think")]
pub(crate) mod annotate;
#[cfg(any(feature = "npc_ai_sched", feature = "npc_ai_avoid"))]
mod clock;

#[cfg(feature = "npc_ai_avoid")]
mod avoid;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod character;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod events;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod game_leaf;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod leaves;
#[cfg(feature = "npc_ai_tree")]
pub(crate) mod machine;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod motion;
pub(crate) mod npc;
#[cfg(feature = "npc_ai_sched")]
mod sched;
#[cfg(feature = "npc_ai_think")]
mod soldier_leaf;
#[cfg(feature = "npc_ai_world")]
pub(crate) mod squad;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod steer_brain;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod tactics;
#[cfg(feature = "npc_ai_think")]
pub(crate) mod think;
#[cfg(feature = "npc_ai_tree")]
mod utility;
