//! `GSSimGoals`: the achievement each player is nearest to and their unfiled playtime, for Fatal Contact's `fc_progress.gd`.

use godot::classes::{INode, Node};
use godot::prelude::*;
use gs_sim_rank::goals::{Goals, PlayClock};

use crate::names::{names, read};

names!(Names {
    attached = "_attached",
    flush_playtime = "_flush_playtime",
});

/// Goals first ([method add_goal]), then players; a stat is a small number of the caller's.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGoals {
    goals: Goals,
    clock: PlayClock,
}

#[godot_api]
impl GSSimGoals {
    #[constant]
    const API: i64 = 1;

    /// Adds goal [param index]: [param target] of [param stat]. The first added wins a tie.
    #[func]
    fn add_goal(&mut self, index: i64, stat: u16, target: f64) {
        crate::calls::hit("GSSimGoals.add_goal");
        self.goals.add_goal(index, stat.into(), target);
    }

    /// Seats a player with nothing held or earned.
    #[func]
    fn seat(&mut self, id: i64) {
        crate::calls::hit("GSSimGoals.seat");
        self.goals.seat(id);
    }

    #[func]
    fn unseat(&mut self, id: i64) {
        crate::calls::hit("GSSimGoals.unseat");
        self.goals.unseat(id);
    }

    /// What a player now holds of a stat.
    #[func]
    fn hold(&mut self, id: i64, stat: u16, value: f64) {
        crate::calls::hit("GSSimGoals.hold");
        self.goals.hold(id, stat.into(), value);
    }

    /// Goal [param index] is unlocked for a player.
    #[func]
    fn earn(&mut self, id: i64, index: i64) {
        crate::calls::hit("GSSimGoals.earn");
        self.goals.earn(id, index);
    }

    /// The nearest goal's index and the whole part of what is held of it; `(-1, 0)` for none.
    #[func]
    fn nearest(&self, id: i64) -> Vector2i {
        crate::calls::hit("GSSimGoals.nearest");
        let (index, held) = self.goals.nearest(id);
        Vector2i::new(index as i32, held as i32)
    }

    /// Writes a player's unfiled seconds, and starts counting them.
    #[func]
    fn set_played(&mut self, id: i64, seconds: f64) {
        crate::calls::hit("GSSimGoals.set_played");
        self.clock.set(id, seconds);
    }

    #[func]
    fn played(&self, id: i64) -> f64 {
        crate::calls::hit("GSSimGoals.played");
        self.clock.seconds(id)
    }

    /// Stops counting a player.
    #[func]
    fn stop(&mut self, id: i64) {
        crate::calls::hit("GSSimGoals.stop");
        self.clock.remove(id);
    }

    /// A node that counts every drawn frame for everybody while [param host] is `_attached`, and has it file
    /// (`_flush_playtime(id, false)`) each player who now holds a whole second. The host adds it under itself.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, host: Gd<Node>) -> Gd<Node> {
        crate::calls::hit("GSSimGoals.ticker");
        let mut made = GSSimGoalsTicker::new_alloc();
        made.bind_mut().of = Some((this, host));
        made.upcast()
    }

    /// Adds [param delta] to every player counted; the ids that hold a whole second.
    #[func]
    fn tick(&mut self, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimGoals.tick");
        PackedInt64Array::from(self.clock.tick(delta))
    }
}

/// The node of [method GSSimGoals.ticker].
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimGoalsTicker {
    of: Option<(Gd<GSSimGoals>, Gd<Node>)>,
    k: Names,
}

#[godot_api]
impl INode for GSSimGoalsTicker {
    fn process(&mut self, delta: f64) {
        let Some((goals, host)) = self
            .of
            .as_mut()
            .filter(|(_, host)| host.is_instance_valid())
        else {
            return;
        };
        if !read::<bool>(host, &self.k.attached) {
            return;
        }
        // Filing writes the clock back, so the goals are let go first.
        let due = goals.bind_mut().clock.tick(delta);
        for id in due {
            host.call(
                &self.k.flush_playtime,
                &[id.to_variant(), false.to_variant()],
            );
        }
    }
}
