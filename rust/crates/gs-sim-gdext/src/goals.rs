//! `GSSimGoals`: the achievement each player is nearest to and their unfiled playtime, for Fatal Contact's `fc_progress.gd`.

use godot::classes::{INode, Node};
use godot::prelude::*;
use gs_sim_rank::goals::{Goals, PlayClock};

use crate::names::{names, read, read_dict};

names!(Names {
    attached = "_attached",
    flush_playtime = "_flush_playtime",
    ids = "_ids",
    goals = "_goals",
    stats,
    seats = "_seats",
    achievements,
    players = "_players",
    values,
    game = "_game",
    challenge,
    challenge_value,
    refresh_challenge,
});

/// Player ids from here up are bots, who have no goals (`FcProgress.BOT_SESSION_BASE`).
const BOT_SESSION_BASE: i64 = 900_000_000;

type Obj = Gd<Object>;

/// An object property, `None` for null and for one that was freed.
fn object(of: &Obj, name: &StringName) -> Option<Obj> {
    crate::names::alive::<Object>(of, name)
}

/// Goals first ([method add_goal]), then players; a stat is a small number of the caller's.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGoals {
    goals: Goals,
    clock: PlayClock,
    k: Names,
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

    /// `GSStatsTracker.recorded`, bound to [param host] (`fc_progress.gd`): the stat's new lifetime value is held and the
    /// player's challenge bar follows. A player whose progress is not the one seated goes through `refresh_challenge`.
    #[func(gd_self)]
    fn recorded(
        mut this: Gd<Self>,
        player: StringName,
        stat: StringName,
        _value: f64,
        host: Gd<Object>,
    ) {
        crate::calls::hit("GSSimGoals.recorded");
        let mut host = host;
        let key = GString::from(&player).to_variant();
        let (id, nearest) = {
            let goals = this.bind();
            let k = &goals.k;
            let id = read_dict(&host, &k.ids)
                .get(&key)
                .and_then(|id| id.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            if id == 0 || id >= BOT_SESSION_BASE {
                return;
            }
            let Some(table) = object(&host, &k.goals) else {
                return;
            };
            let Some(index) = read_dict(&table, &k.stats)
                .get(&stat.to_variant())
                .and_then(|index| index.try_to::<u16>().ok())
            else {
                return;
            };
            let Some(progress) = object(&host, &k.achievements)
                .and_then(|a| read_dict(&a, &k.players).get(&key))
                .filter(|progress| !progress.is_nil())
            else {
                return;
            };
            let seated = read_dict(&table, &k.seats).get(&id.to_variant());
            if seated.as_ref() == Some(&progress) {
                let held = progress
                    .try_to::<Obj>()
                    .ok()
                    .and_then(|progress| read_dict(&progress, &k.values).get(&stat.to_variant()))
                    .map_or(0.0, |v| crate::game_frame::float(&v));
                (id, Some((index, held)))
            } else {
                (id, None)
            }
        };
        let Some((index, held)) = nearest else {
            let refresh = this.bind().k.refresh_challenge.clone();
            host.call(&refresh, &[id.to_variant()]);
            return;
        };
        let (goal, whole) = {
            let mut goals = this.bind_mut();
            goals.goals.hold(id, index.into(), held);
            goals.goals.nearest(id)
        };
        let goals = this.bind();
        let k = &goals.k;
        let shown = object(&host, &k.game)
            .and_then(|game| read_dict(&game, &k.players).get(&id.to_variant()))
            .and_then(|player| player.try_to::<Option<Obj>>().ok().flatten())
            .filter(|player| player.is_instance_valid());
        if let Some(mut player) = shown {
            // `as i32` first: the same cut `nearest` makes.
            crate::names::write(&mut player, &k.challenge, i64::from(goal as i32));
            crate::names::write(&mut player, &k.challenge_value, i64::from(whole as i32));
        }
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
