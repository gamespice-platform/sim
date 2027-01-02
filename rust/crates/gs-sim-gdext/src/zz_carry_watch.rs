//! `GSSimZzCarryWatch`: whether Zombie Zone's carry-weight rules moved this tick, and whose load must be weighed
//! again (`zz_carry.gd`, `zz_game.gd`). The answers are "no" and "nobody" on nearly every tick.

use crate::names::{held, names, read, write};
use crate::zz_survivor::object;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// The settings the rules are made of.
#[cfg(feature = "weapon")]
pub(crate) mod wire;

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
                return stacks.try_to_relaxed().unwrap_or(0);
            }
        }
        0
    }
}

#[godot_api]
impl GSSimZzCarryWatch {
    /// `zz_weight_modifiers` as read: name to [weight factor, limit factor, limit addition], each per stack.
    #[func]
    fn modifiers_of(text: GString) -> VarDictionary {
        crate::calls::hit("GSSimZzCarryWatch.modifiers_of");
        let mut out = VarDictionary::new();
        for (name, row) in specs(&text.to_string()) {
            out.set(name.as_str(), &varray![row[0], row[1], row[2]]);
        }
        out
    }

    /// A comma-separated setting as numbers; what is none is left out.
    #[func]
    fn floats_of(text: GString) -> PackedFloat32Array {
        crate::calls::hit("GSSimZzCarryWatch.floats_of");
        parse(&text.to_string())
    }

    #[func]
    fn weight_scale(controller: Obj, scale: f64) {
        crate::calls::hit("GSSimZzCarryWatch.weight_scale");
        crate::zz_modifiers::ZzModifiers::default().weight(&controller, scale)
    }

    /// Whether a `weight_*` setting of `config`, or the stacks of a box effect its `weight_modifiers` name, differ
    /// from the last call; true on the first.
    #[func]
    pub(crate) fn moved(&mut self, config: Gd<Object>, effects: AnyArray) -> bool {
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

type Obj = Gd<Object>;
static LAYER: crate::stock::Stock = crate::stock::Stock::new("zz_carry.gd", &["sync", "loaded"]);
static GAME: crate::stock::Stock = crate::stock::Stock::new("zz_game.gd", &["_weigh"]);
static CARRY: crate::stock::Stock = crate::stock::Stock::new(
    "gs_weapon_carry.gd",
    &["speed_scale", "set_modifier", "clear_modifier", "modifiers"],
);

fn parse(text: &str) -> PackedFloat32Array {
    text.split(',')
        .filter_map(|n| n.trim().parse::<f32>().ok())
        .collect()
}

/// `a=1.2,b=1/0.8/-2`: weight factor, limit factor and limit addition of each named effect.
fn specs(text: &str) -> Vec<(String, [f64; 3])> {
    text.split(',')
        .filter_map(|item| item.trim().split_once('='))
        .map(|(name, values)| {
            let mut row = [1.0, 1.0, 0.0];
            let values = values.split('/').filter(|s| !s.is_empty());
            for (slot, value) in row.iter_mut().zip(values) {
                if let Ok(number) = value.trim().parse() {
                    *slot = number;
                }
            }
            (name.trim().to_owned(), row)
        })
        .collect()
}

fn modifiers(watch: &GSSimZzCarryWatch, carry: &mut Obj, text: &str, effects: &AnyArray) {
    let mut current = carry.get("_mods").to::<VarDictionary>();
    let mut names = std::collections::HashSet::new();
    for (name, row) in specs(text) {
        let key = StringName::from(format!("fx_{name}").as_str());
        names.insert(key.clone());
        let count = watch.stacks(effects, &name);
        if count <= 0 {
            if CARRY.own(carry) & 4 != 0 {
                carry.call("clear_modifier", vslice![key]);
            } else if current.remove(&key).is_some() {
                carry.emit_signal("changed", &[]);
            }
            continue;
        }
        let factor = row[0].powf(count as f64);
        let limit = row[1].powf(count as f64);
        let extra = row[2] * count as f64;
        if CARRY.own(carry) & 2 != 0 {
            carry.call("set_modifier", vslice![key, factor, limit, extra]);
            continue;
        }
        let mut values = VarDictionary::new();
        values.set("weight", factor.max(0.0));
        values.set("limit", limit.max(0.0));
        values.set("add", extra);
        if current
            .get(&key)
            .is_none_or(|old| old != values.to_variant())
        {
            current.set(&key, &values);
            carry.emit_signal("changed", &[]);
        }
    }
    let mut old: Vec<_> = current
        .keys_array()
        .iter_shared()
        .map(|v| v.to::<StringName>())
        .collect();
    old.sort_by_key(|key| key.to_string());
    for key in old {
        if names.contains(&key) {
            continue;
        }
        if CARRY.own(carry) & 4 != 0 {
            carry.call("clear_modifier", vslice![key]);
        } else if current.remove(&key).is_some() {
            carry.emit_signal("changed", &[]);
        }
    }
}

pub(crate) fn sync(watch: &GSSimZzCarryWatch, layer: &mut Obj, config: &Obj, effects: &AnyArray) {
    let Ok(mut carry) = layer.get("carry").try_to::<Obj>() else {
        return;
    };
    let enable = config.get("weight_enabled").booleanize();
    let enabled = enable && !layer.get("mirror").booleanize();
    carry.set("enabled", &enabled.to_variant());
    let fallback = config.get("weight_limit");
    let base = if let Some(def) = crate::zz_asks::default_class() {
        let value = def.get("carry_limit");
        if !value.is_nil() && crate::game_frame::float(&value) >= 0. {
            value
        } else {
            fallback.clone()
        }
    } else {
        crate::stock::constant(layer, "ZzClasses")
            .and_then(|class| class.try_to::<Obj>().ok())
            .map_or_else(
                || fallback.clone(),
                |mut class| class.call("carry_limit", std::slice::from_ref(&fallback)),
            )
    };
    carry.set("base_limit", &base);
    carry.set("multiplier", &config.get("weight_multiplier"));
    let capacity = if enable {
        config.get("weight_slot_capacity")
    } else {
        1i64.to_variant()
    };
    carry.set("slot_capacity", &capacity);
    let drop = config.get("weight_over_limit").stringify() == "drop";
    carry.set("over_limit", &i64::from(drop).to_variant());
    carry.set("slow_floor", &config.get("weight_slow_floor"));
    let tiers = parse(&config.get("weight_backpack_tiers").stringify().to_string());
    carry.set("backpack_tiers", &tiers.to_variant());
    let prices: PackedInt32Array =
        parse(&config.get("weight_backpack_prices").stringify().to_string())
            .as_slice()
            .iter()
            .map(|v| *v as i32)
            .collect();
    layer.set("_prices", &prices.to_variant());
    modifiers(
        watch,
        &mut carry,
        &config.get("weight_modifiers").stringify().to_string(),
        effects,
    );
}

pub(crate) fn due(native: &mut Gd<GSSimZzCarryWatch>, layer: &mut Obj, game: &Obj) -> Vec<Variant> {
    let config = game.get("config");
    let boxes = game.get("boxes");
    let changed = if !LAYER.extends(layer) || LAYER.own(layer) & 1 != 0 {
        layer.call("sync", &[config, boxes]).booleanize()
    } else {
        let Some(config) = object(config) else {
            return Vec::new();
        };
        let effects = object(boxes)
            .and_then(|b| b.get("effects").try_to::<AnyArray>().ok())
            .unwrap_or_else(crate::any_dict::no_array);
        let changed = native.bind_mut().moved(config.clone(), effects.clone());
        if changed {
            sync(&native.bind(), layer, &config, &effects)
        }
        changed
    };
    let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
        return Vec::new();
    };
    native.bind().due(players, changed).iter_shared().collect()
}

pub(crate) fn weigh(game: &mut Obj, layer: &Obj, value: &Variant, arsenal: &Obj) {
    let Some(mut player) = object(value.clone()) else {
        return;
    };
    if !GAME.extends(game) || GAME.own(game) != 0 {
        game.call("_weigh", vslice![player, *arsenal]);
        return;
    }
    let Some(mut carry) = object(layer.get("carry")) else {
        return;
    };
    let enabled = carry.get("enabled").booleanize();
    let mut weight = crate::gs_weapon::carry::weight(arsenal);
    if LAYER.own(layer) & 2 != 0 {
        weight = layer.clone().call("loaded", vslice![player, *arsenal]).to();
    } else if enabled && let Some(kits) = object(layer.get("kits")) {
        for (count, price) in [("medkits", "weight_medkit"), ("pills", "weight_pills")] {
            weight += player.get(count).to::<i64>() as f64 * kits.get(price).to::<f64>().max(0.0);
        }
    }
    let limit = crate::gs_weapon::carry::capacity(arsenal);
    let controller = object(player.get("controller"));
    if let Some(mut motor) = controller.as_ref().and_then(|c| object(c.get("motor"))) {
        let fraction = if enabled {
            weight / limit.max(0.1)
        } else {
            0.0
        };
        motor.set("load_fraction", &fraction.to_variant());
    }
    let scale = if CARRY.own(&carry) & 1 != 0 {
        carry.call("speed_scale", vslice![weight, limit]).to()
    } else if !enabled
        || carry.get("over_limit").to::<i64>() != 0
        || weight <= limit
        || weight <= 0.0
    {
        1.0
    } else {
        let floor = carry.get("slow_floor").to::<f64>().clamp(0.05, 1.0);
        (1.0 - (weight - limit) / weight.max(0.001)).clamp(floor, 1.0)
    };
    let prior = player.get("carry_scale").to::<f64>();
    if (scale - prior).abs() > 1e-5 * scale.abs().max(1.0) {
        player.set("carry_scale", &scale.to_variant());
        if let Some(mut controller) = controller {
            static CONTROLLER: crate::stock::Stock = crate::stock::Stock::new(
                "zz_controller.gd",
                &["set_weight_scale", "add_modifier", "remove_modifier"],
            );
            static MOTOR: crate::stock::Stock = crate::stock::Stock::new(
                "gs_fps_motor_base.gd",
                &[
                    "add_modifier",
                    "remove_modifier",
                    "register_modifier",
                    "modifier_index",
                ],
            );
            if CONTROLLER.extends(&controller)
                && CONTROLLER.own(&controller) == 0
                && object(controller.get("motor"))
                    .is_some_and(|motor| MOTOR.extends(&motor) && MOTOR.own(&motor) == 0)
            {
                crate::zz_modifiers::ZzModifiers::default().weight(&controller, scale);
            } else {
                controller.call("set_weight_scale", vslice![scale]);
            }
        }
    }
    game.emit_signal("carry_changed", &[player.get("player_id")]);
}
