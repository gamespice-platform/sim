//! game-zombie-zone's stand-ins: what each of them does this tick, and the entrances the scripts keep.
//!
//! One call runs the whole team: the roster is read once, every decision, walk and shot is worked out here,
//! and each command is written back once. The scripts keep the memory, the personas and the override hooks.

pub(super) mod loadout;
pub(super) mod paths;
mod persona;
use crate::any_dict::AnyPush as _;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Engine, Script};
use godot::obj::Singleton;
use godot::prelude::*;

use super::bots_drive::{
    ACT_DEPLOY, ACT_HEAL, ACT_PILLS, ACT_USE, Bot, Cmd, Drive, FAR, FIRE, Kept, RELOAD, Row, flat,
    tables, text, unit, v3,
};
use super::bots_loot::low_on_ammo;
use super::bots_steer::around;
use super::hazards::{field, number, real, table};
use crate::sight::GSSimSightRay;
use crate::zz_survivor::{health_fraction, is_alive, is_pinned, memory, object, read, real_health};

/// `GSBotPersona.BEHAVIOURS`.
const BEHAVIOURS: [&str; 5] = ["hunt", "loot", "hold", "support", "scout"];

/// Radians between two stand-ins that share a post.
const LAP: f64 = 2.39996;

/// `GSNpcDirectorWaves.Stage.QUIET`.
const QUIET: i64 = 1;

/// Metres from its post at which a stand-in still mends a barricade.
const MEND_REACH: f64 = 22.0;

/// The share under which a barricade wants mending.
const MEND_UNDER: f64 = 0.75;

fn gap(a: Vector3, b: Vector3) -> f64 {
    f64::from(a.distance_to(b))
}

/// The same over the ground.
fn level(a: Vector3, b: Vector3) -> f64 {
    f64::from(flat(a - b).length())
}

fn up(by: f32) -> Vector3 {
    Vector3::new(0.0, by, 0.0)
}

fn nested(of: &VarDictionary, name: &str) -> VarDictionary {
    of.get(name)
        .and_then(|value| value.try_to().ok())
        .unwrap_or_default()
}

fn list(of: &VarDictionary, name: &str) -> Vec<VarDictionary> {
    tables(&of.get(name).unwrap_or_default())
}

fn points(of: &Variant) -> Vec<Vector3> {
    of.try_to::<AnyArray>()
        .map(|list| list.iter_shared().map(|at| v3(&at)).collect())
        .unwrap_or_default()
}

fn spawns(doc: &VarDictionary) -> Vec<Vector3> {
    list(&nested(doc, "spawns"), "survivors")
        .iter()
        .map(|spawn| v3(&spawn.get("at").unwrap_or_default()))
        .collect()
}

fn alive(npc: &Gd<Object>) -> bool {
    object(npc.get("node")).is_some() && crate::gs_npc_ai::npc::is_alive(npc)
}

impl Drive {
    fn decide(&mut self, bot: &mut Bot) {
        let pinned = is_pinned(&bot.who);
        if pinned {
            let ankle = text(Some(bot.who.get("pin_kind"))) == "grab";
            if self.hold_free(bot) || !ankle {
                return;
            }
        }
        if self.shock_still(bot) {
            return;
        }
        // Grabbed by the ankle: shoot what holds you.
        if pinned {
            if let Some(holder) = self.threat(bot) {
                self.aim_at(bot, &holder);
            }
            return;
        }
        // Down: shoot whatever is closest, which is all a downed survivor can do.
        if read::<i64>(&bot.who, "life") == 1 {
            if let Some(threat) = self.threat(bot) {
                self.aim_at(bot, &threat);
                let fire = self.fire_ok(bot, &threat);
                bot.cmd.press(FIRE, fire);
            }
            return;
        }

        self.leave_hazards(bot);

        // 1. A friend pinned: kill or shove what is on them.
        if let Some(friend) = self.pinned_friend(bot)
            && self.answers(bot, &friend)
            && self.help_pinned(bot, &friend)
        {
            return;
        }

        // 2. A friend down, and nothing on top of us.
        let downed = self
            .downed_friend(bot)
            .filter(|friend| self.answers(bot, friend));
        let danger = self.threat(bot);
        let close = danger
            .as_ref()
            .is_some_and(|npc| gap(Self::place_of(npc), bot.feet) < 4.0);
        if !close {
            if let Some(friend) = downed {
                if gap(friend.feet, bot.feet) <= self.conf("revive_range") {
                    bot.aim(friend.feet + up(0.3));
                    bot.act(ACT_USE, true);
                } else {
                    self.walk_to(bot, friend.feet);
                }
                return;
            }
            // 2b. A dead friend and a defibrillator in the hands: walk to the body and hold E.
            if self.defib_body(bot) {
                return;
            }
        }

        // 3. Threats.
        if let Some(danger) = danger {
            self.fight(bot, &danger);
            return;
        }

        // 4. Itself, then something useful lying near.
        if self.tend_self(bot) || self.pick_up(bot, None) {
            return;
        }

        // A survival map: mend, restock, hold.
        if self.survival {
            if !(self.mend(bot)
                || self.restock(bot)
                || self.objective(bot)
                || self.persona_act(bot))
            {
                self.hold_post(bot);
            }
            return;
        }

        // 5. The team, or the objective.
        if !(self.objective(bot) || self.persona_act(bot)) {
            self.follow(bot);
        }
    }

    /// The hands' own hold minigame, which a stand-in plays through the game's rule.
    fn hold_free(&mut self, bot: &Bot) -> bool {
        let with = [self.game.to_variant(), bot.who.to_variant()];
        object(self.game.get("hands")).is_some_and(|mut hands| {
            if let Ok(native) = hands.clone().try_cast::<crate::zz_hands::GSSimZzHands>() {
                return native.bind().bot_hold(self.game.clone(), bot.who.clone());
            }
            hands.call("bot_hold", &with).booleanize()
        })
    }

    /// Pills, a medkit where it is quiet, a reload when nothing is happening, a box opened where it is
    /// quiet. True when it spent the tick on that.
    fn tend_self(&mut self, bot: &mut Bot) -> bool {
        if read::<i64>(&bot.who, "pills") > 0 && health_fraction(&bot.who) < 0.5 {
            bot.act(ACT_PILLS, true);
        } else if read::<i64>(&bot.who, "medkits") > 0
            && real_health(&bot.who) < 40.0
            && self.crowd(bot, 15.0) == 0
        {
            bot.act(ACT_HEAL, true);
            return true;
        }

        if Self::half_empty(bot) {
            bot.cmd.press(RELOAD, true);
        }

        // A box in the hands is opened where it is quiet: standing still for a few seconds is the cost.
        if self.on("bot_open_boxes") && Self::carries(bot) && self.crowd(bot, 15.0) == 0 {
            // Released for a tick now and then while nothing has begun: a begin needs a fresh press, and a
            // key held since a refused first press never gives another.
            if bot.using() == "deploy" || self.tick % 8 != 0 {
                bot.act(ACT_DEPLOY, true);
            }
            return true;
        }
        false
    }

    fn carries(bot: &Bot) -> bool {
        bot.who
            .get("carried")
            .try_to::<AnyArray>()
            .is_ok_and(|carried| !carried.is_empty())
    }

    /// Kills or shoves what holds `friend`. True when it spent the tick on that.
    fn help_pinned(&mut self, bot: &mut Bot, friend: &Row) -> bool {
        let Some(holder) = object(self.game.get("pins"))
            .and_then(|pins| crate::zz_asks::holder_of(&pins, &friend.who.get("player_id")))
        else {
            return false;
        };
        let at = Self::place_of(&holder);
        if gap(at, bot.feet) <= 2.0 {
            bot.aim(at + up(1.0));
            bot.shove(self.tick % 8 < 2);
            return true;
        }
        let point = self.aim_point(&holder);
        if self.sees(bot, point) {
            self.aim_at(bot, &holder);
            let fire = self.fire_ok(bot, &holder);
            bot.cmd.press(FIRE, fire);
        }
        self.walk_to(bot, at);
        true
    }

    /// Fights `danger`: aims, picks a slot, shoves a crowd and backs off from what is in its face.
    fn fight(&mut self, bot: &mut Bot, danger: &Gd<Object>) {
        self.aim_at(bot, danger);
        self.choose_slot(bot, danger);
        let reach = self.conf("bot_shove_range");
        let crowd = self.crowd(bot, reach);
        let at = Self::place_of(danger);
        let near = gap(at, bot.feet);
        if crowd >= 2 || (near < 1.3 && Self::kind_of(danger) == "common") {
            bot.shove(self.tick % 10 < 2);
        }
        let fire = self.fire_ok(bot, danger);
        bot.cmd.press(FIRE, fire);
        // Backpedal from anything in its face; otherwise keep with the team (or its post) while shooting.
        if near < 2.5 {
            bot.cmd.head(bot.feet - at);
        } else if self.survival {
            self.hold_post(bot);
        } else {
            self.follow(bot);
        }
    }

    /// Shocks the nearest dead friend back when it holds a defibrillator and the body is still good: walks
    /// up, looks at the body and holds E, as a human would. True when it spent the tick on that.
    fn defib_body(&mut self, bot: &mut Bot) -> bool {
        if !self.on("bot_defib")
            || read::<i64>(&bot.who, "defibs") <= 0
            || self.now < field(&bot.who, "defib_ready_at")
        {
            return false;
        }
        let mut best = self.conf("bot_defib_reach");
        let mut body = None;
        for row in &self.rows {
            // Only the dead leave a body, and only those are worth asking the game's rule about.
            if row.who == bot.who || row.up || is_alive(&row.who) {
                continue;
            }
            let far = gap(row.feet, bot.feet);
            if far < best && crate::zz_asks::defib_body_ok(&self.game, &row.who) {
                best = far;
                body = Some(row.clone());
            }
        }
        let Some(body) = body.filter(|body| self.answers(bot, body)) else {
            return false;
        };
        if best <= self.conf("defib_range") * 0.7 {
            bot.aim(body.feet + up(0.3));
            bot.act(ACT_USE, true);
        } else {
            self.walk_to(bot, body.feet);
        }
        true
    }

    // Acting by persona

    /// How many infected the wave has left, 0 without a horde.
    fn infected_left(&self) -> i64 {
        self.horde
            .clone()
            .map_or(0, |mut horde| paths::remaining(&mut horde))
    }

    /// With infected left and nothing in sight, acts by the persona's mix: hunt the rest, loot, hold a
    /// choke, support a teammate or scout. False when there is nothing to do.
    fn persona_act(&mut self, bot: &mut Bot) -> bool {
        let left = self.infected_left();
        if left <= 0 {
            return false;
        }
        let Some(mut persona) = bot.memory.get("persona").and_then(object) else {
            return false;
        };
        let mut behave = text(bot.memory.get("behave"));
        if behave.is_empty() || self.now >= bot.time("behave_until", 0.0) {
            let Some(mut rng) = object(self.owner.get("_rng")) else {
                return false;
            };
            let roll = rng.call("randf", &[]);
            let last = StringName::from(behave.as_str());
            let pick = paths::pick(&mut persona, roll.to(), &last).to_variant();
            let span = [
                self.conf("bot_behave_min").to_variant(),
                self.conf("bot_behave_max").to_variant(),
            ];
            let lasts = number(&rng.call("randf_range", &span)).unwrap_or(0.0);
            behave = pick.to_string();
            bot.note("behave", pick.clone());
            bot.note("behave_until", self.now + lasts);
            bot.drop("scout_goal");
            let with = [
                bot.who.to_variant(),
                persona.to_variant(),
                pick,
                left.to_variant(),
            ];
            paths::log(&mut self.owner, &with);
        }
        if self.behave(&behave, bot) {
            return true;
        }

        // Its pick has nothing to do now: the others in order of weight.
        let mix = crate::zz_asks::dict(&persona, "mix");
        let weight = |name: &str| {
            mix.get(&StringName::from(name))
                .and_then(|v| number(&v))
                .unwrap_or(0.0)
        };
        let mut rest: Vec<(f64, &str)> = BEHAVIOURS
            .into_iter()
            .filter(|name| *name != behave)
            .map(|name| (weight(name), name))
            .collect();
        rest.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, name) in rest {
            if self.behave(name, bot) {
                bot.note("behave_shown", StringName::from(name));
                return true;
            }
        }
        false
    }

    fn behave(&mut self, name: &str, bot: &mut Bot) -> bool {
        match name {
            "hunt" => self.hunt(bot),
            "loot" => self.loot(bot),
            "hold" => self.hold_choke(bot),
            "support" => self.support(bot),
            _ => self.scout(bot),
        }
    }

    /// Goes to the nearest infected, in sight or not, chosen again every second and a half.
    fn hunt(&mut self, bot: &mut Bot) -> bool {
        let mut npc = bot.memory.get("hunt_target").and_then(object).filter(alive);
        if npc.is_none() || self.now >= bot.time("hunt_until", 0.0) {
            let found = self.horde.clone().map_or(Variant::nil(), |mut horde| {
                paths::nearest(&mut horde, bot.feet)
            });
            bot.note("hunt_target", found.clone());
            bot.note("hunt_until", self.now + 1.5);
            npc = object(found);
        }
        let Some(npc) = npc else {
            return false;
        };
        self.walk_to(bot, Self::place_of(&npc));
        true
    }

    /// Anything it wants within `zz_bot_loot_reach`, else a stocked cache it is not already standing at.
    fn loot(&mut self, bot: &mut Bot) -> bool {
        let reach = self.conf("bot_loot_reach");
        self.pick_up(bot, Some(reach)) || self.walk_to_cache(bot, 4.0, f64::INFINITY)
    }

    /// Walks to the nearest stocked cache more than `from` and less than `to` metres off.
    fn walk_to_cache(&mut self, bot: &mut Bot, from: f64, to: f64) -> bool {
        let mut best = None;
        let mut best_gap = to;
        for at in self.stocked_caches() {
            let far = gap(at, bot.feet);
            if far > from && far < best_gap {
                best = Some(at);
                best_gap = far;
            }
        }
        let Some(at) = best else {
            return false;
        };
        self.walk_to(bot, at);
        true
    }

    /// The caches with something on them, once a drive.
    fn stocked_caches(&mut self) -> Vec<Vector3> {
        if self.stocked.is_none() {
            let items = self.items();
            let caches = table(&self.game, "map_doc")
                .get("caches")
                .unwrap_or_default();
            let found = points(&caches)
                .into_iter()
                .filter(|cache| items.iter().any(|item| gap(item.at, *cache) < 1.6))
                .collect();
            self.stocked = Some(found);
        }
        self.stocked.clone().unwrap_or_default()
    }

    /// Stands behind the choke on the horde's route, unless few infected are left: then nobody camps.
    fn hold_choke(&mut self, bot: &mut Bot) -> bool {
        if self.infected_left() as f64 <= self.conf("stuck_low_count") {
            return false;
        }
        let hold = self.hold_of(bot);
        let post = self.clear_of_people(bot, hold);
        if level(post, bot.feet) > 2.0 {
            self.walk_to(bot, post);
        }
        true
    }

    /// Goes to the weakest teammate it is not already beside.
    fn support(&mut self, bot: &mut Bot) -> bool {
        let mut best = None;
        let mut weakest = f64::INFINITY;
        for row in &self.rows {
            if !row.standing || row.who == bot.who {
                continue;
            }
            let health = health_fraction(&row.who) + gap(row.feet, bot.feet) * 0.002;
            if health < weakest {
                best = Some(row.feet);
                weakest = health;
            }
        }
        let near = self.conf("bot_follow_near");
        let Some(at) = best.filter(|at| gap(*at, bot.feet) > near) else {
            return false;
        };
        self.walk_to(bot, at);
        true
    }

    /// Walks the map, one far place after another.
    fn scout(&mut self, bot: &mut Bot) -> bool {
        let mut goal = bot.place("scout_goal");
        if goal == FAR || level(goal, bot.feet) < 3.0 {
            goal = self.scout_goal(bot.feet);
            bot.note("scout_goal", goal);
        }
        if goal == FAR {
            return false;
        }
        self.walk_to(bot, goal);
        true
    }

    fn scout_goal(&mut self, here: Vector3) -> Vector3 {
        let doc = table(&self.game, "map_doc");
        let mut places = points(&self.posts());
        places.extend(points(&doc.get("caches").unwrap_or_default()));
        places.extend(spawns(&doc));
        places.retain(|at| level(*at, here) > 12.0);
        if places.is_empty() {
            return FAR;
        }
        let last = (places.len() - 1) as i64;
        let pick = object(self.owner.get("_rng"))
            .and_then(|mut rng| {
                number(&rng.call("randi_range", &[0i64.to_variant(), last.to_variant()]))
            })
            .unwrap_or(0.0);
        places[(pick.max(0.0) as usize).min(places.len() - 1)]
    }

    // Holding a survival map

    fn posts(&self) -> Variant {
        match &self.horde {
            Some(horde) => crate::zz_asks::usable_posts(horde),
            None => table(&self.game, "map_doc")
                .get("posts")
                .unwrap_or_default(),
        }
    }

    /// This stand-in's post: the map's posts shared out by seat, a ring round the post when there are more
    /// stand-ins than posts. The spawns when the map has no posts.
    fn post_of(&mut self, bot: &Bot) -> Vector3 {
        let posts = self.posts().try_to::<AnyArray>().ok();
        let seat = self.seat(bot);
        let Some(posts) = posts.filter(|posts| !posts.is_empty()) else {
            return paths::post(&mut self.owner, seat as i64);
        };
        let at = v3(&posts.at(seat % posts.len()));
        let lap = seat / posts.len();
        if lap == 0 {
            return at;
        }
        at + around(lap as f64 * LAP) * 1.4
    }

    /// Where this stand-in stands: behind a choke on the horde's route when the map has been annotated
    /// (`zz_bot_hold_chokes`), falling back along the route when that choke is overrun, and its post when
    /// not. The post still says which barricade it mends.
    fn hold_of(&mut self, bot: &Bot) -> Vector3 {
        if self.on("bot_hold_chokes")
            && let Some(mut notes) = self
                .horde
                .as_ref()
                .and_then(|horde| object(horde.get("notes")))
        {
            let seat = self.seat(bot) as i64;
            let at = paths::hold(&mut notes, seat);
            if at != FAR {
                return at;
            }
        }
        self.post_of(bot)
    }

    fn hold_post(&mut self, bot: &mut Bot) {
        let hold = self.hold_of(bot);
        let post = self.clear_of_people(bot, hold);
        // Close enough to the post to stand still, unless that is a person's elbow: then on to the cleared spot.
        let slack = if self.clear_of_people(bot, bot.feet) == bot.feet {
            2.0
        } else {
            0.5
        };
        if level(post, bot.feet) > slack {
            self.walk_to(bot, post);
        }
    }

    /// Mends the weakest barricade near its post when nothing is in sight: walks to its inside face and
    /// holds E.
    fn mend(&mut self, bot: &mut Bot) -> bool {
        let barricades = list(&table(&self.game, "map_doc"), "barricades");
        if barricades.is_empty() {
            return false;
        }
        let post = self.post_of(bot);
        let mut best = bot.number("mend", -1);
        // Which barricade is chosen twice a second, not every tick: the walk there is every tick.
        if self.now >= bot.time("mend_until", -1.0) {
            best = self.barricade_to_tend(&barricades, post);
            bot.note("mend", best);
            bot.note("mend_until", self.now + 0.5);
        }
        let Some(entry) = usize::try_from(best)
            .ok()
            .and_then(|index| barricades.get(index))
        else {
            return false;
        };
        let id = entry.get("id").unwrap_or_default().to_string();
        if self.needs_mending(&id).is_none() {
            return false;
        }
        let around = self.barricade_box(&id);
        let mendable = paths::mend(&mut self.game, &bot.who, bot.eye);
        if mendable == best {
            bot.aim(around.center());
            // Held through a mend, let go for a tick between: a mend starts on the press, and a key held
            // from the last one is no press.
            if bot.using() == "repair" || self.tick % 4 != 0 {
                bot.act(ACT_USE, true);
            }
            return true;
        }

        // Its inside face: the nearest point of the box to the post, a metre back toward the post.
        let (low, high) = (around.position, around.end());
        let face = Vector3::new(
            post.x.max(low.x).min(high.x),
            0.0,
            post.z.max(low.z).min(high.z),
        );
        let back = flat(post - face);
        let stand = if back.length() > 0.1 {
            face + unit(back) * 1.1
        } else {
            face
        };
        self.walk_to(bot, stand);
        true
    }

    /// The weakest barricade near `post` that wants mending, as its index; -1 for none.
    fn barricade_to_tend(&mut self, barricades: &[VarDictionary], post: Vector3) -> i64 {
        let mut best = -1;
        let mut best_score = f64::INFINITY;
        for (index, entry) in barricades.iter().enumerate() {
            let id = entry.get("id").unwrap_or_default().to_string();
            let Some(share) = self.needs_mending(&id) else {
                continue;
            };
            let far = gap(self.barricade_box(&id).center(), post);
            let score = far + share * 20.0;
            if far <= MEND_REACH && score < best_score {
                best = index as i64;
                best_score = score;
            }
        }
        best
    }

    fn barricade_box(&mut self, id: &str) -> Aabb {
        if let Some(found) = self.kept.boxes.get(id) {
            return *found;
        }
        let found = paths::bounds(&mut self.owner, &self.game, id);
        self.kept.boxes.insert(id.to_owned(), found);
        found
    }

    /// How whole a barricade is (0 broken .. 0.75), or none when it does not want mending.
    fn needs_mending(&mut self, id: &str) -> Option<f64> {
        let held = crate::zz_asks::dict(&self.game, "barricades")
            .get(id)?
            .try_to::<VarDictionary>()
            .ok()
            .filter(|held| !held.is_empty())?;
        let share = real(&held, "health", 0.0) / real(&held, "max", 1.0).max(1.0);
        let intact = held.get("intact").is_some_and(|intact| intact.booleanize());
        if intact && share > MEND_UNDER {
            return None;
        }
        // Being torn at: a mend would be refused, and whoever stood there would be the one in reach.
        if crate::zz_asks::barricade_torn(&self.game, &id.to_variant()) {
            return None;
        }
        Some(if intact { share } else { 0.0 })
    }

    /// In a breather, short of ammunition, a medkit or a primary: to the nearest cache that has something
    /// on it.
    fn restock(&mut self, bot: &mut Bot) -> bool {
        let Some(waves) =
            object(self.game.get("survival")).and_then(|survival| object(survival.get("waves")))
        else {
            return false;
        };
        // The opening quiet is for taking the chokes: a stand-in walking off to the caches then left them
        // empty when wave 1 came. They restock from the first breather on.
        if read::<i64>(&waves, "stage") != QUIET || read::<i64>(&waves, "index") <= 1 {
            return false;
        }
        let wants = low_on_ammo(bot)
            || read::<i64>(&bot.who, "medkits") == 0
            || (bot.arsenal().is_some() && !self.has_primary(bot));
        wants && self.walk_to_cache(bot, -1.0, 70.0)
    }

    // The team and the objective

    fn follow(&mut self, bot: &mut Bot) {
        let ahead = self
            .leader(bot)
            .map(|index| self.rows[index].clone())
            .filter(|row| row.who != bot.who);
        let Some(ahead) = ahead else {
            let goal = self.route_goal();
            if goal != FAR {
                self.walk_to(bot, goal);
            }
            return;
        };
        let far = gap(ahead.feet, bot.feet);
        if far > self.conf("bot_follow_far")
            || (far > self.conf("bot_follow_near") && Self::strides(&ahead.who))
        {
            self.walk_to(bot, ahead.feet);
        }
    }

    /// Whom to keep up with: the human furthest along, or, with no humans, the stand-in furthest along;
    /// the nearest without a route. One answer for the whole team while there is a route.
    fn leader(&mut self, bot: &Bot) -> Option<usize> {
        if let Some(shared) = self.leader {
            return shared;
        }
        let mut flow = self
            .horde
            .as_ref()
            .and_then(|horde| object(horde.get("director")))
            .and_then(|director| object(director.get("flow")))
            .filter(|flow| {
                static FLOW: crate::stock::Stock =
                    crate::stock::Stock::new("gs_npc_director_flow.gd", &["has_route"]);
                if FLOW.extends(flow) && FLOW.own(flow) == 0 {
                    return flow.get("points").to::<PackedVector3Array>().len() >= 2;
                }
                flow.clone().call("has_route", &[]).booleanize()
            });
        #[cfg(feature = "npc_director")]
        let along = flow
            .as_ref()
            .filter(|flow| {
                static FLOW: crate::stock::Stock =
                    crate::stock::Stock::new("gs_npc_director_flow.gd", &["flow_of"]);
                FLOW.extends(*flow) && FLOW.own(*flow) == 0
            })
            .map(|flow| {
                let points = self.rows.iter().map(|row| row.feet).collect::<Vec<_>>();
                crate::npc_director::route_flow(&flow.get("points").to(), &points)
            });
        let humans = self.rows.iter().any(|row| row.standing && !row.bot);
        let mut best = None;
        let mut furthest = f64::NEG_INFINITY;
        for (index, row) in self.rows.iter().enumerate() {
            if !row.standing || (humans && row.bot) {
                continue;
            }
            #[cfg(feature = "npc_director")]
            let native = along.as_ref().and_then(|values| values.get(index));
            #[cfg(not(feature = "npc_director"))]
            let native: Option<f64> = None;
            let along = native.unwrap_or_else(|| match &mut flow {
                Some(flow) => {
                    number(&flow.call("flow_of", &[row.feet.to_variant()])).unwrap_or(0.0)
                }
                None => -gap(row.feet, bot.feet),
            });
            if best.is_none() || along > furthest {
                best = Some(index);
                furthest = along;
            }
        }
        if flow.is_some() {
            self.leader = Some(best);
        }
        best
    }

    fn current_objective(&mut self) -> Option<usize> {
        usize::try_from(crate::zz_asks::current_objective(&self.game)).ok()
    }

    /// Where a leading stand-in walks: to the objective while there is one to do (and to stand by it while
    /// it is held), then on into the end area.
    fn route_goal(&mut self) -> Vector3 {
        let doc = table(&self.game, "map_doc");
        if let Some(index) = self.current_objective() {
            return list(&doc, "objectives")
                .get(index)
                .map_or(FAR, |objective| {
                    v3(&objective.get("at").unwrap_or_default())
                });
        }
        if self.survival {
            return spawns(&doc).first().copied().unwrap_or(FAR);
        }
        let areas = nested(&doc, "areas");
        let Some(end) = list(&areas, "end").into_iter().next() else {
            return FAR;
        };
        let low = v3(&end.get("min").unwrap_or_default());
        let size = v3(&end.get("max").unwrap_or_default()) - low;
        low + size * 0.5 - up(size.y * 0.5 - 0.2)
    }

    /// Works the current objective when the team is there: walks to it and holds E.
    fn objective(&mut self, bot: &mut Bot) -> bool {
        let Some(index) = self.current_objective() else {
            return false;
        };
        let state = self
            .game
            .get("objective_states")
            .try_to::<AnyArray>()
            .ok()
            .and_then(|states| states.get(index));
        if text(state) != "waiting" {
            return false;
        }
        let objectives = list(&table(&self.game, "map_doc"), "objectives");
        let Some(objective) = objectives.get(index) else {
            return false;
        };
        let at = v3(&objective.get("at").unwrap_or_default());

        // Only once the leader is near it: a stand-in that ran ahead and started an alarm on its own is a
        // stand-in that killed the team.
        if let Some(leader) = self.leader(bot) {
            let row = &self.rows[leader];
            if row.who != bot.who && gap(row.feet, at) > 12.0 {
                return false;
            }
        }
        if gap(bot.eye, at) <= real(objective, "radius", 0.0) + 0.4 {
            bot.aim(at);
            if text(objective.get("kind")) == "use" {
                bot.act(ACT_USE, true);
            }
            return true;
        }
        self.walk_to(bot, at);
        true
    }

    /// Seconds a stand-in may want something (an item, a place) and not move or act before it is given
    /// another goal (`zz_bot_idle_seconds`).
    fn watch_idle(&mut self, bot: &mut Bot) {
        let limit = self.conf("bot_idle_seconds");
        let here = bot.feet;
        let anchor = bot.place("idle_at");
        let pick = bot.number("pick", -1);
        let acting = bot.cmd.buttons & FIRE != 0
            || !bot.using().is_empty()
            || read::<bool>(&bot.who, "shove_held")
            || read::<i64>(&bot.who, "life") != 0
            || is_pinned(&bot.who)
            || Self::carries(bot);
        let wants = pick >= 0 || bot.cmd.walk.length() > 0.3;
        if limit <= 0.0
            || acting
            || !wants
            || anchor == FAR
            || gap(here, anchor) > self.conf("bot_stuck_radius")
        {
            bot.note("idle_at", here);
            bot.note("idle_since", self.now);
            return;
        }
        if self.now - bot.time("idle_since", self.now) < limit {
            return;
        }
        bot.note("idle_since", self.now);
        bot.note("idle_fixes", bot.number("idle_fixes", 0) + 1);
        bot.note("path", PackedVector3Array::new());
        let mut how = "new goal";
        if pick >= 0 && object(self.game.get("loot")).is_some() {
            self.give_up_pick(bot, pick);
        } else {
            let hold = self.hold_of(bot);
            if self.relocate(bot, hold) {
                how = "relocated";
            }
        }
        let with = [
            bot.who.to_variant(),
            here.to_variant(),
            pick.to_variant(),
            how.to_variant(),
            limit.to_variant(),
        ];
        paths::log_idle(&mut self.owner, &with);
    }
}

/// The stand-ins of one match.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzBots {
    kept: Kept,
}

impl GSSimZzBots {
    /// Reads the team, runs `work` on it and keeps what outlives the call. Nothing is borrowed while `work`
    /// runs, so a hook it calls may come back here.
    fn run<T: Default>(
        this: &mut Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        work: impl FnOnce(&mut Drive) -> T,
    ) -> T {
        let kept = std::mem::take(&mut this.bind_mut().kept);
        let Some(mut drive) = Drive::gather(owner, ray, kept) else {
            return T::default();
        };
        let out = work(&mut drive);
        this.bind_mut().kept = drive.kept;
        out
    }

    /// One stand-in outside the drive, for the suites and probes that ask about a single one.
    fn one<T: Default>(
        this: &mut Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        (who, command, memory): (Gd<Object>, Option<Gd<Object>>, VarDictionary),
        work: impl FnOnce(&mut Drive, &mut Bot) -> T,
    ) -> T {
        Self::run(this, owner, ray, |drive| {
            // Without a command only a question was asked, and nothing is written back.
            let answers = command.is_none();
            let on = command.unwrap_or_else(|| RefCounted::new_gd().upcast());
            let mut bot = Bot::new(who, memory, Cmd::load(on));
            if !answers {
                // Steered by hand: the view turns by the time since it was last steered, one tick at least.
                let since = drive.now - bot.time("now", f64::NAN);
                let tick =
                    1.0 / f64::from(Engine::singleton().get_physics_ticks_per_second().max(1));
                bot.dt = if since > 0.0 { since.min(0.25) } else { tick };
                bot.note("now", drive.now);
            }
            let out = work(drive, &mut bot);
            if !answers {
                bot.cmd.store();
            }
            out
        })
    }
}

#[godot_api]
impl GSSimZzBots {
    #[func]
    fn stock_ray(mut owner: Gd<Object>) -> Option<Gd<GSSimSightRay>> {
        let _entered = crate::stock::entered(&owner, "_stock_ray");
        let game = object(owner.get("game"))?;
        stock_ray(&mut owner, &game)
    }

    #[func]
    fn look(mut owner: Gd<Object>, team: AnyArray) {
        let _entered = crate::stock::entered(&owner, "_look");
        let Some(game) = object(owner.get("game")) else {
            return;
        };
        let ray = stock_ray(&mut owner, &game);
        look_team(&mut owner, team, ray);
    }

    #[func]
    fn see_zombie(&self, player: Gd<Object>, npc: Gd<Object>, mut owner: Gd<Object>) -> bool {
        let Some(game) = object(owner.get("game")) else {
            return false;
        };
        let Some((_, eye)) = crate::zz_survivor::stand(&player) else {
            return false;
        };
        let flashed = read::<bool>(&player, "flashed");
        [false, true].into_iter().any(|head| {
            let point = super::bots_drive::part(&mut owner, &npc, head);
            super::bots_drive::visible(&mut owner, &game, flashed, eye, point)
        })
    }

    #[func]
    fn sight_point(mut owner: Gd<Object>, npc: Gd<Object>, head: bool) -> Vector3 {
        super::bots_drive::part(&mut owner, &npc, head)
    }

    #[func]
    fn sees_from(mut owner: Gd<Object>, flashed: bool, eye: Vector3, at: Vector3) -> bool {
        let _entered = crate::stock::entered(&owner, "_sees_from");
        let Some(game) = object(owner.get("game")) else {
            return false;
        };
        super::bots_drive::visible(&mut owner, &game, flashed, eye, at)
    }

    #[func]
    fn drive_team(owner: Gd<Object>, delta: f64) {
        if let Some(game) = object(owner.get("game")) {
            drive_team(&game, delta)
        }
    }

    /// One tick of every stand-in in `team`: decides, aims, walks, and hands each command to its controller.
    /// `memories` is the owner's own table, player id to memory.
    #[func(gd_self)]
    fn drive(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        team: AnyArray,
        ray: Option<Gd<GSSimSightRay>>,
        mut commands: Gd<Script>,
        memories: AnyDictionary,
    ) {
        crate::calls::hit("GSSimZzBots.drive");
        Self::run(&mut this, owner, ray, |drive| {
            drive.looked = !drive.idle;
            for who in team.iter_shared().filter_map(object) {
                let Some(cmd) = Drive::command(&who, &mut commands) else {
                    continue;
                };
                let known =
                    memory(&who, &memories).or_else(|| persona::make(&mut drive.owner, &who));
                let Some(known) = known else {
                    continue;
                };
                let mut bot = Bot::new(who, known, cmd);
                bot.who.set("actions", &0i64.to_variant());
                bot.shove(false);
                let (yaw, pitch) = (bot.cmd.yaw, bot.cmd.pitch);
                if let Some(aim) = &mut bot.aim {
                    aim.view_from(yaw, pitch);
                }
                let since = drive.now - bot.time("now", f64::NAN);
                bot.dt = if since.is_nan() {
                    0.0
                } else {
                    since.clamp(0.0, 0.25)
                };
                bot.note("now", drive.now);
                if !drive.idle {
                    drive.decide(&mut bot);
                    drive.pulse_trigger(&mut bot);
                    drive.watch_idle(&mut bot);
                }
                bot.cmd.store();
                bot.note("last_command", bot.cmd.on.clone());
                bot.note("aiming", bot.aiming);
                if let Some(mut controller) = object(bot.who.get("controller")) {
                    #[cfg(all(
                        feature = "killview",
                        feature = "motor",
                        feature = "players",
                        feature = "events",
                        feature = "weapon",
                        feature = "present",
                        feature = "volumes"
                    ))]
                    {
                        static CONTROLLER: crate::stock::Stock =
                            crate::stock::Stock::new("gs_fps_controller.gd", &["apply_command"]);
                        if CONTROLLER.extends(&controller) && CONTROLLER.own(&controller) == 0 {
                            crate::player_controller::drive::take_command(
                                controller,
                                Some(bot.cmd.on.clone()),
                            );
                            continue;
                        }
                    }
                    controller.call("apply_command", &[bot.cmd.on.to_variant()]);
                }
            }
        });
    }

    /// Whether `who` may fire at `npc` now.
    #[func(gd_self)]
    fn fire_ok(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        who: Gd<Object>,
        memory: VarDictionary,
        npc: Gd<Object>,
    ) -> bool {
        crate::calls::hit("GSSimZzBots.fire_ok");
        Self::one(&mut this, owner, ray, (who, None, memory), |drive, bot| {
            drive.fire_ok(bot, &npc)
        })
    }

    /// The nearest zombie `who` would fight.
    #[func(gd_self)]
    fn threat(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        who: Gd<Object>,
        memory: VarDictionary,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimZzBots.threat");
        Self::one(&mut this, owner, ray, (who, None, memory), |drive, bot| {
            drive.threat(bot)
        })
    }

    /// Whether `who` sees the point `at`.
    #[func(gd_self)]
    fn sees(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        who: Gd<Object>,
        at: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimZzBots.sees");
        let none = VarDictionary::new();
        Self::one(&mut this, owner, ray, (who, None, none), |drive, bot| {
            drive.sees(bot, at)
        })
    }

    /// Whether a teammate stands in the line of a shot at `at`.
    #[func(gd_self)]
    fn friend_in_way(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        who: Gd<Object>,
        at: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimZzBots.friend_in_way");
        let none = VarDictionary::new();
        Self::one(&mut this, owner, ray, (who, None, none), |drive, bot| {
            drive.friend_in_way(bot, at)
        })
    }

    /// Picks the weapon slot for `npc`, as the player's wanted slot.
    #[func(gd_self)]
    fn choose_slot(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        who: Gd<Object>,
        memory: VarDictionary,
        npc: Gd<Object>,
    ) {
        crate::calls::hit("GSSimZzBots.choose_slot");
        Self::one(&mut this, owner, ray, (who, None, memory), |drive, bot| {
            drive.choose_slot(bot, &npc);
        });
    }

    /// Whether `who` would swap what it carries for the weapon `id`.
    #[func(gd_self)]
    fn wants_weapon(mut this: Gd<Self>, owner: Gd<Object>, who: Gd<Object>, id: Variant) -> bool {
        crate::calls::hit("GSSimZzBots.wants_weapon");
        let none = VarDictionary::new();
        Self::one(&mut this, owner, None, (who, None, none), |drive, bot| {
            drive.wants_weapon(bot, &id)
        })
    }

    /// Where `who` stands on a survival map.
    #[func(gd_self)]
    fn hold_of(mut this: Gd<Self>, owner: Gd<Object>, who: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimZzBots.hold_of");
        let none = VarDictionary::new();
        Self::one(&mut this, owner, None, (who, None, none), |drive, bot| {
            drive.hold_of(bot)
        })
    }

    /// Goes for the nearest thing worth picking up, writing `command`. True when there is one.
    #[func(gd_self)]
    fn pick_up(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        who: Gd<Object>,
        command: Gd<Object>,
        memory: VarDictionary,
    ) -> bool {
        crate::calls::hit("GSSimZzBots.pick_up");
        Self::one(
            &mut this,
            owner,
            ray,
            (who, Some(command), memory),
            |drive, bot| drive.pick_up(bot, None),
        )
    }

    /// Whether there is a way on foot from `who` to `at`.
    #[func(gd_self)]
    fn can_walk_to(mut this: Gd<Self>, owner: Gd<Object>, who: Gd<Object>, at: Vector3) -> bool {
        crate::calls::hit("GSSimZzBots.can_walk_to");
        let none = VarDictionary::new();
        Self::one(&mut this, owner, None, (who, None, none), |drive, bot| {
            drive.can_walk_to(bot, at)
        })
    }

    /// Steers `who` one tick toward `goal`, writing `command`.
    #[func(gd_self)]
    fn walk_to(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        who: Gd<Object>,
        command: Gd<Object>,
        goal: Vector3,
        memory: VarDictionary,
    ) {
        crate::calls::hit("GSSimZzBots.walk_to");
        Self::one(
            &mut this,
            owner,
            None,
            (who, Some(command), memory),
            |drive, bot| {
                drive.walk_to(bot, goal);
            },
        );
    }

    /// One tick of acting by persona, writing `command`. False when there is nothing to do.
    #[func(gd_self)]
    fn persona_act(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        who: Gd<Object>,
        command: Gd<Object>,
        memory: VarDictionary,
    ) -> bool {
        crate::calls::hit("GSSimZzBots.persona_act");
        Self::one(
            &mut this,
            owner,
            ray,
            (who, Some(command), memory),
            |drive, bot| drive.persona_act(bot),
        )
    }
}

pub(super) static BOTS: crate::stock::Stock = crate::stock::Stock::new(
    "zz_bots.gd",
    &[
        "drive",
        "_deciding",
        "_look",
        "_stock_ray",
        "_sees_from",
        "_sees_zombie",
        "_aim_point",
        "_head_point",
    ],
);

fn stock_ray(owner: &mut Gd<Object>, game: &Gd<Object>) -> Option<Gd<GSSimSightRay>> {
    let hooks = BOTS.own(owner);
    if !BOTS.extends(owner) || hooks & 8 != 0 {
        owner.call("_stock_ray", &[]).try_to().ok()
    } else if hooks & 240 != 0 {
        None
    } else {
        wall_ray(game)
    }
}

pub(super) fn look_team(owner: &mut Gd<Object>, team: AnyArray, ray: Option<Gd<GSSimSightRay>>) {
    use crate::{
        game_frame::{num, obj},
        zz_tick::{flag, int},
    };
    static HORDE: crate::stock::Stock =
        crate::stock::Stock::new("zz_horde.gd", &["threat_is_native"]);
    let hooks = BOTS.own(owner);
    if !BOTS.extends(owner) || hooks & 4 != 0 {
        owner.call("_look", vslice![team]);
        return;
    }
    let Some(game) = obj(owner, "game") else {
        return;
    };
    let (Some(mut horde), Some(config), Ok(sight), Ok(memory)) = (
        obj(&game, "horde"),
        obj(&game, "config"),
        owner
            .get("_sight")
            .try_to::<Gd<crate::zz_sight::GSSimZzSight>>(),
        owner.get("_state").try_to::<AnyDictionary>(),
    ) else {
        return;
    };
    let native = if !HORDE.extends(&horde) || HORDE.own(&horde) != 0 {
        horde.call("threat_is_native", &[]).booleanize()
    } else {
        flag(&horde, "crowd_native") && !horde.get("threat_native").is_nil()
    };
    if !native {
        return;
    }
    let hook = if ray.is_some() {
        Callable::invalid()
    } else if hooks & 32 != 0 {
        owner.callable("_sees_zombie")
    } else {
        let Some(bots) = obj(owner, "_bots") else {
            return;
        };
        bots.callable("see_zombie").bindv(&varray![&*owner])
    };
    crate::zz_sight::GSSimZzSight::look(
        sight,
        horde,
        team,
        memory,
        int(&game, "_tick"),
        num(&config, "bot_sight"),
        num(&config, "bot_calm_radius"),
        ray,
        hook,
    );
}

pub(crate) fn drive_team(game: &Gd<Object>, delta: f64) {
    use crate::game_frame::{num, obj};
    use crate::zz_motor_turns::GSSimZzMotorTurns;
    use crate::zz_tick::{flag, global, int};
    let Some(mut owner) = obj(game, "bots") else {
        return;
    };
    let hooks = BOTS.own(&owner);
    if !BOTS.extends(&owner) || hooks & 1 != 0 {
        owner.call("drive", &[delta.to_variant()]);
        return;
    }
    let (Some(config), Ok(players), Ok(memory), Ok(bots), Ok(mut motors), Some(commands)) = (
        obj(game, "config"),
        game.get("players").try_to::<AnyDictionary>(),
        owner.get("_state").try_to::<AnyDictionary>(),
        owner.get("_bots").try_to::<Gd<GSSimZzBots>>(),
        game.get("motor_turns").try_to::<Gd<GSSimZzMotorTurns>>(),
        global("GSFpsCommand").and_then(|script| script.try_cast::<Script>().ok()),
    ) else {
        return;
    };
    let cost = global("GSFrameCost").filter(|script| flag(script, "enabled"));
    let start = cost.as_ref().map_or(0, |_| crate::zz_tick::usec());
    let roster = crate::zz_asks::survivors_array(game);
    let mut held = owner.get("_roster").to::<AnyArray>();
    held.clear();
    for row in roster.iter_shared() {
        held.push(&row);
    }
    owner.set("_roster_live", &true.to_variant());
    let idle = int(game, "phase") == 0;
    let tick = int(game, "_tick");
    let ray = stock_ray(&mut owner, game);
    let team = if hooks & 2 != 0 {
        owner
            .call("_deciding", &[])
            .try_to()
            .unwrap_or_else(|_| crate::any_dict::no_array())
    } else {
        let every = if idle {
            0
        } else {
            int(&config, "bot_decide_every_far").max(1)
        };
        let team = motors.bind_mut().deciding(
            players,
            roster.clone(),
            memory.clone(),
            tick,
            num(&config, "bot_motor_stride_far"),
            every,
        );
        if !idle {
            look_team(&mut owner, team.clone().upcast_any_array(), ray.clone());
        }
        team.upcast_any_array()
    };
    GSSimZzBots::drive(bots, owner.clone(), team, ray, commands, memory.clone());
    if let Ok(mut gait) = owner
        .get("_gait")
        .try_to::<Gd<crate::zz_gait::GSSimZzGait>>()
    {
        gait.bind_mut().drive(roster, crate::any_dict::read(memory));
    }
    owner.set("_roster_live", &false.to_variant());
    if let Some(mut cost) = cost {
        cost.call(
            "add",
            &[StringName::from("zz.bots").to_variant(), start.to_variant()],
        );
    }
}

pub(crate) fn wall_ray(game: &Gd<Object>) -> Option<Gd<GSSimSightRay>> {
    use crate::game_frame::obj;
    use crate::stock::Stock;
    static GAME: Stock = Stock::new("zz_game.gd", &["wall_ray", "clear_between"]);
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        return game.clone().call("wall_ray", &[]).try_to().ok();
    }
    if GAME.own(game) & 2 != 0 {
        return None;
    }
    if let Some(senses) = obj(game, "horde").and_then(|h| obj(&h, "senses"))
        && senses
            .get_script()
            .is_some_and(|script| !script.get_path().to_string().ends_with("/gs_npc_senses.gd"))
    {
        return None;
    }
    let mut rays = obj(game, "sight_rays")?;
    let mut ray = rays.get("_native").try_to::<Gd<GSSimSightRay>>().ok()?;
    let space = game
        .clone()
        .try_cast::<godot::classes::Node3D>()
        .ok()?
        .get_world_3d()?
        .get_direct_space_state()?;
    let mask = crate::zz_asks::world_mask(game);
    if rays.get("_space") != space.to_variant() || crate::zz_tick::int(&rays, "_mask") != mask {
        rays.set("_space", &space.to_variant());
        rays.set("_mask", &mask.to_variant());
        ray.bind_mut().bind(
            Some(space),
            mask,
            Array::new(),
            None,
            None,
            0,
            Vector3::ZERO,
            0.0,
            0.0,
        );
    }
    Some(ray)
}
