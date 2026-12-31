//! `GSSimBugBrain`: the states of npc-bugged-up's `bug_brain.gd`.

use godot::prelude::*;

use super::{KEYS, Link, Mind, TRACKING, flat, number, victims};
use crate::any_dict;
use crate::gs_npc_ai::{motion, npc};
use crate::names::{names, read, write};
use crate::stock::Stock;

names!(BugKeys {
    bug_hit,
    bug_status,
    bug_targets,
    next_attack = "_next_attack",
    set_action = "_set_action",
    species,
});

thread_local! {
    static BUG: BugKeys = BugKeys::default();
}

const SET_ACTION: u32 = 1;
const HOST: u32 = 1 << 1;

static BRAIN: Stock = Stock::new("bug_brain.gd", &["_set_action", "_host"]);

/// How far above or below an attack still reaches.
const REACH_HEIGHT: f32 = 3.0;
/// How squarely somebody further than half a metre must be faced to be hit.
const CONE: f32 = 0.2;

/// One bug's mind. Its methods are the state machine's callables; each takes the machine's context.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBugBrain {
    link: Link,
}

fn act(m: &Mind, action: i64) {
    if BRAIN.own(&m.b) & SET_ACTION != 0 {
        BUG.with(|k| m.b.clone().call(&k.set_action, &[action.to_variant()]));
    } else if let Some(mut body) = m.node() {
        KEYS.with(|k| write(&mut body, &k.action, action));
    }
}

#[godot_api]
impl GSSimBugBrain {
    /// The brain it thinks for and that species' settings.
    #[func]
    fn bind(&self, brain: Gd<Object>, cfg: AnyDictionary) {
        crate::calls::hit("GSSimBugBrain.bind");
        self.link.bind(&brain, any_dict::read(cfg));
    }

    #[func]
    fn has_prey(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimBugBrain.has_prey");
        self.link.mind().is_some_and(|m| npc::has_target(&m.npc))
    }

    #[func]
    fn no_prey(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimBugBrain.no_prey");
        !self.link.mind().is_some_and(|m| npc::has_target(&m.npc))
    }

    #[func]
    fn can_attack(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimBugBrain.can_attack");
        self.link.mind().is_some_and(|m| {
            m.now() >= BUG.with(|k| read::<f64>(&m.b, &k.next_attack))
                && npc::has_target(&m.npc)
                && m.distance() <= number(&self.link.group("attack"), "reach", 1.7)
        })
    }

    #[func]
    fn enter_attack(&self, _context: Variant) {
        let Some(m) = self.link.mind() else { return };
        let mut brain = m.b.clone();
        brain.set("_landed", &false.to_variant());
        let count = brain.get("attacks_started").to::<i64>() + 1;
        brain.set("attacks_started", &count.to_variant());
        act(&m, 3);
        motion::halt(&m.b);
        m.face_target();
    }

    #[func]
    fn exit_attack(&self, _context: Variant) {
        if let Some(m) = self.link.mind() {
            act(&m, -1);
        }
    }

    #[func]
    fn tick_idle(&self, _context: Variant) {
        crate::calls::hit("GSSimBugBrain.tick_idle");
        if let Some(m) = self.link.mind() {
            act(&m, -1);
            m.go_back(self.link.setting("walk_speed", 2.6));
        }
    }

    #[func]
    fn tick_hunt(&self, _context: Variant) {
        crate::calls::hit("GSSimBugBrain.tick_hunt");
        let Some(m) = self.link.mind() else {
            return;
        };
        act(&m, -1);
        if npc::has_target(&m.npc) {
            m.chase(
                self.link.setting("walk_speed", 2.6),
                self.link.setting("run_speed", 5.0),
                1.0,
            );
        }
    }

    /// Holds still facing the target until [param windup], then bites once what is in front of it.
    #[func]
    fn tick_attack(&self, _context: Variant, windup: f64) {
        crate::calls::hit("GSSimBugBrain.tick_attack");
        let Some(m) = self.link.mind() else {
            return;
        };
        motion::halt(&m.b);
        let t = m.elapsed();
        if t < windup * TRACKING {
            m.face_target();
        }
        if t < windup || KEYS.with(|k| read::<bool>(&m.b, &k.landed)) {
            return;
        }
        let attack = self.link.group("attack");
        let next = m.now() + number(&attack, "interval", 1.0);
        KEYS.with(|k| write(&mut m.b.clone(), &k.landed, true));
        BUG.with(|k| write(&mut m.b.clone(), &k.next_attack, next));
        bite(&m, &attack);
    }
}

fn bite(m: &Mind, attack: &VarDictionary) {
    BUG.with(|k| {
        let Some(mut host) = m.host(BRAIN.own(&m.b) & HOST != 0) else {
            return;
        };
        if !host.has_method(&k.bug_targets) {
            return;
        }
        let rows = host
            .call(&k.bug_targets, &[])
            .try_to::<AnyArray>()
            .map(any_dict::array)
            .unwrap_or_default();
        let reach = number(attack, "reach", 1.7) + 0.5;
        let damage = number(attack, "damage", 8.0);
        let kind = if read::<StringName>(&m.b, &k.species) == "ant" {
            "bite"
        } else {
            "sting"
        };
        let kind = StringName::from(kind);
        let status = attack
            .get("status")
            .and_then(|v| v.try_to_relaxed::<StringName>().ok())
            .filter(|_| host.has_method(&k.bug_status));
        let seconds = number(attack, "status_seconds", 3.0);
        let forward = flat(m.forward()).normalized_or_zero();
        for victim in victims(&rows) {
            let way = victim.at - m.at;
            let far = motion::flat_length(way);
            if far > reach || way.y.abs() > REACH_HEIGHT {
                continue;
            }
            let dir = flat(way).normalized_or_zero();
            if far > 0.5 && forward.dot(dir) < CONE {
                continue;
            }
            if host.has_method(&k.bug_hit) {
                let info = vdict! { "impulse" => dir * 2.0, "source" => m.at };
                host.call(
                    &k.bug_hit,
                    &[
                        m.npc.to_variant(),
                        victim.id.to_variant(),
                        damage.to_variant(),
                        kind.to_variant(),
                        info.to_variant(),
                    ],
                );
            }
            if let Some(status) = &status {
                let info = vdict! { "source" => m.at };
                host.call(
                    &k.bug_status,
                    &[
                        victim.id.to_variant(),
                        status.to_variant(),
                        seconds.to_variant(),
                        info.to_variant(),
                    ],
                );
            }
        }
    });
}
