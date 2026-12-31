//! A cache gets one draw from its tier and one med item. Keep the wave's
//! generator order even when a shop rule bars the weapon from the floor.
use super::{Obj, as_obj, constants, flag, num, obj, whole, zz_asks};
use crate::{stock::Stock, zz::loot, zz_tick::rows};
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

type Rng = Gd<RandomNumberGenerator>;
static SURVIVAL: Stock = Stock::new("zz_survival.gd", &["_tier"]);
static SPAWNERS: Stock = Stock::new(
    "zz_spawners.gd",
    &["trader_enabled", "shop_block", "_clean_price"],
);
static LOOT: Stock = Stock::new("zz_loot.gd", &["position_of", "rest"]);

fn inner(row: &VarDictionary, key: &str) -> VarDictionary {
    row.get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn text_set(row: &VarDictionary, key: &str) -> Vec<String> {
    row.get(key)
        .map(|v| rows(&v).iter().map(Variant::to_string).collect())
        .unwrap_or_default()
}

struct Weapons {
    defs: Vec<Obj>,
    weights: VarDictionary,
    minimum: VarDictionary,
    barred: Vec<String>,
    legacy: VarDictionary,
    providers: VarDictionary,
    pack_of: VarDictionary,
    allow_legacy: bool,
    wave: i64,
}

impl Weapons {
    fn read(survival: &Obj) -> Option<Self> {
        let constants = constants(survival);
        let weapons = as_obj(&constants.get("ZzWeapons")?)?;
        let packs = as_obj(&constants.get("ZzPackList")?)?;
        let rules = inner(&packs.get("config").to(), "weapons");
        let legacy = weapons
            .clone()
            .try_cast::<godot::classes::Script>()
            .ok()?
            .get_script_constant_map();
        Some(Self {
            defs: rows(&weapons.get("_defs"))
                .iter()
                .filter_map(as_obj)
                .collect(),
            weights: inner(&rules, "weights"),
            minimum: inner(&rules, "min_wave"),
            barred: text_set(&inner(&rules, "not_in"), "cache"),
            legacy: inner(&legacy, "LEGACY"),
            providers: packs.get("providers").to(),
            pack_of: packs.get("pack_of").to(),
            allow_legacy: rules.get("legacy").is_some_and(|v| v.booleanize()),
            wave: whole(&weapons, "wave"),
        })
    }

    fn offered(&self, id: &Variant) -> bool {
        const MODERN: &str = "zz_modern_weapons";
        self.allow_legacy
            || !self.providers.contains_key(MODERN)
            || (!self.legacy.contains_key(id)
                && self
                    .pack_of
                    .get(&id.stringify())
                    .is_none_or(|v| v.stringify() == MODERN))
    }

    fn draw(&self, tier: &str, rng: &mut Rng) -> StringName {
        let mut pool = Vec::new();
        let mut total = 0.;
        for def in &self.defs {
            let id = def.get("id");
            let name = id.to_string();
            if name == "fists"
                || self.barred.contains(&name)
                || !self.offered(&id)
                || !def
                    .get("tags")
                    .to::<Array<StringName>>()
                    .contains(&StringName::from(tier))
            {
                continue;
            }
            if self.wave > 0
                && self.wave < self.minimum.get(name.as_str()).map_or(0, |v| v.to::<i64>())
            {
                continue;
            }
            let weight = self
                .weights
                .get(name.as_str())
                .map_or(1., |v| crate::game_frame::float(&v));
            if weight <= 0. {
                continue;
            }
            total += weight;
            pool.push((id.to::<StringName>(), weight));
        }
        if pool.is_empty() {
            let pistol = if self
                .defs
                .iter()
                .any(|d| d.get("id").stringify() == "zz_pistol")
            {
                "zz_pistol"
            } else {
                "pistol"
            };
            return StringName::from(pistol);
        }
        let mut at = f64::from(rng.randf()) * total;
        for (id, weight) in &pool {
            at -= weight;
            if at < 0. {
                return id.clone();
            }
        }
        pool.pop().unwrap().0
    }

    fn tier(&self, id: &StringName) -> &'static str {
        let Some(def) = self
            .defs
            .iter()
            .find(|def| def.get("id") == id.to_variant())
        else {
            return "";
        };
        let tags = def.get("tags").to::<Array<StringName>>();
        ["sidearm", "primary", "heavy", "melee", "thrown"]
            .into_iter()
            .find(|tier| tags.contains(&StringName::from(*tier)))
            .unwrap_or("")
    }
}

fn may_lie(game: &Obj, weapons: &Weapons, id: &StringName) -> bool {
    if obj(game, "config").is_some_and(|cfg| flag(&cfg, "loot_sold_weapons")) {
        return true;
    }
    let Some(mut spawners) = obj(game, "spawners") else {
        return true;
    };
    let own = SPAWNERS.own(&spawners);
    let enabled = if own & 1 != 0 {
        spawners.call("trader_enabled", &[]).booleanize()
    } else {
        zz_asks::trader(&spawners, "trader_enabled", "enabled")
    };
    if !enabled {
        return true;
    }
    let block = if own & 2 != 0 {
        spawners.call("shop_block", &[]).to()
    } else {
        let Some(spawner) = obj(&spawners, "spawner") else {
            return true;
        };
        let root = crate::any_dict::read(zz_asks::dict(&spawner, "_structure"));
        inner(&inner(&root, "game"), "shop")
    };
    let id = crate::zz_hands::resolve_default(id.clone());
    let name = id.to_string();
    if text_set(&block, "disabled").contains(&name) {
        return true;
    }
    let mut price = inner(&block, "prices")
        .get(weapons.tier(&id))
        .unwrap_or_default();
    if let Some(item) = inner(&block, "items").get(name.as_str()) {
        if let Ok(rule) = item.try_to::<VarDictionary>() {
            if rule.get("enabled").is_some_and(|v| !v.booleanize()) {
                return true;
            }
            if let Some(v) = rule.get("price") {
                price = v;
            }
        } else {
            price = item;
        }
    }
    if own & 4 != 0 {
        return spawners.call("_clean_price", vslice![price]).to::<i64>() <= 0;
    }
    let amount = if price.get_type() == VariantType::STRING {
        price.to_string().parse().unwrap_or_default()
    } else {
        crate::game_frame::float(&price)
    };
    amount.is_finite() && amount < 1.
}

fn point(raw: &Variant) -> Vector3 {
    if let Ok(point) = raw.try_to::<Vector3>() {
        return point;
    }
    let vals = rows(raw);
    if vals.len() < 3 {
        return Vector3::ZERO;
    }
    let n = |index: usize| crate::game_frame::float(&vals[index]) as f32;
    Vector3::new(n(0), n(1), n(2))
}

fn clear(loot: &mut Obj, at: Vector3) {
    let entries = crate::any_dict::read(zz_asks::dict(loot, "entries"));
    for id in entries.keys_array().iter_shared() {
        let Some(row) = entries
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        if row.contains_key("types") {
            continue;
        }
        let place = if LOOT.own(loot) & 1 != 0 {
            loot.call("position_of", vslice![id]).to()
        } else {
            row.at("at").to::<Vector3>()
        };
        if place.distance_to(at) < 1.6 {
            loot::remove(loot, id.to(), StringName::default());
        }
    }
}

pub(super) fn restock(survival: &mut Obj) -> i64 {
    let Some(game) = obj(survival, "game") else {
        return 0;
    };
    let Some(mut loot) = obj(&game, "loot") else {
        return 0;
    };
    let Some(weapons) = Weapons::read(survival) else {
        return 0;
    };
    let Ok(mut rng) = survival.get("_rng").try_to::<Rng>() else {
        return 0;
    };
    let clock = obj(survival, "waves");
    let index = clock.as_ref().map_or(0, |clock| whole(clock, "index"));
    let count = clock
        .as_ref()
        .map_or(1, |clock| whole(clock, "count").max(1));
    let share = index as f64 / count as f64;
    let tier = if SURVIVAL.own(survival) != 0 {
        survival.call("_tier", &[]).to_string()
    } else if share > 0.55 && f64::from(rng.randf()) < share {
        "heavy".to_owned()
    } else {
        "primary".to_owned()
    };
    let mut placed = 0;
    let caches = zz_asks::dict(&game, "map_doc")
        .get(&"caches".to_variant())
        .unwrap_or_default();
    for raw in rows(&caches) {
        let at = point(&raw);
        clear(&mut loot, at);
        let gun = weapons.draw(&tier, &mut rng);
        let heal = if rng.randf() < 0.5 { "medkit" } else { "pills" };
        let mut items = vec![
            ("ammo", StringName::default(), Vector3::new(-0.45, 0., 0.)),
            (heal, StringName::default(), Vector3::ZERO),
            ("weapon", gun, Vector3::new(0.45, 0., 0.)),
        ];
        if index >= 3 {
            items.push((
                "throwable",
                weapons.draw("thrown", &mut rng),
                Vector3::new(0., 0., 0.4),
            ));
        }
        for (kind, id, offset) in items {
            if matches!(kind, "weapon" | "throwable") && !may_lie(&game, &weapons, &id) {
                continue;
            }
            let kind = StringName::from(kind);
            let mut spot = at + offset;
            if LOOT.own(&loot) & 2 != 0 {
                spot = loot.call("rest", vslice![kind, spot]).to();
            }
            loot::add(&mut loot, kind, id, spot, -1., 0);
            placed += 1;
        }
    }
    placed
}
