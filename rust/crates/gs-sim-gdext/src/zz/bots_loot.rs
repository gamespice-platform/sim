//! What a stand-in picks up, which weapon it holds and how it works the trigger.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::bots_drive::{ACT_USE, Bot, Drive, FAR, FIRE, tables, text};
use super::hazards::{field, number, point, table, whole};
use crate::zz_survivor::{object, read};

/// `GSWeaponDef.Fire.AUTO`.
const AUTO: i64 = 1;
const MODES: [&str; 3] = ["semi", "auto", "burst"];

/// Metres round an item given up on in which nothing else is tried either.
const SAME_CORNER: f32 = 6.5;
const IGNORE_FOR: f64 = 30.0;

/// An item lying about, read once a drive.
#[derive(Clone)]
pub(super) struct Item {
    pub id: i64,
    pub kind: String,
    pub at: Vector3,
    pub what: Variant,
    pub price: i64,
}

fn tagged(def: &Gd<Object>, tag: &str) -> bool {
    def.get("tags")
        .to::<Array<StringName>>()
        .contains(&StringName::from(tag))
}

/// The fire modes a weapon allows, named, each once (`GSWeaponDef.allowed_fire_modes`).
#[cfg(not(feature = "weapon"))]
fn allowed(def: &mut Gd<Object>) -> Vec<String> {
    let names = def.call("allowed_fire_modes", &[]);
    let count = names.call("size", &[]).try_to_relaxed::<i64>().unwrap_or(0);
    (0..count)
        .map(|at| names.call("get", &[at.to_variant()]).to_string())
        .collect()
}

/// `GSBotFireMode.pick`: a game's rule first, then by distance.
fn mode_for(rule: Option<Callable>, distance: f64, names: &[String]) -> Option<String> {
    if names.len() < 2 {
        return None;
    }
    if let Some(rule) = rule.filter(Callable::is_valid) {
        let list: PackedStringArray = names.iter().map(GString::from).collect();
        let told = rule
            .call(&[distance.to_variant(), list.to_variant()])
            .to_string();
        if names.contains(&told) {
            return Some(told);
        }
    }
    let order = if distance >= 30.0 {
        ["semi", "burst", "auto"]
    } else if distance >= 12.0 {
        ["burst", "semi", "auto"]
    } else {
        ["auto", "burst", "semi"]
    };
    order
        .iter()
        .find(|name| names.iter().any(|has| has == *name))
        .map(|name| (*name).to_owned())
}

/// Rounds of one kind carried, and the most that can be.
fn pool(arsenal: &Gd<Object>, kind: &Variant) -> (i64, i64) {
    let Some(ammo) = object(arsenal.get("_ammo")) else {
        return (0, 0);
    };
    let of = |name: &str| {
        let told = crate::zz_asks::dict(&ammo, name)
            .get(kind)
            .unwrap_or_default();
        number(&told).unwrap_or(0.0) as i64
    };
    (of("_pools"), of("_caps"))
}

fn slots(arsenal: &Gd<Object>) -> Vec<(i64, Gd<Object>)> {
    let Ok(slots) = arsenal.get("_slots").try_to::<AnyDictionary>() else {
        return Vec::new();
    };
    let mut out: Vec<_> = slots
        .iter_shared()
        .filter_map(|(at, slot)| Some((at.try_to::<i64>().ok()?, object(slot)?)))
        .collect();
    out.sort_by_key(|(at, _)| *at);
    out
}

fn slot_def(arsenal: &Gd<Object>, slot: i64) -> Option<Gd<Object>> {
    let slot = object(crate::zz_asks::dict(arsenal, "_slots").get(slot)?)?;
    object(slot.get("def"))
}

fn loaded(arsenal: &Gd<Object>, slot: &Gd<Object>, def: &Gd<Object>) -> bool {
    if read::<i64>(slot, "magazine") > 0 || read::<bool>(def, "infinite_reserve") {
        return true;
    }
    let kind = def.get("ammo_type");
    kind.to_string().is_empty() || pool(arsenal, &kind).0 >= 1
}

pub(super) fn low_on_ammo(bot: &Bot) -> bool {
    let Some(arsenal) = bot.arsenal() else {
        return false;
    };
    let Some(ammo) = object(arsenal.get("_ammo")) else {
        return false;
    };
    let Ok(caps) = ammo.get("_caps").try_to::<AnyDictionary>() else {
        return false;
    };
    caps.iter_shared().any(|(kind, _)| {
        let (has, cap) = pool(&arsenal, &kind);
        (has as f64) < cap as f64 * 0.3
    })
}

impl Drive {
    pub fn has_primary(&mut self, bot: &Bot) -> bool {
        if self.kept.primary.is_none() {
            let told = super::bots::loadout::primary(&mut self.owner);
            self.kept.primary = Some(told.to_vec());
        }
        let Some(arsenal) = bot.arsenal() else {
            return false;
        };
        let held = crate::zz_asks::dict(&arsenal, "_slots");
        self.kept
            .primary
            .iter()
            .flatten()
            .any(|slot| held.contains_key(*slot))
    }

    /// Picks the fire mode for the distance, and lets go of the trigger between single shots.
    pub fn pulse_trigger(&mut self, bot: &mut Bot) {
        if bot.cmd.buttons & FIRE == 0 {
            return;
        }
        let (Some(mut arsenal), Some(mut def)) = (bot.arsenal(), bot.held()) else {
            return;
        };
        let threat = bot.memory.get("threat").and_then(object);
        if let Some(npc) = threat
            && read::<i64>(&arsenal, "_switch_done_tick") < 0
        {
            #[cfg(feature = "weapon")]
            let names = crate::gs_weapon::turn::fire_modes_available(&arsenal)
                .iter_shared()
                .map(|mode| MODES.get(mode as usize).copied().unwrap_or("").to_owned())
                .collect::<Vec<_>>();
            #[cfg(not(feature = "weapon"))]
            let names = allowed(&mut def);
            let gap = bot.feet.distance_to(Self::place_of(&npc));
            let rule =
                object(self.owner.get("_fire_modes")).and_then(|of| of.get("rule").try_to().ok());
            let want = mode_for(rule, f64::from(gap), &names);
            if let Some(mode) = want.and_then(|want| MODES.iter().position(|name| *name == want)) {
                #[cfg(feature = "weapon")]
                crate::gs_weapon::turn::GSSimArsenalTurn::set_fire_mode(
                    arsenal.clone(),
                    mode as i64,
                );
                #[cfg(not(feature = "weapon"))]
                arsenal.call("set_fire_mode", &[(mode as i64).to_variant()]);
            }
        }
        #[cfg(feature = "weapon")]
        let mode = crate::gs_weapon::turn::fire_mode(&arsenal);
        #[cfg(not(feature = "weapon"))]
        let mode = number(&arsenal.call("fire_mode", &[])).unwrap_or(-1.0) as i64;
        if mode != AUTO && self.tick % 6 >= 3 {
            bot.cmd.press(FIRE, false);
        }
    }

    /// Everything lying about.
    pub fn items(&mut self) -> Vec<Item> {
        if let Some(items) = &self.items {
            return items.clone();
        }
        let items: Vec<Item> = object(self.game.get("loot"))
            .map(|loot| table(&loot, "entries"))
            .unwrap_or_default()
            .iter_shared()
            .filter_map(|(id, entry)| {
                let entry = crate::any_dict::element(&entry);
                Some(Item {
                    id: id.try_to().ok()?,
                    kind: text(entry.get("kind")),
                    at: point(&entry, "at"),
                    what: entry.get("item").unwrap_or_default(),
                    price: whole(&entry, "price"),
                })
            })
            .collect();
        self.items = Some(items.clone());
        items
    }

    pub fn give_up_pick(&mut self, bot: &mut Bot, id: i64) {
        let at = self
            .items()
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.at);
        bot.note("pick", -1);
        bot.drop("pick_blocked");
        bot.note("pick_ignore", if at.is_some() { id } else { -1 });
        bot.note("pick_ignore_until", self.now + IGNORE_FOR);
        bot.note("pick_ignore_at", at.unwrap_or(FAR));
    }

    /// Goes for the nearest thing it wants within `reach` metres, and takes it.
    pub fn pick_up(&mut self, bot: &mut Bot, reach: Option<f64>) -> bool {
        let usual = self.conf("bot_pick_up_reach");
        let reach = reach.unwrap_or(usual);
        if self.game.get("loot").is_nil() {
            return self.pick_up_drop(bot, reach);
        }
        let items = self.items();
        let find = |id: i64| items.iter().find(|item| item.id == id);
        let mut kept = bot.number("pick", -1);
        if kept >= 0 && (find(kept).is_none() || self.now > bot.time("pick_until", 0.0)) {
            self.give_up_pick(bot, kept);
            kept = -1;
        }
        let (skip, skip_at) = if self.now < bot.time("pick_ignore_until", -1.0) {
            (bot.number("pick_ignore", -1), bot.place("pick_ignore_at"))
        } else {
            (-1, FAR)
        };
        let Some(best) = self.best_pick(bot, &items, reach, kept, skip, skip_at) else {
            bot.note("pick", -1);
            return self.pick_up_drop(bot, reach);
        };
        let at = best.at;
        if best.id != kept {
            bot.note("pick", best.id);
            bot.drop("pick_blocked");
            let more = (reach - usual).max(0.0) / 3.0;
            bot.note(
                "pick_until",
                self.now + self.conf("bot_pick_up_give_up") + more,
            );
            if !self.can_walk_to(bot, at) {
                self.give_up_pick(bot, best.id);
                return false;
            }
            bot.note("pick_judged_at", at);
        } else {
            let judged = bot.place("pick_judged_at");
            let moved = judged.is_finite() && at.distance_to(judged) > 1.0;
            if moved && !self.can_walk_to(bot, at) {
                self.give_up_pick(bot, best.id);
                return false;
            }
            if moved || !judged.is_finite() {
                bot.note("pick_judged_at", at);
            }
        }
        let mut in_reach = f64::from(bot.eye.distance_to(at)) <= self.conf("use_reach");
        if in_reach {
            if self.clear(bot.eye, at + Vector3::UP * 0.35) {
                bot.drop("pick_blocked");
            } else {
                let since = bot.time("pick_blocked", self.now);
                bot.note("pick_blocked", since);
                if self.now - since > self.conf("bot_pick_blocked_give_up") {
                    self.give_up_pick(bot, best.id);
                    return false;
                }
                in_reach = false;
            }
        }
        if !in_reach {
            self.walk_to(bot, at);
            return true;
        }
        bot.aim(at + Vector3::UP * 0.25);
        // A press is an edge: held forever it takes one thing and no more. A box being opened is held.
        let opening = best.kind == "box" && bot.using() == "loot";
        let lets_go =
            !opening && self.tick % 6 >= 3 && (self.on("bot_repress_use") || best.kind != "box");
        bot.act(ACT_USE, !lets_go);
        true
    }

    /// What it was going for if that is still worth it, else the nearest thing it wants.
    fn best_pick(
        &mut self,
        bot: &Bot,
        items: &[Item],
        reach: f64,
        kept: i64,
        skip: i64,
        skip_at: Vector3,
    ) -> Option<Item> {
        let mut near: Vec<(f64, &Item)> = items
            .iter()
            .filter(|item| item.id != skip && item.at.distance_to(skip_at) > SAME_CORNER)
            .map(|item| (f64::from(bot.feet.distance_to(item.at)), item))
            .filter(|(gap, item)| *gap <= reach || item.id == kept)
            .collect();
        near.sort_by(|a, b| {
            (a.1.id != kept)
                .cmp(&(b.1.id != kept))
                .then(a.0.total_cmp(&b.0))
        });
        let points: i64 = read(&bot.who, "points");
        let low = low_on_ammo(bot);
        near.into_iter()
            .find(|(_, item)| {
                item.price <= points
                    && self.wants(bot, item, low)
                    && self.clear_of_people(bot, item.at) == item.at
                    && !self.refused(bot, item.id)
            })
            .map(|(_, item)| item.clone())
    }

    fn refused(&self, bot: &Bot, id: i64) -> bool {
        object(self.game.get("spawners"))
            .is_some_and(|mut spawners| super::bots::loadout::refused(&mut spawners, &bot.who, id))
    }

    fn wants(&mut self, bot: &Bot, item: &Item, low: bool) -> bool {
        let has = |name: &str| read::<i64>(&bot.who, name) > 0;
        match item.kind.as_str() {
            "medkit" => !has("medkits"),
            "pills" => !has("pills"),
            "defib" => self.on("bot_defib") && !has("defibs"),
            "ammo" => low,
            "box" => {
                self.on("bot_open_boxes")
                    && (self.conf("box_carry") <= 0.0
                        || (object(self.game.get("boxes")).is_some()
                            && (crate::zz_asks::list(&bot.who, "carried").len() as f64)
                                < self.conf("box_carry")))
            }
            "weapon" | "throwable" => self.wants_weapon(bot, &item.what),
            _ => false,
        }
    }

    fn pick_up_drop(&mut self, bot: &mut Bot, reach: f64) -> bool {
        if bot.arsenal().is_none() {
            return false;
        }
        if self.drops.is_none() {
            self.drops = Some(self.dropped());
        }
        let mut near: Vec<(f64, Variant, Vector3)> = self
            .drops
            .iter()
            .flatten()
            .map(|(id, at)| (f64::from(bot.feet.distance_to(*at)), id.clone(), *at))
            .filter(|(gap, ..)| *gap <= reach)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, _, at)) = near
            .into_iter()
            .find(|(_, id, _)| self.wants_weapon(&*bot, id))
        else {
            return false;
        };
        if !self.can_walk_to(bot, at) {
            return false;
        }
        self.walk_to(bot, at);
        true
    }

    /// The weapons people dropped: which, and where.
    fn dropped(&self) -> Vec<(Variant, Vector3)> {
        let drops =
            object(self.game.get("weapon_layer")).and_then(|layer| object(layer.get("drops")));
        let Some(mut drops) = drops else {
            return Vec::new();
        };
        if let Some(found) = super::bots::loadout::dropped(&drops) {
            return found;
        }
        if number(&drops.call("count", &[])).unwrap_or(0.0) <= 0.0 {
            return Vec::new();
        }
        tables(&drops.call("snapshot", &[]))
            .iter()
            .filter_map(|drop| {
                let at: Transform3D = drop.get("at")?.try_to().ok()?;
                let state = crate::any_dict::element(&drop.get("state")?);
                Some((state.get("id")?, at.origin))
            })
            .collect()
    }

    pub fn wants_weapon(&mut self, bot: &Bot, id: &Variant) -> bool {
        let Some(arsenal) = bot.arsenal() else {
            return true;
        };
        let new = self.fact(id);
        if !new.known {
            return false;
        }
        let Some(old) = slot_def(&arsenal, new.slot) else {
            return true;
        };
        !new.explosive
            && new.rating > self.fact(&old.get("id")).rating * self.conf("bot_upgrade_ratio")
    }

    /// Asks for the best loaded weapon for this zombie at this distance.
    pub fn choose_slot(&mut self, bot: &mut Bot, npc: &Gd<Object>) {
        let Some(arsenal) = bot.arsenal() else {
            return;
        };
        if read::<i64>(&arsenal, "_switch_done_tick") >= 0 || read::<bool>(&arsenal, "_reloading") {
            return;
        }
        let gap = f64::from(bot.feet.distance_to(Self::place_of(npc)));
        let big = Self::kind_of(npc) != "common";
        let current: i64 = read(&arsenal, "_current");
        let mut best = (0.0, -1);
        for (at, slot) in slots(&arsenal) {
            let Some(def) = object(slot.get("def")) else {
                continue;
            };
            if tagged(&def, "melee") || tagged(&def, "thrown") || !loaded(&arsenal, &slot, &def) {
                continue;
            }
            let fact = self.fact(&def.get("id"));
            if fact.explosive && (gap < self.conf("bot_blast_safe") || !big) {
                continue;
            }
            let mut score = fact.rating;
            if at == current {
                score *= self.conf("bot_upgrade_ratio");
            }
            if fact.explosive {
                score += self.conf("bot_launcher_bonus");
            }
            if score > best.0 {
                best = (score, at);
            }
        }
        if best.1 > 0 && best.1 != current {
            bot.who.set("wanted_slot", &best.1.to_variant());
        }
    }

    /// Reloads a weapon half empty while nothing is about.
    pub fn half_empty(bot: &Bot) -> bool {
        let Some(arsenal) = bot.arsenal() else {
            return false;
        };
        let slot = crate::zz_asks::dict(&arsenal, "_slots")
            .get(&arsenal.get("_current"))
            .and_then(object);
        let Some(slot) = slot else {
            return false;
        };
        let size = object(slot.get("def")).map_or(0.0, |def| field(&def, "magazine"));
        size > 0.0 && field(&slot, "magazine") < size * 0.5
    }
}
