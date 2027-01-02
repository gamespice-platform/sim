//! Each service owns a child that runs in the engine's physics order.
//! Keep the parent service's priority and its current auto-advance switch.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::Node;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimNpcAiClock {
    owner: Option<Gd<Node>>,
    scheduler: bool,
    base: Base<Node>,
}

fn install(owner: Gd<Node>, scheduler: bool) -> Gd<Node> {
    let mut clock = GSSimNpcAiClock::new_alloc();
    clock.set_name("NativeClock");
    clock.set_physics_process_priority(owner.get_physics_process_priority());
    let mut state = clock.bind_mut();
    state.owner = Some(owner);
    state.scheduler = scheduler;
    drop(state);
    clock.upcast()
}

#[godot_api]
impl GSSimNpcAiClock {
    #[cfg(feature = "npc_ai_sched")]
    #[func]
    fn scheduler(owner: Gd<Node>) -> Gd<Node> {
        install(owner, true)
    }
    #[cfg(feature = "npc_ai_avoid")]
    #[func]
    fn avoidance(owner: Gd<Node>) -> Gd<Node> {
        install(owner, false)
    }
}

#[godot_api]
impl INode for GSSimNpcAiClock {
    fn physics_process(&mut self, delta: f64) {
        let Some(mut owner) = self.owner.clone().filter(|owner| owner.is_instance_valid()) else {
            return;
        };
        if !owner.get("auto_advance").booleanize() {
            return;
        }
        let priority = owner.get_physics_process_priority();
        if self.base().get_physics_process_priority() != priority {
            self.base_mut().set_physics_process_priority(priority);
        }
        let scheduler = self.scheduler;
        let _free = self.base_mut();
        static SCHED: crate::stock::Stock =
            crate::stock::Stock::new("gs_npc_ai_scheduler.gd", &["advance"]);
        static AVOID: crate::stock::Stock =
            crate::stock::Stock::new("gs_npc_ai_avoidance.gd", &["advance"]);
        let stock = if scheduler { &SCHED } else { &AVOID };
        if stock.own(&owner) != 0 {
            owner.call("advance", vslice![delta]);
            return;
        }
        #[cfg(feature = "npc_ai_sched")]
        if scheduler
            && let Ok(gate) = owner
                .get("_walk")
                .try_to::<Gd<super::sched::GSSimNpcAiSched>>()
        {
            gate.bind().advance(delta);
        }
        #[cfg(feature = "npc_ai_avoid")]
        if !scheduler {
            super::avoid::GSSimNpcAiAvoid::step_frame(owner.upcast(), delta);
        }
    }
}
