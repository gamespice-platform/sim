//! `GSSimMarkCrowd`: the bullet marks of every shooter that has joined, aged in one call a frame. A mark outlives every
//! other effect by seconds, so most shooters are awake for their marks alone; joined, they sleep and only a shooter
//! whose marks ended is called back.

use godot::classes::Node;
use godot::prelude::*;

use crate::shot_effects::GSSimShotEffects;

struct Member {
    id: i64,
    shooter: Gd<Node>,
    effects: Gd<GSSimShotEffects>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMarkCrowd {
    members: Vec<Member>,
}

#[godot_api]
impl GSSimMarkCrowd {
    /// Steps [param effects]' marks from the next [method advance] on, for [param shooter]. Again replaces the effects.
    #[func]
    fn join(&mut self, shooter: Gd<Node>, effects: Gd<GSSimShotEffects>) {
        crate::calls::hit("GSSimMarkCrowd.join");
        let id = shooter.instance_id().to_i64();
        self.members.retain(|m| m.id != id);
        self.members.push(Member {
            id,
            shooter,
            effects,
        });
    }

    /// Lets the shooter of instance [param id] go: its marks are its own to step again.
    #[func]
    fn leave(&mut self, id: i64) {
        crate::calls::hit("GSSimMarkCrowd.leave");
        self.members.retain(|m| m.id != id);
    }

    /// Lets every shooter go. Returns their instance ids.
    #[func]
    fn leave_all(&mut self) -> PackedInt64Array {
        crate::calls::hit("GSSimMarkCrowd.leave_all");
        self.members.drain(..).map(|m| m.id).collect()
    }

    /// How many shooters have joined.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimMarkCrowd.count");
        self.members.len() as i64
    }

    /// Ages every joined shooter's marks by [param delta] as `GSSimShotEffects.advance_marks` does. A shooter that may
    /// not process (paused, disabled, out of the tree) keeps its marks as they are; a freed one is dropped. Returns
    /// (instance id, marks done from the oldest) for each shooter with marks done or none left.
    #[func]
    fn advance(&mut self, delta: f64, life: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimMarkCrowd.advance");
        let mut out = PackedInt64Array::new();
        self.members.retain_mut(|m| {
            if !m.shooter.is_instance_valid() {
                return false;
            }
            if !m.shooter.is_inside_tree() || !m.shooter.can_process() {
                return true;
            }
            let mut effects = m.effects.bind_mut();
            let done = effects.age_marks(delta, life);
            if done > 0 || !effects.has_marks() {
                out.push(m.id);
                out.push(done as i64);
            }
            true
        });
        out
    }
}
