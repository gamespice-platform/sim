//! `GSSimPackClock`: the physics tick of npc-bugged-up's `BugRuntime` and zz-historical-monsters' `ZhmRuntime`, the
//! NPC packs' own place to run without a game's spawner: this tick's prey, then the spawner's tick.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::Script;
use godot::prelude::*;

use crate::gs_npc::ticks;
use crate::names::{held, names, read};
use crate::prey::GSSimPrey;

names!(Keys {
    self_ticking,
    authoritative,
    spawner,
    perception = "_perception",
    prey,
    candidates_source,
    candidates = "_candidates",
    players,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Ticks the runtime it was made for while that has `self_ticking` and `authoritative` on.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimPackClock {
    of: Option<Ticked>,
    base: Base<Node>,
}

/// A runtime, `GSNpcSenses.Candidate` for rows of several factions, and the columns its prey is gathered in.
#[derive(Clone)]
struct Ticked {
    runtime: Gd<Node>,
    candidate: Gd<Script>,
    prey: Gd<GSSimPrey>,
}

#[godot_api]
impl GSSimPackClock {
    /// A clock for `runtime`, which adds it as its child.
    #[func]
    fn of(runtime: Gd<Node>, candidate: Gd<Script>) -> Gd<Node> {
        crate::calls::hit("GSSimPackClock.of");
        let mut clock = Self::new_alloc();
        clock.set_name("Clock");
        clock.bind_mut().of = Some(Ticked {
            runtime,
            candidate,
            prey: GSSimPrey::new_gd(),
        });
        clock.upcast()
    }

    /// Gives the runtime's spawner this tick's prey: from `candidates_source`, else the group `players`. A runtime
    /// with a `_candidates` of its own is asked for the list instead.
    #[func(gd_self)]
    fn feed(this: Gd<Self>) {
        crate::calls::hit("GSSimPackClock.feed");
        let of = this.bind().of.clone();
        if let Some(of) = of.filter(|of| of.runtime.is_instance_valid()) {
            KEYS.with(|k| of.feed(k));
        }
    }
}

#[godot_api]
impl INode for GSSimPackClock {
    fn physics_process(&mut self, delta: f64) {
        let of = self.of.clone();
        let Some(of) = of.filter(|of| of.runtime.is_instance_valid()) else {
            return;
        };
        // A brain or a listener may come back to this node through the runtime's `feed_candidates`.
        let _free = self.base_mut();
        KEYS.with(|k| {
            if !read::<bool>(&of.runtime, &k.self_ticking)
                || !read::<bool>(&of.runtime, &k.authoritative)
            {
                return;
            }
            if let Some(spawner) = of.feed(k) {
                ticks::tick(&spawner, delta);
            }
        });
    }
}

impl Ticked {
    /// Feeds the spawner and answers it.
    fn feed(&self, k: &Keys) -> Option<Gd<Object>> {
        let spawner = held::<Object>(&self.runtime, &k.spawner)?;
        let mut runtime = self.runtime.clone();
        if runtime.has_method(&k.candidates) {
            if let Ok(list) = runtime.call(&k.candidates, &[]).try_to::<AnyArray>() {
                ticks::set_list(&spawner, &list);
            }
            return Some(spawner);
        }
        let prey = held::<Object>(&spawner, &k.perception)
            .and_then(|perception| held::<Object>(&perception, &k.prey));
        let Some(prey) = prey else {
            return Some(spawner);
        };
        let source = runtime
            .get(&k.candidates_source)
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid);
        match source {
            Some(source) => {
                if let Ok(list) = source.call(&[]).try_to::<AnyArray>() {
                    GSSimPrey::feed(self.prey.clone(), prey, list, self.candidate.clone());
                }
            }
            None => {
                let tree = runtime.is_inside_tree().then(|| runtime.get_tree());
                GSSimPrey::feed_group(self.prey.clone(), prey, tree, k.players.clone());
            }
        }
        Some(spawner)
    }
}
