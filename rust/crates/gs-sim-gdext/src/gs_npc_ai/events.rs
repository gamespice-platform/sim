//! Hooks for the shared AI brain. A brain's own damage and death hooks
//! still run where it supplies them, with its context and body intact.
use super::leaves::GSSimNpcAiLeaves;
use crate::{game_frame::obj, stock::Stock};
use godot::prelude::*;
type Obj = Gd<Object>;
static AI: Stock = Stock::new(
    "gs_npc_ai_brain.gd",
    &[
        "damaged",
        "_hurt_by",
        "_npc_damaged",
        "_sched",
        "_npc_died",
        "_npc_unbound",
    ],
);
static ZOMBIE: Stock = Stock::new("zz_zombie_brain.gd", &["_npc_died", "body"]);
static BASE: Stock = Stock::new(
    "gs_npc_brain.gd",
    &[
        "damaged",
        "died",
        "unbind",
        "_npc_damaged",
        "_npc_died",
        "_npc_unbound",
    ],
);

fn scheduler(brain: &Obj, release: bool) {
    let sched = if release {
        obj(brain, "scheduler")
    } else if AI.own(brain) & 8 != 0 {
        brain.clone().call("_sched", &[]).try_to().ok()
    } else {
        super::think::schedule(brain)
    };
    let Some(mut sched) = sched else { return };
    #[cfg(feature = "npc_ai_sched")]
    {
        static SCHED: Stock = Stock::new("gs_npc_ai_scheduler.gd", &["wake", "unregister"]);
        if SCHED.extends(&sched) && SCHED.own(&sched) == 0 {
            let Ok(walk) = sched
                .get("_walk")
                .try_to::<Gd<super::sched::GSSimNpcAiSched>>()
            else {
                return;
            };
            if release {
                walk.bind().unregister(brain.clone());
            } else if obj(&sched, "config").is_some_and(|config| config.get("enabled").booleanize())
            {
                walk.bind().wake(brain.clone());
            }
            return;
        }
    }
    sched.call(if release { "unregister" } else { "wake" }, vslice![*brain]);
}

fn leave(brain: &Obj) {
    let Some(mut squad) = obj(brain, "squad") else {
        return;
    };
    #[cfg(feature = "npc_ai_world")]
    {
        static SQUAD: Stock = Stock::new("gs_npc_ai_squad.gd", &["leave"]);
        if SQUAD.extends(&squad)
            && SQUAD.own(&squad) == 0
            && let Some(mut native) = super::think::squad_native(&squad)
        {
            native.bind_mut().leave(Some(brain.clone()));
            return;
        }
    }
    squad.call("leave", vslice![*brain]);
}

fn damaged_ai(brain: &mut Obj, amount: f64, by: &StringName) {
    if AI.own(brain) & 2 != 0 {
        brain.call("_hurt_by", vslice![*by, amount]);
    } else {
        super::leaves::hurt(brain, by, amount);
    }
    scheduler(brain, false);
    if AI.own(brain) & 4 != 0 {
        brain.call("_npc_damaged", vslice![amount, *by]);
    }
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "crowd",
        feature = "threat",
        feature = "brain"
    ))]
    crate::zz::pack_brain::hurt(brain, amount, by);
}

pub(crate) fn damaged(brain: &mut Obj, amount: f64, by: &StringName) {
    if AI.extends(brain) && AI.own(brain) & 1 == 0 {
        damaged_ai(brain, amount, by);
    } else if !BASE.extends(brain) || BASE.own(brain) & 1 != 0 {
        brain.call("damaged", vslice![amount, *by]);
    } else if BASE.own(brain) & 8 != 0 {
        brain.call("_npc_damaged", vslice![amount, *by]);
    }
}

fn died_ai(brain: &Obj) {
    if let Some(mut tree) = obj(brain, "tree")
        && tree.get("is_running").booleanize()
    {
        tree.call("abort", vslice![brain.get("context")]);
    }
    leave(brain);
}

pub(crate) fn died(brain: &mut Obj, by: &StringName) {
    if !BASE.extends(brain) || BASE.own(brain) & 2 != 0 {
        brain.call("died", vslice![*by]);
        return;
    }
    if ZOMBIE.extends(brain) && ZOMBIE.own(brain) == 0 {
        died_ai(brain);
        if let Some(mut body) = obj(brain, "npc").and_then(|npc| obj(&npc, "node")) {
            body.set("anim", &18i64.to_variant());
            body.set("wish", &Vector3::ZERO.to_variant());
        }
    } else if AI.extends(brain) && AI.own(brain) & 16 == 0 {
        died_ai(brain);
    } else if BASE.own(brain) & 16 != 0 {
        brain.call("_npc_died", vslice![*by]);
    }
}

fn unbound_ai(brain: &mut Obj) {
    scheduler(brain, true);
    brain.set("scheduler", &Variant::nil());
    brain.set("_sched_probe", &(1i64 << 30).to_variant());
    if let Some(mut context) = obj(brain, "context") {
        context.set("brain", &Variant::nil());
        context.set("agent", &Variant::nil());
    }
    brain.set("context", &Variant::nil());
    if let Some(mut walker) = obj(brain, "_tree_walker") {
        let native = obj(&walker, "_walk")
            .and_then(|w| w.try_cast::<crate::npc_ai_tree::GSSimNpcAiTree>().ok());
        match native.filter(|_| super::think::WALKER.own(&walker) & 2 == 0) {
            Some(native) => native.bind().release(),
            None => {
                walker.call("release", &[]);
            }
        }
    }
    for field in [
        "tree",
        "machine",
        "blackboard",
        "skill",
        "memory",
        "sounds",
        "heatmap",
    ] {
        brain.set(field, &Variant::nil());
    }
    leave(brain);
    brain.set("squad", &Variant::nil());
}

pub(crate) fn unbind(brain: &mut Obj) {
    if !BASE.extends(brain) || BASE.own(brain) & 4 != 0 {
        brain.call("unbind", &[]);
        return;
    }
    if AI.extends(brain) && AI.own(brain) & 32 == 0 {
        unbound_ai(brain);
    } else if BASE.own(brain) & 32 != 0 {
        brain.call("_npc_unbound", &[]);
    }
    for field in ["npc", "director", "path"] {
        brain.set(field, &Variant::nil());
    }
    brain.set("_steer_slot", &(-1i64).to_variant());
}

#[godot_api(secondary)]
impl GSSimNpcAiLeaves {
    #[func]
    fn damaged(mut brain: Obj, amount: f64, by: StringName) {
        damaged_ai(&mut brain, amount, &by);
    }
    #[func]
    fn died(brain: Obj) {
        died_ai(&brain);
    }
    #[func]
    fn unbound(mut brain: Obj) {
        unbound_ai(&mut brain);
    }
}
