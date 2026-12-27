//! `GSSimZzCarryWatch`: whether Zombie Zone's carry-weight rules moved this tick, and whose load must be weighed
//! again (`zz_carry.gd`, `zz_game.gd`). The answers are "no" and "nobody" on nearly every tick.

use crate::names::{held, names, read, write};
use crate::zz_survivor::object;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// The settings the rules are made of.
const RULES: [&str; 9] = [
    "weight_enabled",
    "weight_limit",
    "weight_multiplier",
    "weight_slot_capacity",
    "weight_over_limit",
    "weight_slow_floor",
    "weight_backpack_tiers",
    "weight_backpack_prices",
    "weight_modifiers",
];

names!(Keys {
    weapons,
    arsenal,
    carry_dirty,
    what,
    who,
    handler,
    stacks
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzCarryWatch {
    k: Keys,
    #[init(val = RULES.map(StringName::from))]
    rules: [StringName; RULES.len()],
    /// The settings and the stacks of each named box effect the last answer was given for.
    seen: Option<(Vec<Variant>, Vec<i64>)>,
}

impl GSSimZzCarryWatch {
    /// How many of the game-wide box effect `name` are in force (`ZzBoxes.stacks_of`).
    fn stacks(&self, effects: &AnyArray, name: &str) -> i64 {
        for effect in effects.iter_shared() {
            let Ok(effect) = effect.try_to::<AnyDictionary>() else {
                continue;
            };
            let text =
                |key: &StringName| effect.get(key).unwrap_or_default().stringify().to_string();
            if effect.contains_key(&self.k.handler)
                && text(&self.k.who).is_empty()
                && text(&self.k.what) == name
            {
                let stacks = effect.get(&self.k.stacks).unwrap_or_default();
                return stacks.try_to().unwrap_or(0);
            }
        }
        0
    }
}

#[godot_api]
impl GSSimZzCarryWatch {
    /// Whether a `weight_*` setting of `config`, or the stacks of a box effect its `weight_modifiers` name, differ
    /// from the last call; true on the first.
    #[func]
    fn moved(&mut self, config: Gd<Object>, effects: AnyArray) -> bool {
        crate::calls::hit("GSSimZzCarryWatch.moved");
        let rules: Vec<Variant> = self.rules.iter().map(|rule| config.get(rule)).collect();
        let modifiers = rules[RULES.len() - 1].stringify().to_string();
        let stacks: Vec<i64> = modifiers
            .split(',')
            .filter_map(|item| item.split_once('='))
            .map(|(name, _)| self.stacks(&effects, name.trim()))
            .collect();
        let now = Some((rules, stacks));
        if now == self.seen {
            return false;
        }
        self.seen = now;
        true
    }

    /// The armed players whose load changed (`carry_dirty`, which this clears), or every armed player with `all`.
    #[func]
    fn due(&self, players: AnyDictionary, all: bool) -> VarArray {
        crate::calls::hit("GSSimZzCarryWatch.due");
        let mut out = VarArray::new();
        for (_, player) in players.iter_shared() {
            let Some(mut player) = object(player) else {
                continue;
            };
            if !all && !read::<bool>(&player, &self.k.carry_dirty) {
                continue;
            }
            let armed = held::<Object>(&player, &self.k.weapons)
                .and_then(|weapons| held::<Object>(&weapons, &self.k.arsenal))
                .is_some();
            if armed {
                write(&mut player, &self.k.carry_dirty, false);
                out.push(&player.to_variant());
            }
        }
        out
    }
}
