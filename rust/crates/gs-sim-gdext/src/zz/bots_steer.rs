//! How a Zombie Zone stand-in gets about (`zz_bots_steer.gd`): the path and its corners, ladders, sleepers and people it
//! keeps clear of, what it steps out of, and what it does when it is stuck.

use godot::obj::InstanceId;
use godot::prelude::*;

use super::bots_drive::{Bot, Drive, FAR, JUMP, WALK, flat, unit};
use super::hazards::{point, put, real};
use crate::zz_survivor::{motor_state, object, read};

/// The golden angle: neighbours in seat stand well apart on a ring.
const GOLDEN: f64 = 2.39996;
/// How far a stand-in keeps from a person at the keyboard.
const ELBOW: f32 = 3.0;
/// The nearest a sleeper is walked past quietly, and how near it is given room.
const QUIET: f32 = 11.0;
const ROOM: f32 = 9.0;
const SLEEPER: &str = "sleeper";

/// A ladder is taken from this near, left when this far off it, and only for a corner this much higher or lower.
const LADDER_NEAR: f32 = 1.4;
const LADDER_STRAY: f32 = 3.0;
const LADDER_RISE: f32 = 1.0;
const LADDER_OVER: f32 = 1.6;
const LADDER_UNDER: f32 = 1.0;
/// A ride's length at most, the time over its top edge, and the time walked onto it from above.
const RIDE_TIMEOUT: f64 = 20.0;
const RIDE_EXIT: f64 = 1.5;
const RIDE_GRAB: f64 = 0.4;

pub(super) fn around(angle: f64) -> Vector3 {
    Vector3::new(angle.cos() as f32, 0.0, angle.sin() as f32)
}

/// How far a place is from a box, seen from above.
fn off_box(of: Aabb, at: Vector3) -> f32 {
    let (low, high) = (of.position, of.end());
    let gap = |low: f32, at: f32, high: f32| (low - at).max(at - high).max(0.0);
    gap(low.x, at.x, high.x).hypot(gap(low.z, at.z, high.z))
}

/// The place on a ladder nearest a climber: on its middle line, across its thin side.
fn rungs(of: Aabb, at: Vector3) -> Vector3 {
    let (low, high) = (of.position, of.end());
    let mut face = Vector3::new(at.x.clamp(low.x, high.x), at.y, at.z.clamp(low.z, high.z));
    if of.size.x < of.size.z {
        face.x = of.center().x;
    } else {
        face.z = of.center().z;
    }
    face
}

impl Drive {
    pub fn seat(&mut self, bot: &Bot) -> usize {
        if self.hooked {
            let seat = self.ask("_seat", &[bot.who.to_variant()]);
            return seat.try_to::<i64>().map_or(0, |seat| seat.max(0) as usize);
        }
        let seats = self.seats.get_or_insert_with(|| {
            let mut bots: Vec<(String, InstanceId)> = self
                .rows
                .iter()
                .filter(|row| row.bot)
                .map(|row| (row.who.get("player_id").to_string(), row.who.instance_id()))
                .collect();
            bots.sort();
            bots.into_iter().map(|(_, who)| who).collect()
        });
        let me = bot.who.instance_id();
        seats.iter().position(|who| *who == me).unwrap_or(0)
    }

    /// A post moved off the elbows of the people at the keyboard.
    pub fn clear_of_people(&mut self, bot: &Bot, post: Vector3) -> Vector3 {
        if self.hooked {
            let with = [bot.who.to_variant(), post.to_variant()];
            return super::bots_drive::read_point(self.ask("_clear_of_humans", &with));
        }
        let mut post = post;
        for i in 0..self.people.len() {
            let person = self.people[i];
            let off = flat(post - person);
            if off.length() >= ELBOW {
                continue;
            }
            let to = if off.length() > 0.1 {
                off.normalized()
            } else {
                around(self.seat(bot) as f64 * GOLDEN)
            };
            post = Vector3::new(person.x + to.x * ELBOW, post.y, person.z + to.z * ELBOW);
        }
        post
    }

    fn sleeper_near(&mut self, bot: &Bot) -> Option<Vector3> {
        let horde = self.horde.as_mut()?;
        let mut spawner = object(horde.get("spawner"))?;
        let some = spawner.call("count_of", &[StringName::from(SLEEPER).to_variant()]);
        if some.try_to::<i64>().unwrap_or(0) == 0 {
            return None;
        }
        let near = horde.call("zombies_near", &[bot.feet.to_variant(), QUIET.to_variant()]);
        let near: godot::builtin::AnyArray = near.try_to().ok()?;
        near.iter_shared()
            .filter_map(object)
            .find(|npc| {
                Self::kind_of(npc) == SLEEPER
                    && object(npc.get("brain"))
                        .is_some_and(|brain| brain.get("state").to_string() == "sitting")
            })
            .map(|npc| Self::place_of(&npc))
    }

    fn has_nav(&mut self) -> bool {
        let owner = &mut self.owner;
        *self
            .nav
            .get_or_insert_with(|| owner.call("_nav_ready", &[]).booleanize())
    }

    /// A way over the graph, and whether it ends short of where it was asked to go.
    fn route(
        &mut self,
        from: Vector3,
        to: Vector3,
        partial: bool,
        horizon: i64,
    ) -> (PackedVector3Array, bool) {
        let with = [
            from.to_variant(),
            to.to_variant(),
            partial.to_variant(),
            horizon.to_variant(),
        ];
        let found: VarArray = self.ask("_route", &with).try_to().unwrap_or_default();
        let path = found.get(0).and_then(|path| path.try_to().ok());
        let short = found.get(1).is_some_and(|short| short.booleanize());
        (path.unwrap_or_default(), short)
    }

    /// Whether there is a whole way there; true when there is no graph to ask.
    pub fn can_walk_to(&mut self, bot: &Bot, at: Vector3) -> bool {
        !self.has_nav() || !self.route(bot.feet, at, false, 2).0.is_empty()
    }

    /// Whether a new route may be searched this tick, of the few the config allows.
    fn may_search(&mut self) -> bool {
        let cap = self.conf("bot_paths_per_tick") as i64;
        if cap <= 0 {
            return true;
        }
        if self.kept.budget_tick != Some(self.tick) {
            self.kept.budget_tick = Some(self.tick);
            self.kept.paths_left = cap;
        }
        if self.kept.paths_left <= 0 {
            return false;
        }
        self.kept.paths_left -= 1;
        true
    }

    pub fn walk_to(&mut self, bot: &mut Bot, goal: Vector3) {
        if self.ride(bot) {
            return;
        }
        let here = bot.feet;
        let mut path: PackedVector3Array = bot
            .memory
            .get("path")
            .and_then(|path| path.try_to().ok())
            .unwrap_or_default();
        let had = bot.place("goal");
        let moved = !had.is_finite() || had.distance_to(goal) > 2.0;
        let age = self.now - bot.time("path_at", -100.0);
        let partial = bot.memory.get("partial").is_some_and(|on| on.booleanize());
        if self.has_nav() {
            let lost = path.is_empty() && !partial && (moved || age > 0.5);
            if lost || ((moved || age > 1.0) && self.may_search()) {
                let horizon = self.conf("bot_smooth_horizon") as i64;
                let (found, short) = self.route(here, goal, true, horizon);
                path = found;
                bot.note("partial", short);
                bot.note("path_at", self.now);
                bot.note("goal", goal);
                bot.memory.set("path", &path);
            }
        }
        let done = path
            .as_slice()
            .iter()
            .take_while(|corner| flat(**corner - here).length() < 0.9)
            .count();
        if done > 0 {
            path = path.as_slice()[done..].iter().copied().collect();
            bot.memory.set("path", &path);
        }
        let next = path.get(0).unwrap_or(goal);
        if !bot.aiming {
            bot.look(Vector3::new(next.x, bot.eye.y, next.z));
        }
        let mut heading = flat(next - here);
        if let Some(sleeper) = self.sleeper_near(bot) {
            bot.cmd.press(WALK, true);
            let away = flat(here - sleeper);
            if away.length() < ROOM && heading.length() > 0.01 {
                heading = unit(heading) + unit(away) * (ROOM - away.length()) * 0.25;
            }
        }
        bot.cmd.head(heading);
        self.unstick(bot);
    }

    // -- Ladders (gs-bot's `GSBotClimb`, as this game rides it).

    fn ride(&mut self, bot: &mut Bot) -> bool {
        if !bot.memory.contains_key("climb") {
            let Some(climb) = self.board(bot) else {
                return false;
            };
            bot.note("climb", climb);
        }
        let climb = bot
            .memory
            .get("climb")
            .and_then(|climb| climb.try_to().ok());
        if climb.is_some_and(|mut climb| self.climb(bot, &mut climb)) {
            return true;
        }
        bot.drop("climb");
        bot.memory.set("path", &PackedVector3Array::new());
        false
    }

    /// The ladder at the stand-in's feet when the next corner of its path is up or down it.
    fn board(&mut self, bot: &Bot) -> Option<VarDictionary> {
        let path: PackedVector3Array = bot.memory.get("path")?.try_to().ok()?;
        let next = path.get(0)?;
        let here = bot.feet;
        if (next.y - here.y).abs() < LADDER_RISE {
            return None;
        }
        let mut works = object(object(self.game.get("map"))?.get("mechanics"))?;
        let boxes: godot::builtin::AnyArray = works.call("ladder_boxes", &[]).try_to().ok()?;
        let ladder = boxes
            .iter_shared()
            .filter_map(|of| of.try_to::<Aabb>().ok())
            .filter(|of| {
                here.y >= of.position.y - LADDER_UNDER && here.y <= of.end().y + LADDER_OVER
            })
            .map(|of| (off_box(of, here), of))
            .filter(|(gap, _)| *gap <= LADDER_NEAR)
            .min_by(|a, b| a.0.total_cmp(&b.0))?
            .1;
        let mut climb = VarDictionary::new();
        climb.set("box", ladder);
        climb.set("to", next);
        climb.set("since", self.now);
        climb.set("down", next.y < here.y - 1.0);
        Some(climb)
    }

    /// One tick of a ride; false when it is over.
    fn climb(&self, bot: &mut Bot, climb: &mut VarDictionary) -> bool {
        let Some(ladder) = climb.get("box").and_then(|of| of.try_to::<Aabb>().ok()) else {
            return false;
        };
        let (at, to, now) = (bot.feet, point(climb, "to"), self.now);
        let since = real(climb, "since", now);
        if off_box(ladder, at) > LADDER_STRAY || now - since > RIDE_TIMEOUT {
            return false;
        }
        let (mut target, mut ahead, mut hop) = (rungs(ladder, at), 1.0, false);
        if climb.get("down").is_some_and(|down| down.booleanize()) {
            if at.y <= to.y + 0.3 {
                return false;
            }
            if now - since >= RIDE_GRAB {
                ahead = -1.0;
            }
        } else {
            let mut left = real(climb, "exit_since", f64::NAN);
            if left.is_nan() && at.y >= (to.y - 0.1).min(ladder.end().y + 0.02) {
                left = now;
                hop = true;
                put(climb, "exit_since", now.to_variant());
            }
            if !left.is_nan() {
                target = to;
                if flat(to - at).length() < 0.5 || now - left > RIDE_EXIT {
                    return false;
                }
            }
        }
        let off = target - at;
        if flat(off).length() > 0.01 {
            bot.cmd.yaw = f64::from(-off.x).atan2(f64::from(-off.z)).to_degrees();
        }
        bot.cmd.walk = Vector2::new(0.0, ahead);
        bot.cmd.press(JUMP, hop);
        true
    }

    // -- What is on the ground.

    /// Inside an electric box's area moving, firing and switching all shock: the stand-in does none of them.
    pub fn shock_still(&self, bot: &mut Bot) -> bool {
        let shocked = self.areas.iter().any(|area| {
            let off = bot.feet - area.at;
            area.kind == "box_electric"
                && off.y.abs() <= 3.0
                && f64::from(flat(off).length()) <= area.radius
        });
        if shocked {
            // Standing still on purpose is not being stuck.
            bot.note("idle_at", FAR);
            bot.note("stuck_at", FAR);
        }
        shocked
    }

    /// Standing in acid or fire: a step out of it, whatever else.
    pub fn leave_hazards(&self, bot: &mut Bot) {
        let burning = self.areas.iter().find(|area| {
            area.kind != "heal" && f64::from(flat(bot.feet - area.at).length()) < area.radius + 0.5
        });
        if let Some(area) = burning {
            let away = flat(bot.feet - area.at);
            bot.cmd.head(if away.length() > 0.1 {
                away
            } else {
                Vector3::RIGHT
            });
        }
    }

    // -- Getting nowhere.

    fn unstick(&mut self, bot: &mut Bot) {
        let (here, now) = (bot.feet, self.now);
        let mark = bot.place("stuck_at");
        if !mark.is_finite() || f64::from(here.distance_to(mark)) > self.conf("bot_stuck_radius") {
            bot.note("stuck_at", here);
            bot.note("stuck_time", now);
            bot.note("hops", 0i64);
            let first = bot.place("first_at");
            if !first.is_finite()
                || f64::from(here.distance_to(first)) > self.conf("bot_stuck_area")
            {
                bot.note("first_at", here);
                bot.note("stuck_first", now);
            }
            return;
        }
        if bot.cmd.walk.length() <= 0.5 || now - bot.time("stuck_time", now) <= 1.0 {
            return;
        }
        bot.cmd.press(JUMP, true);
        bot.memory.set("path", &PackedVector3Array::new());
        bot.note("stuck_time", now);
        let hops = bot.number("hops", 0) + 1;
        bot.note("hops", hops);
        if hops as f64 > self.conf("bot_hops_before_nudge") {
            let heading = bot.cmd.right() * bot.cmd.walk.x + bot.cmd.forward() * bot.cmd.walk.y;
            let with = [
                bot.who.to_variant(),
                heading.to_variant(),
                bot.cmd.yaw.to_variant(),
            ];
            bot.note("hops", 0i64);
            if self.ask("_nudge", &with).booleanize() {
                bot.note("nudges", bot.number("nudges", 0) + 1);
            }
        }
        if now - bot.time("stuck_first", now) > self.conf("bot_stuck_before_relocate") {
            let goal = bot.place("goal");
            bot.note("stuck_first", now);
            if self.relocate(bot, if goal.is_finite() { goal } else { here }) {
                bot.note("relocations", bot.number("relocations", 0) + 1);
            }
        }
    }

    pub fn relocate(&mut self, bot: &Bot, goal: Vector3) -> bool {
        let with = [
            bot.who.to_variant(),
            goal.to_variant(),
            bot.cmd.yaw.to_variant(),
        ];
        self.ask("_relocate", &with).booleanize()
    }

    /// Whether a stand-in moves faster than a stroll.
    pub fn strides(who: &Gd<Object>) -> bool {
        object(who.get("controller"))
            .and_then(|controller| motor_state(&controller))
            .is_some_and(|state| flat(read(&state, "velocity")).length() > 1.0)
    }
}
