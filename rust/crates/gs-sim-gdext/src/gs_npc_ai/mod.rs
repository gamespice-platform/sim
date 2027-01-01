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
mod melee_leaf;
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

/// One tick of a `GSNpcAiScheduler` a game drives itself. A scheduler of a game's own class is asked in script.
#[cfg(feature = "npc_ai_sched")]
pub(crate) fn scheduler_tick(
    scheduler: &mut godot::prelude::Gd<godot::prelude::Object>,
    delta: f64,
) {
    use godot::prelude::*;
    static SCHED: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_ai_scheduler.gd", &["advance"]);
    if !SCHED.extends(scheduler) || SCHED.own(scheduler) != 0 {
        scheduler.call("advance", &[delta.to_variant()]);
    } else if let Ok(gate) = scheduler
        .get("_walk")
        .try_to::<Gd<sched::GSSimNpcAiSched>>()
    {
        gate.bind().advance(delta);
    }
}
