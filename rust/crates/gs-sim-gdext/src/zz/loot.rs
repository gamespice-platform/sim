//! Floor loot and the random draws a kill makes. Draws use each layer's own
//! generator, including the common chance draw before a special overrides it.
use crate::any_dict::AnySet as _;
use crate::zz_tick::GSSimZzTick;
use crate::{
    game_frame::{float, num, obj},
    stock::Stock,
    zz_asks::{dict, list, now},
    zz_tick::{Obj, flag, int},
};
use godot::builtin::AnyDictionary;
use godot::classes::{Node3D, PhysicsRayQueryParameters3D, RandomNumberGenerator};
use godot::prelude::*;
use std::f64::consts::TAU;

#[cfg(feature = "weapon")]
pub(crate) mod equipment;
pub(crate) mod opening;
#[cfg(feature = "weapon")]
pub(crate) mod pickup;
#[cfg(feature = "weapon")]
pub(crate) mod shop;
type Rng = Gd<RandomNumberGenerator>;
static LOOT: Stock = Stock::new(
    "zz_loot.gd",
    &[
        "add",
        "remove",
        "_clear_spot",
        "rest",
        "oldest",
        "count_of",
        "exists",
    ],
);
static BOXES: Stock = Stock::new(
    "zz_boxes.gd",
    &[
        "drop",
        "maybe_drop",
        "random_type",
        "_drop_weight",
        "span",
        "_pair",
        "data_of",
        "shown_item",
        "_has_use",
        "_handler",
    ],
);
static DROPS: Stock = Stock::new(
    "zz_drops.gd",
    &[
        "on_kill",
        "_lay",
        "_weapon",
        "rolls_for",
        "setting",
        "item_weights",
        "_box_scale",
        "_cvar",
        "_category_cvar",
        "weights",
    ],
);
static GAME: Stock = Stock::new("zz_game.gd", &["ray_hit"]);
const SPACING: f32 = 0.9;

fn value(row: &AnyDictionary, field: &str, fallback: f64) -> f64 {
    row.get(field).map_or(fallback, |v| float(&v))
}

pub(crate) fn ray(game: &Obj, from: Vector3, to: Vector3) -> Vector3 {
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game.clone().call("ray_hit", vslice![from, to]).to();
    }
    let Some(mut space) = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
        .and_then(|world| world.get_direct_space_state())
    else {
        return Vector3::INF;
    };
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_collision_mask(crate::zz_asks::world_mask(game) as u32);
    query.set_from(from);
    query.set_to(to);
    space
        .intersect_ray(&query)
        .get("position")
        .map_or(Vector3::INF, |v| v.to())
}

fn ground(game: &Obj, at: Vector3, above: f32, below: f32) -> Vector3 {
    let hit = ray(game, at + Vector3::UP * above, at + Vector3::DOWN * below);
    if hit == Vector3::INF { at } else { hit }
}

fn clear_spot(loot: &Obj, game: &Obj, at: Vector3) -> Vector3 {
    if LOOT.own(loot) & 4 != 0 {
        return loot.clone().call("_clear_spot", vslice![at]).to();
    }
    let entries = dict(loot, "entries");
    for ring in 0..4 {
        for step in 0..if ring == 0 { 1 } else { 8 } {
            let angle = TAU * step as f64 / 8. + ring as f64 * 0.4;
            let mut spot = at
                + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * SPACING * ring as f32;
            if ring > 0 {
                let up = Vector3::UP * 0.5;
                if ray(game, at + up, spot + up) != Vector3::INF {
                    continue;
                }
                spot = ray(game, spot + Vector3::UP, spot + Vector3::DOWN * 2.);
                if spot == Vector3::INF {
                    continue;
                }
            }
            if entries.values_array().iter_shared().all(|row| {
                let Some(there) = row.try_to::<VarDictionary>().ok().and_then(|r| r.get("at"))
                else {
                    return true;
                };
                let delta = there.to::<Vector3>() - spot;
                Vector2::new(delta.x, delta.z).length() >= SPACING || delta.y.abs() >= 1.
            }) {
                return spot;
            }
        }
    }
    at
}

pub(crate) fn remove(loot: &mut Obj, id: i64, by: StringName) {
    if !LOOT.extends(loot) || LOOT.own(loot) & 2 != 0 {
        loot.call("remove", vslice![id, by]);
        return;
    }
    if dict(loot, "entries").remove(id).is_some() {
        loot.emit_signal("removed", vslice![id, by]);
    }
}

pub(crate) fn add(
    loot: &mut Obj,
    kind: StringName,
    mut item: StringName,
    mut at: Vector3,
    life: f64,
    price: i64,
) -> i64 {
    if !LOOT.extends(loot) || LOOT.own(loot) & 1 != 0 {
        return loot.call("add", vslice![kind, item, at, life, price]).to();
    }
    let Some(game) = obj(loot, "game") else {
        return -1;
    };
    let id = int(loot, "_next_id");
    loot.set("_next_id", &(id + 1).to_variant());
    if matches!(kind.to_string().as_str(), "weapon" | "throwable") {
        item = crate::zz_hands::resolve_for(loot, item);
    }
    let until = if life > 0. {
        at = clear_spot(loot, &game, at);
        let until = now(&game) + life;
        let next_end = num(loot, "_next_end").min(until).to_variant();
        loot.set("_next_end", &next_end);
        until
    } else {
        -1.
    };
    dict(loot, "entries").set(
        id,
        &vdict! {"kind"=>&kind,"item"=>&item,"at"=>at,"until"=>until,"price"=>price},
    );
    loot.emit_signal("added", vslice![id, kind, item, at]);
    id
}

fn box_data(boxes: &Obj, effect: &str) -> AnyDictionary {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 64 != 0 {
        return boxes
            .clone()
            .call("data_of", vslice![StringName::from(effect)])
            .to();
    }
    list(boxes, "effects")
        .iter_shared()
        .filter_map(|e| e.try_to::<AnyDictionary>().ok())
        .find(|e| {
            e.get("what").is_some_and(|v| v.to_string() == effect)
                && e.get("who").is_some_and(|v| v.to_string().is_empty())
                && e.contains_key("handler")
        })
        .and_then(|e| e.get("data"))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_else(crate::any_dict::no_dict)
}

pub(crate) fn properties(boxes: &Obj, id: &StringName) -> Option<AnyDictionary> {
    dict(boxes, "types").get(id)?.try_to().ok()
}

fn pair(boxes: &Obj, rng: &mut Rng, low: f64, high: f64) -> f64 {
    if BOXES.own(boxes) & 32 != 0 {
        return boxes.clone().call("_pair", vslice![low, high]).to();
    }
    if high > low {
        f64::from(rng.randf_range(low as f32, high as f32))
    } else {
        low
    }
}

fn available(boxes: &mut Obj, name: &GString, params: &VarDictionary) -> bool {
    let scripts = dict(boxes, "_scripts");
    let mut handlers = dict(boxes, "_handlers");
    let handler = if BOXES.own(boxes) & 512 != 0 {
        boxes
            .call("_handler", vslice![StringName::from(name)])
            .try_to::<Obj>()
            .ok()
    } else if let Some(value) = handlers.get(name) {
        value.try_to::<Obj>().ok()
    } else if let Some(mut script) = scripts.get(name).and_then(|v| v.try_to::<Obj>().ok()) {
        let made = script.call("new", &[]);
        handlers.set(name, &made);
        made.try_to::<Obj>().ok()
    } else {
        None
    };
    let Some(mut handler) = handler else {
        return false;
    };
    static SPEED: Stock = Stock::new("zz_box_speed.gd", &["available"]);
    static GYM: Stock = Stock::new("zz_box_hit_the_gym.gd", &["available"]);
    static BASE: Stock = Stock::new("zz_box_effect.gd", &["available"]);
    if SPEED.extends(&handler) && SPEED.own(&handler) == 0 {
        return params
            .get("modifier")
            .is_none_or(|v| v.stringify() != "crawl")
            || obj(boxes, "game").is_none_or(|game| {
                obj(&game, "crawl_rules").is_some_and(|rules| num(&rules, "speed") > 0.)
            });
    }
    if GYM.extends(&handler) && GYM.own(&handler) == 0 {
        return obj(boxes, "game").is_none_or(|game| {
            obj(&game, "config").is_some_and(|config| flag(&config, "weight_enabled"))
        });
    }
    if BASE.extends(&handler) && BASE.own(&handler) == 0 {
        return true;
    }
    handler
        .call("available", vslice![*boxes, *params])
        .booleanize()
}

fn useful(boxes: &mut Obj, row: &AnyDictionary) -> bool {
    if BOXES.own(boxes) & 256 != 0 {
        return boxes.call("_has_use", vslice![*row]).booleanize();
    }
    let params = row
        .get("params")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let Some(outcomes) = row
        .get("outcomes")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
    else {
        return false;
    };
    for value in outcomes.iter_shared() {
        let Ok(outcome) = value.try_to::<VarDictionary>() else {
            continue;
        };
        let Some(actions) = outcome
            .get("actions")
            .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        else {
            continue;
        };
        let mut eligible = true;
        for action in actions
            .iter_shared()
            .filter_map(|v| v.try_to::<VarDictionary>().ok())
        {
            if action.get("do").is_some_and(|v| v.stringify() == "effect") {
                let name = action
                    .get("name")
                    .map_or_else(GString::new, |v| v.stringify());
                if !available(boxes, &name, &params) {
                    eligible = false;
                }
            }
        }
        if eligible {
            return true;
        }
    }
    false
}

fn drop_weight(boxes: &mut Obj, id: &StringName, source: &StringName) -> f64 {
    if BOXES.own(boxes) & 8 != 0 {
        return boxes.call("_drop_weight", vslice![*id, *source]).to();
    }
    let Some(row) = properties(boxes, id) else {
        return 0.;
    };
    if !row.get("enabled").is_none_or(|v| v.booleanize()) || !useful(boxes, &row) {
        return 0.;
    }
    row.get("drop")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|rules| rules.get(&GString::from(source)))
        .map_or(1., |v| float(&v))
}

pub(crate) fn span(
    boxes: &Obj,
    id: &StringName,
    key: &str,
    mut low: f64,
    mut high: f64,
) -> Vector2 {
    let raw = properties(boxes, id)
        .and_then(|row| row.get("params"))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|params| params.get(key));
    if let Some(value) = raw {
        if let Ok(range) = value.try_to::<godot::builtin::AnyArray>() {
            if !range.is_empty() {
                low = float(&range.at(0));
                high = float(&range.at(range.len() - 1));
            }
        } else if matches!(value.get_type(), VariantType::INT | VariantType::FLOAT) {
            low = float(&value);
            high = low;
        }
    }
    if let Some(config) = obj(boxes, "game").and_then(|game| obj(&game, "config")) {
        let overrides = dict(&config, "box_params");
        let setting = |bound: &str| {
            overrides
                .get(format!("{id}.{key}.{bound}"))
                .map(|v| float(&v))
                .filter(|n| *n >= 0.)
        };
        low = setting("min").unwrap_or(low);
        high = setting("max").unwrap_or(high);
    }
    Vector2::new(low as f32, low.max(high) as f32)
}

pub(crate) fn random_type(boxes: &mut Obj, source: &StringName, rng: &mut Rng) -> StringName {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 4 != 0 {
        return boxes.call("random_type", vslice![*source, *rng]).to();
    }
    let mut weights = Vec::new();
    let mut total = 0.;
    for id in list(boxes, "order").iter_shared() {
        let id = id.to::<StringName>();
        let mut weight = drop_weight(boxes, &id, source);
        if weight > 0. {
            let range = if BOXES.own(boxes) & 16 != 0 {
                boxes
                    .call("span", vslice![id, "weight", 1.0])
                    .to::<Vector2>()
            } else {
                span(boxes, &id, "weight", 1., -1.)
            };
            weight *= f64::from(if range.y > range.x {
                rng.randf_range(range.x, range.y)
            } else {
                range.x
            });
        }
        total += weight;
        weights.push((id, weight));
    }
    let mut roll = f64::from(rng.randf()) * total;
    for (id, weight) in weights {
        roll -= weight;
        if weight > 0. && roll <= 0. {
            return id;
        }
    }
    StringName::default()
}

pub(crate) fn limit_boxes(loot: &mut Obj, config: &Obj) {
    let cap = int(config, "max_boxes");
    if cap > 0 {
        let kind = StringName::from("box");
        loop {
            let mut count = 0;
            let mut oldest = i64::MAX;
            if LOOT.own(&loot) & 48 != 0 {
                count = loot.call("count_of", vslice![kind]).to();
                oldest = loot.call("oldest", vslice![kind]).to();
            } else {
                for (key, row) in dict(loot, "entries").iter_shared() {
                    if row
                        .to::<VarDictionary>()
                        .get("kind")
                        .is_some_and(|v| v.to_string() == "box")
                    {
                        count += 1;
                        oldest = oldest.min(key.to());
                    }
                }
            }
            if count < cap || oldest < 0 || oldest == i64::MAX {
                break;
            }
            remove(loot, oldest, StringName::default());
        }
    }
}

pub(crate) fn drop_box(boxes: &mut Obj, id: &StringName, at: Vector3) -> i64 {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 1 != 0 {
        return boxes.call("drop", vslice![*id, at]).to();
    }
    let Some(properties) = properties(boxes, id) else {
        return -1;
    };
    let Some(game) = obj(boxes, "game") else {
        return -1;
    };
    let (Some(config), Some(mut loot)) = (obj(&game, "config"), obj(&game, "loot")) else {
        return -1;
    };
    if !flag(&config, "boxes_enabled") {
        return -1;
    }
    limit_boxes(&mut loot, &config);
    let at = ground(&game, at, 1., 4.);
    let life = value(&properties, "lifetime", 0.);
    if let Some(mut sounds) = obj(boxes, "sounds") {
        let shown = if BOXES.own(boxes) & 128 != 0 {
            boxes.call("shown_item", vslice![*id]).to()
        } else if flag(&config, "box_labels") {
            id.clone()
        } else {
            StringName::from("unknown")
        };
        opening::sound(&mut sounds, &shown, "spawn", at);
    }
    let kind = StringName::from("box");
    let rest = if LOOT.own(&loot) & 8 != 0 {
        loot.call("rest", vslice![kind, at]).to()
    } else {
        ground(&game, at, 0.3, 50.)
    };
    add(
        &mut loot,
        kind,
        id.clone(),
        rest,
        if life > 0. {
            life
        } else {
            num(&config, "box_lifetime")
        },
        0,
    )
}

pub(crate) fn maybe_drop(boxes: &mut Obj, kind: &StringName, at: Vector3) {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 2 != 0 {
        boxes.call("maybe_drop", vslice![*kind, at]);
        return;
    }
    if dict(boxes, "types").is_empty() {
        return;
    }
    let Some(game) = obj(boxes, "game") else {
        return;
    };
    let Some(cfg) = obj(&game, "config") else {
        return;
    };
    let Ok(mut rng) = boxes.get("_rng").try_to::<Rng>() else {
        return;
    };
    let mut source = "common";
    let mut chance = pair(
        boxes,
        &mut rng,
        num(&cfg, "box_drop_common"),
        num(&cfg, "box_drop_common_max"),
    );
    if kind.to_string() == "brute" {
        source = "brute";
        chance = pair(
            boxes,
            &mut rng,
            num(&cfg, "box_drop_brute"),
            num(&cfg, "box_drop_brute_max"),
        );
    } else if kind.to_string() != "common" && !kind.is_empty() {
        source = "special";
        chance = pair(
            boxes,
            &mut rng,
            num(&cfg, "box_drop_special"),
            num(&cfg, "box_drop_special_max"),
        );
    }
    chance *= value(&box_data(boxes, "careful-what-you-wish-for"), source, 1.);
    if f64::from(rng.randf()) >= chance {
        return;
    }
    let mut count = 1;
    if source == "brute" {
        let min = int(&cfg, "box_brute_count_min") as i32;
        let max = (int(&cfg, "box_brute_count_max") as i32).max(min);
        count = 0;
        for _ in 0..int(&cfg, "box_brute_bias").max(1) {
            count = count.max(rng.randi_range(min, max));
        }
    } else if source == "special"
        && f64::from(rng.randf())
            < pair(
                boxes,
                &mut rng,
                num(&cfg, "box_special_multi"),
                num(&cfg, "box_special_multi_max"),
            )
    {
        let min = int(&cfg, "box_special_count_min") as i32;
        count = rng.randi_range(min, (int(&cfg, "box_special_count_max") as i32).max(min));
    }
    let source = StringName::from(source);
    for index in 0..count {
        let mut place = at;
        if index > 0 {
            let angle = index as f64 * 2.4 + f64::from(rng.randf());
            let distance = pair(
                boxes,
                &mut rng,
                num(&cfg, "box_scatter_min"),
                num(&cfg, "box_scatter_max"),
            );
            let to =
                at + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * distance as f32;
            if ray(&game, at + Vector3::UP, to + Vector3::UP) == Vector3::INF {
                place = to
            }
        }
        let id = random_type(boxes, &source, &mut rng);
        if !id.is_empty() {
            drop_box(boxes, &id, place);
        }
    }
}

struct Rates {
    scopes: [AnyDictionary; 3],
    config: Obj,
    class: &'static str,
    chance: f64,
    count: f64,
}

impl Rates {
    fn of(drops: &Obj, game: &Obj, kind: &StringName) -> Option<Self> {
        let config = obj(game, "config")?;
        let class = if matches!(kind.to_string().as_str(), "common" | "sleeper") {
            "common"
        } else {
            "mutant"
        };
        let top = dict(drops, "config");
        let scope = |group: &str, key: &str| {
            top.get(group)
                .and_then(|v| v.try_to::<AnyDictionary>().ok())
                .and_then(|group| group.get(key))
                .and_then(|v| v.try_to().ok())
                .unwrap_or_else(crate::any_dict::no_dict)
        };
        let scopes = [
            scope("types", &kind.to_string()),
            scope("classes", class),
            top,
        ];
        let mut chance = 1.;
        let mut count = 1.;
        if let Some(boxes) = obj(game, "boxes") {
            for effect in ["windfall", "famine"] {
                let data = box_data(&boxes, effect);
                chance *= value(&data, "chance", 1.);
                count *= value(&data, "count", 1.);
            }
        }
        Some(Self {
            scopes,
            config,
            class,
            chance: chance.max(0.),
            count: count.max(0.),
        })
    }

    fn setting(&self, key: &str) -> f64 {
        self.scopes
            .iter()
            .find_map(|scope| scope.get(key))
            .map_or_else(
                || num(&self.config, &format!("drop_{}_{}", self.class, key)),
                |v| float(&v),
            )
    }

    fn weight(&self, group: &str, key: &str, default: f64) -> f64 {
        self.scopes
            .iter()
            .find_map(|scope| {
                scope
                    .get(group)
                    .and_then(|v| v.try_to::<AnyDictionary>().ok())
                    .and_then(|map| map.get(key))
            })
            .map_or(default, |v| float(&v))
            .max(0.)
    }

    fn draw(&self, rng: &mut Rng) -> Option<&'static str> {
        const ITEMS: [(&str, &str); 7] = [
            ("ammo", "ammo"),
            ("pills", "health"),
            ("medkit", "health"),
            ("defib", "health"),
            ("weapon", "weapon"),
            ("box", "box"),
            ("backpack", "backpack"),
        ];
        let weights = ITEMS.map(|(key, category)| {
            num(
                &self.config,
                &format!("drop_{}_{}_weight", self.class, category),
            )
            .max(0.)
                * self.weight("categories", category, 1.)
                * self.weight("items", key, 0.)
        });
        let total = weights.iter().sum::<f64>();
        if total <= 0. {
            return None;
        }
        let mut roll = f64::from(rng.randf()) * total;
        for ((key, _), weight) in ITEMS.into_iter().zip(weights) {
            roll -= weight;
            if roll <= 0. {
                return Some(key);
            }
        }
        Some("backpack")
    }
}

fn lay(
    drops: &mut Obj,
    game: &Obj,
    loot: &mut Obj,
    rng: &mut Rng,
    rates: &Rates,
    at: Vector3,
    index: usize,
) -> i64 {
    let Some(mut chosen) = rates.draw(rng) else {
        return -1;
    };
    let mut item = StringName::default();
    let mut box_id = StringName::default();
    let mut boxes = obj(game, "boxes");
    match chosen {
        "weapon" => {
            item = drops.call("_weapon", &[]).to();
            if item.is_empty() {
                chosen = "ammo"
            }
        }
        "box" => {
            if flag(&rates.config, "boxes_enabled")
                && let Some(boxes) = boxes.as_mut()
            {
                box_id = random_type(boxes, &StringName::from("special"), rng);
            }
            if box_id.is_empty() {
                chosen = "ammo"
            }
        }
        "backpack" => {
            item = StringName::from("1");
            if !obj(game, "carry")
                .and_then(|c| obj(&c, "carry"))
                .is_some_and(|c| flag(&c, "enabled"))
            {
                chosen = "ammo"
            }
        }
        _ => {}
    }
    let top = &rates.scopes[2];
    let cap = value(top, "max_lying", num(&rates.config, "drop_max_lying")) as i64;
    let mut lying = drops.get("lying").to::<Array<i64>>();
    let entries = dict(loot, "entries");
    let old = lying
        .iter_shared()
        .filter(|id| entries.contains_key(*id))
        .collect::<Vec<_>>();
    lying.clear();
    for id in old {
        lying.push(id);
    }
    while cap > 0 && lying.len() >= cap as usize {
        if let Some(id) = lying.pop_front() {
            remove(loot, id, StringName::default());
        }
    }
    let angle = index as f64 * 2.4 + f64::from(rng.randf()) * 0.6;
    let spot = at
        + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32)
            * if index == 0 { 0. } else { 0.6 };
    let life = value(
        top,
        "despawn_seconds",
        num(&rates.config, "drop_despawn_seconds"),
    );
    let id = if chosen == "box" {
        let Some(mut boxes) = boxes else { return -1 };
        drop_box(&mut boxes, &box_id, spot)
    } else {
        let at = ground(game, spot, 1., 4.);
        let kind = if chosen == "weapon"
            && super::deaths::weapon(game, &item.to_variant()).is_some_and(|def| {
                def.get("tags")
                    .to::<Array<StringName>>()
                    .contains(&StringName::from("thrown"))
            }) {
            "throwable"
        } else {
            chosen
        };
        add(
            loot,
            StringName::from(kind),
            item,
            at,
            if life > 0. { life } else { -1. },
            0,
        )
    };
    if id < 0 {
        return -1;
    }
    if chosen == "ammo"
        && let Some(entry) = entries.get(id)
    {
        entry
            .to::<VarDictionary>()
            .set("fraction", rates.setting("ammo_fraction").clamp(0., 1.));
    }
    lying.push(id);
    id
}

pub(crate) fn on_kill(drops: &mut Obj, kind: &StringName, at: Vector3) -> Array<i64> {
    if !DROPS.extends(drops) || DROPS.own(drops) & 1 != 0 {
        return drops.call("on_kill", vslice![*kind, at]).to();
    }
    let mut laid = Array::new();
    let Some(game) = obj(drops, "game") else {
        return laid;
    };
    let (Some(mut loot), Some(rates), Ok(mut rng)) = (
        obj(&game, "loot"),
        Rates::of(drops, &game, kind),
        drops.get("_rng").try_to::<Rng>(),
    ) else {
        return laid;
    };
    let top = &rates.scopes[2];
    let rolls = if DROPS.own(drops) & 0x3f8 != 0 {
        drops.call("rolls_for", vslice![*kind]).to()
    } else if top.get("enabled").is_some_and(|v| !v.booleanize()) {
        0.
    } else {
        rates.setting("chance").max(0.)
            * value(top, "multiplier", num(&rates.config, "drop_multiplier")).max(0.)
            * rates.chance
    };
    let mut events = rolls.floor() as i64;
    if f64::from(rng.randf()) < rolls.fract() {
        events += 1
    }
    if events <= 0 {
        return laid;
    }
    let min = (rates.setting("min") as i32).max(0);
    let max = (rates.setting("max") as i32).max(min);
    for _ in 0..events {
        let count = (f64::from(rng.randi_range(min, max)) * rates.count).round() as i64;
        for _ in 0..count {
            let id = if DROPS.own(drops) & 0x3f2 != 0 {
                drops
                    .call("_lay", vslice![*kind, at, laid.len() as i64])
                    .to()
            } else {
                lay(drops, &game, &mut loot, &mut rng, &rates, at, laid.len())
            };
            if id >= 0 {
                laid.push(id);
            }
        }
    }
    laid
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn add_loot(
        mut loot: Obj,
        kind: StringName,
        item: StringName,
        at: Vector3,
        life: f64,
        price: i64,
    ) -> i64 {
        let _entered = crate::stock::entered(&loot, "add");
        add(&mut loot, kind, item, at, life, price)
    }
    #[func]
    fn remove_loot(mut loot: Obj, id: i64, by: StringName) {
        let _entered = crate::stock::entered(&loot, "remove");
        remove(&mut loot, id, by);
    }
    #[func]
    fn drop_loot(mut drops: Obj, kind: StringName, at: Vector3) -> Array<i64> {
        let _entered = crate::stock::entered(&drops, "on_kill");
        on_kill(&mut drops, &kind, at)
    }
    #[func]
    fn drop_box(mut boxes: Obj, id: StringName, at: Vector3) -> i64 {
        let _entered = crate::stock::entered(&boxes, "drop");
        drop_box(&mut boxes, &id, at)
    }
    #[func]
    fn maybe_drop(mut boxes: Obj, kind: StringName, at: Vector3) {
        let _entered = crate::stock::entered(&boxes, "maybe_drop");
        maybe_drop(&mut boxes, &kind, at);
    }
    #[func]
    fn box_weight(mut boxes: Obj, id: StringName, source: StringName) -> f64 {
        let _entered = crate::stock::entered(&boxes, "_drop_weight");
        drop_weight(&mut boxes, &id, &source)
    }

    #[func]
    fn box_span(boxes: Obj, id: StringName, key: GString, low: f64, high: f64) -> Vector2 {
        span(&boxes, &id, &key.to_string(), low, high)
    }

    #[func]
    fn box_use(mut boxes: Obj, row: AnyDictionary) -> bool {
        let _entered = crate::stock::entered(&boxes, "_has_use");
        useful(&mut boxes, &row)
    }

    #[func]
    fn random_box(mut boxes: Obj, source: StringName, mut rng: Rng) -> StringName {
        let _entered = crate::stock::entered(&boxes, "random_type");
        random_type(&mut boxes, &source, &mut rng)
    }
}
