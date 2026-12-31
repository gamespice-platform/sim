//! What gs-npc's scripts still did per query, per NPC or per graph element, taken over whole. The state stays the
//! scripts' fields.

pub(crate) mod data;
pub(crate) mod graph;
#[cfg(feature = "npc_limbs")]
mod limbs;
pub(crate) mod prune;
pub(crate) mod spawner;
