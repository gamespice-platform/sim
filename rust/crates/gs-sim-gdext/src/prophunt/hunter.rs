//! How a hunter hunts: chases what it knows for a prop, shoots what it doubts, walks its search.

use super::gather::{Names, Obj, Who, gv, v3, val};
use super::minds::{FIRE, Goal, Mind, Press, Scene, Test, take_search};
use crate::roster_tick::field;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_brain::aim;
use gs_sim_math::Vec3;
use gs_sim_seek::{Hunter, Prop, Rules, SUSPECT_AT, Seek, Sensed, Taunt};

/// How long one test of a suspect lasts, and how long until the next, in seconds.
const TEST_SECONDS: f64 = 1.1;
const TEST_GAP: f64 = 4.0;
/// What the aim calls a piece of furniture, which has no entity.
const FURNITURE_TARGET: i64 = -7;
/// How long one place is worth walking to, in seconds.
const GOAL_SECONDS: f64 = 25.0;

/// A taunt somebody made: where, when and its number.
pub(super) struct Heard {
    at: Vec3,
    t: f64,
    n: i64,
}

/// What every hunter's turn is given.
pub(super) struct Shared<'a> {
    pub(super) claimed: &'a [Vec3],
    pub(super) taunts: &'a [Heard],
    pub(super) sensed: &'a Sensed,
}

/// How full somebody's standing-still meter is (gs-props' `GSPropTaunts.meter`), 0 to 1.
pub(super) fn meter(k: &Names, script: &Obj, id: &str, now: f64) -> f64 {
    let clocks = field::<Obj>(script, &k.game).and_then(|game| field::<Obj>(&game, &k.taunts));
    let Some(clocks) = clocks else { return 0.0 };
    let after: f64 = field(&clocks, &k.auto_after).unwrap_or(0.0);
    let since = field::<AnyDictionary>(&clocks, &k._state)
        .and_then(|rows| rows.get(&StringName::from(id).to_variant()))
        .and_then(|row| row.try_to::<AnyDictionary>().ok())
        .and_then(|row| val::<f64>(&row, "since"));
    match since {
        Some(since) if after > 0.0 => ((now - since) / after).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

pub(super) fn taunts(k: &Names, script: &Obj, since: f64) -> Vec<Heard> {
    let Some(rows) = field::<AnyArray>(script, &k._taunts) else {
        return Vec::new();
    };
    rows.iter_shared()
        .filter_map(|row| {
            let row = row.try_to::<AnyDictionary>().ok()?;
            Some(Heard {
                at: v3(val::<Vector3>(&row, "at")?),
                t: val(&row, "t")?,
                n: val(&row, "n")?,
            })
        })
        .filter(|h| h.t >= since)
        .collect()
}

/// Little health left: it wastes none on a guess.
fn careful(me: &Who) -> bool {
    me.max_health > 0.0 && me.health < me.max_health * 0.4
}

fn remembering(mind: &Mind, now: f64, memory: f64) -> bool {
    !mind.prey.is_empty() && now - mind.prey_seen_at < memory + 2.0
}

fn holding(mind: &Mind, careful: bool, now: f64) -> bool {
    mind.test
        .as_ref()
        .is_some_and(|t| now - t.since < TEST_SECONDS && !(careful && t.odd < SUSPECT_AT))
}

fn up(by: f64) -> Vec3 {
    Vec3::new(0.0, by as f32, 0.0)
}

/// Everybody's senses in one batch, in the hunters' order.
pub(super) fn sense(
    scene: &mut Scene<'_>,
    rules: &Rules,
    seek: &mut Seek,
    minds: &[(&Who, Mind)],
    taunts: &[Heard],
) -> Vec<Sensed> {
    let props: Vec<Prop> = scene
        .people
        .iter()
        .filter(|w| w.hides)
        .map(|w| Prop {
            id: w.id.clone(),
            at: w.at,
            velocity: w.velocity,
            hull: w.hull,
            alive: w.alive,
            watching: w.watching,
            marked: w.marked,
            disguised: w.disguised,
            tilted: w.tilted,
            kind: scene.furniture.code(&w.kind),
        })
        .collect();
    let shouts: Vec<Taunt> = taunts.iter().map(|h| Taunt { at: h.at, t: h.t }).collect();
    let hunters: Vec<Hunter> = minds
        .iter()
        .map(|(who, mind)| {
            let careful = careful(who);
            let after = remembering(mind, scene.now, scene.skill.memory);
            let holds = holding(mind, careful, scene.now);
            Hunter {
                id: who.id.clone(),
                eye: who.eye,
                forward: aim::direction(who.yaw, who.pitch),
                careful,
                found: props
                    .iter()
                    .position(|p| p.id == mind.found)
                    .map_or(-1, |n| n as i32),
                found_at: mind.found_at,
                sense: scene.tick % 4 == 0 && !after && !holds,
                observe: !taunts.iter().any(|h| h.n > mind.heard),
                clearing: mind
                    .test
                    .as_ref()
                    .filter(|_| !holds && !after)
                    .map(|t| t.key.clone()),
            }
        })
        .collect();
    let mut out = Vec::with_capacity(hunters.len());
    seek.sense(
        rules,
        &props,
        &shouts,
        &hunters,
        &mut |a, b| scene.sight.clear(a, b),
        &mut out,
    );
    out
}

impl<'a> Scene<'a> {
    /// The `n`th of those who hide, in the order `sense` was given them.
    fn prop(&self, n: i32) -> Option<&'a Who> {
        self.people
            .iter()
            .filter(|w| w.hides)
            .nth(usize::try_from(n).ok()?)
    }

    pub(super) fn seek(
        &mut self,
        me: &Who,
        mind: &mut Mind,
        press: &mut Press,
        known: &mut gs_sim_seek::Mind,
        shared: &Shared<'_>,
        tests: &mut [i64; 2],
    ) {
        let now = self.now;
        if let Some(prey) = self.prop(shared.sensed.prey) {
            self.chase(me, mind, press, prey);
            return;
        }
        if remembering(mind, now, self.skill.memory) {
            mind.aim.release();
            let last = mind.prey_at;
            if self.walk_to(me, mind, press, last, true, true) {
                self.heard(me, known, last, 8.0);
                mind.prey.clear();
            }
            return;
        }
        mind.prey.clear();
        if self.keep_testing(me, mind, press, known) {
            return;
        }
        self.hear(me, mind, known, shared.taunts);
        if self.tick % 4 == 0 {
            if shared.sensed.sensed {
                self.doubt(mind, shared.sensed);
            }
            if now - mind.tested_at > TEST_GAP && self.start_test(me, mind, tests) {
                return;
            }
        }
        self.search(me, mind, press, known, shared.claimed);
    }

    fn chase(&mut self, me: &Who, mind: &mut Mind, press: &mut Press, prey: &Who) {
        mind.test = None;
        mind.prey.clone_from(&prey.id);
        mind.prey_seen_at = self.now;
        mind.prey_at = prey.at;
        let far = f64::from(me.at.distance_to(prey.at));
        if far > 5.0 {
            self.walk_to(me, mind, press, prey.at, far > 10.0, false);
        }
        let middle = prey.at + up(prey.hull.min(1.4) * 0.5);
        if self.shoot(me, mind, press, prey.entity, middle, prey.velocity) {
            press.buttons |= FIRE;
        }
    }

    /// Stands and shoots at its suspect; whether it still does.
    fn keep_testing(
        &mut self,
        me: &Who,
        mind: &mut Mind,
        press: &mut Press,
        known: &mut gs_sim_seek::Mind,
    ) -> bool {
        if mind.test.is_none() {
            return false;
        }
        if !holding(mind, careful(me), self.now) {
            if let Some(test) = mind.test.take() {
                known.cleared.insert(test.key, self.now);
            }
            mind.tested_at = self.now;
            mind.forget_target();
            return false;
        }
        let Some(test) = mind.test.clone() else {
            return false;
        };
        press.stand();
        let mut point = test.at;
        if let Some(target) = self.who(&test.player) {
            point = target.at + up(target.hull * 0.5);
            // It bled: furniture does not.
            if target.health < test.health - 0.01 {
                mind.found.clone_from(&target.id);
                mind.found_at = self.now;
            }
        }
        if self.shoot(me, mind, press, test.id, point, Vec3::default()) {
            press.buttons |= FIRE;
        }
        true
    }

    /// `_heard(player, where, now, weight, seen)`: the script's search weighs a clue.
    fn heard(&mut self, me: &Who, known: &mut gs_sim_seek::Mind, at: Vec3, weight: f64) {
        let k = self.k;
        let seen = PackedFloat64Array::from(known.search.seen_at.as_slice());
        let answer = self.ask(
            &k._on_heard,
            &[
                me.object.to_variant(),
                gv(at).to_variant(),
                self.now.to_variant(),
                weight.to_variant(),
                seen.to_variant(),
            ],
        );
        if let Ok(answer) = answer.try_to::<AnyArray>() {
            take_search(&mut known.search, &answer, 0);
        }
    }

    /// Goes to look near each new taunt, the more roughly the further away it was.
    fn hear(&mut self, me: &Who, mind: &mut Mind, known: &mut gs_sim_seek::Mind, taunts: &[Heard]) {
        for taunt in taunts {
            if taunt.n <= mind.heard {
                continue;
            }
            mind.heard = taunt.n;
            let far = f64::from(me.at.distance_to(taunt.at));
            if far > self.skill.taunt_range {
                continue;
            }
            let blur = (far * 0.12).min(4.0);
            let x = mind.stream.next_range_f(-1.0, 1.0) * blur;
            let z = mind.stream.next_range_f(-1.0, 1.0) * blur;
            let vague = taunt.at + Vec3::new(x as f32, 0.0, z as f32);
            self.heard(me, known, vague, 6.0);
            mind.goal = Some(Goal {
                at: self.closest(vague),
                since: self.now,
                picked_at: self.now,
                index: -1,
            });
            mind.legs.drop_path();
        }
    }

    /// Lets old doubts fade and adds what it just saw.
    fn doubt(&self, mind: &mut Mind, sensed: &Sensed) {
        let fade = 4.0 * self.dt * 0.15;
        for (_, value) in &mut mind.doubt {
            *value = (*value - fade).max(0.0);
        }
        for add in &sensed.doubt {
            let key = if add.key >= 0 {
                format!("p{}", add.key)
            } else {
                let Some(prop) = self.prop(-1 - add.key) else {
                    continue;
                };
                format!("u{}", prop.id)
            };
            let value = mind.doubt_of(&key) + add.delta;
            let value = if add.capped { value.min(0.9) } else { value };
            match mind.doubt.iter_mut().find(|(k, _)| *k == key) {
                Some(row) => row.1 = value,
                None => mind.doubt.push((key, value)),
            }
        }
    }

    /// Picks what it doubts most and starts shooting at it, if it doubts anything enough.
    fn start_test(&self, me: &Who, mind: &mut Mind, tests: &mut [i64; 2]) -> bool {
        let mut best: Option<(String, f64)> = None;
        for (key, value) in &mind.doubt {
            if *value >= best.as_ref().map_or(SUSPECT_AT, |b| b.1) {
                best = Some((key.clone(), *value));
            }
        }
        let Some((key, odd)) = best else { return false };
        let mut test = Test {
            key: key.clone(),
            since: self.now,
            odd,
            player: String::new(),
            id: FURNITURE_TARGET,
            health: 0.0,
            at: Vec3::default(),
        };
        let person = key.strip_prefix('u');
        if let Some(id) = person {
            let Some(target) = self.who(id).filter(|w| w.alive) else {
                mind.clear_doubt(&key);
                return false;
            };
            test.player.clone_from(&target.id);
            test.id = target.entity;
            test.health = target.health;
            test.at = target.at + up(target.hull * 0.5);
        } else {
            let index = key.strip_prefix('p').and_then(|n| n.parse::<usize>().ok());
            let Some(at) = index.and_then(|n| self.furniture.middles.get(n)) else {
                mind.clear_doubt(&key);
                return false;
            };
            test.at = *at;
        }
        if careful(me) && odd < 1.5 {
            return false;
        }
        tests[usize::from(person.is_none())] += 1;
        mind.clear_doubt(&key);
        mind.test = Some(test);
        true
    }

    /// Walks to the next place worth a look, looking about on the way.
    fn search(
        &mut self,
        me: &Who,
        mind: &mut Mind,
        press: &mut Press,
        known: &mut gs_sim_seek::Mind,
        claimed: &[Vec3],
    ) {
        let now = self.now;
        let done = mind.goal.is_none_or(|g| {
            me.at.distance_to(g.at) < 1.2
                || now - g.since > GOAL_SECONDS
                || usize::try_from(g.index)
                    .ok()
                    .and_then(|n| known.search.seen_at.get(n))
                    .is_some_and(|seen| *seen > g.picked_at)
        });
        if done {
            self.next_goal(me, mind, known, claimed);
        }
        let Some(goal) = mind.goal else { return };
        self.walk_to(me, mind, press, goal.at, false, true);
        if f64::from(me.at.distance_to(goal.at)) < known.search.look_reach {
            self.look(me, mind, press, goal.at + up(0.5));
            return;
        }
        let ahead = mind.legs.next_corner(me.at) - me.at;
        let flat = Vec3::new(ahead.x, 0.0, ahead.z);
        if flat.length() > 0.1 {
            let dir = flat.normalized();
            let sweep = ((now * 1.3 + (me.entity % 7) as f64).sin() * 40.0).to_radians();
            let (sin, cos) = (sweep.sin() as f32, sweep.cos() as f32);
            let turned = Vec3::new(dir.x * cos + dir.z * sin, 0.0, dir.z * cos - dir.x * sin);
            self.look(me, mind, press, me.eye + turned.scale(5.0) + up(-0.8));
        }
    }

    /// `_goal_place(player, at, now, claimed, seen)` answers `[place, places, last seen, recheck,
    /// look reach]`.
    fn next_goal(
        &mut self,
        me: &Who,
        mind: &mut Mind,
        known: &mut gs_sim_seek::Mind,
        claimed: &[Vec3],
    ) {
        let k = self.k;
        let claimed: PackedVector3Array = claimed.iter().map(|at| gv(*at)).collect();
        let seen = PackedFloat64Array::from(known.search.seen_at.as_slice());
        let answer = self.ask(
            &k._goal_place,
            &[
                me.object.to_variant(),
                gv(me.at).to_variant(),
                self.now.to_variant(),
                claimed.to_variant(),
                seen.to_variant(),
            ],
        );
        let Ok(answer) = answer.try_to::<AnyArray>() else {
            return;
        };
        let Some(at) = answer
            .get(0)
            .and_then(|v| v.try_to::<Vector3>().ok())
            .map(v3)
        else {
            return;
        };
        take_search(&mut known.search, &answer, 1);
        let index = known
            .search
            .at
            .iter()
            .position(|p| *p == at)
            .map_or(-1, |n| n as i32);
        mind.goal = Some(Goal {
            at,
            since: self.now,
            picked_at: self.now,
            index,
        });
        mind.legs.drop_path();
    }
}
