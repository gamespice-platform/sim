//! Trader opening windows, deterministic stock rolls and delayed shelf replacement.
use super::{GSSimZzTicks, Obj, flag, int, num, obj, real};
use crate::{
    stock::Stock,
    zz_asks::{dict, list, now},
};
use godot::prelude::*;

static TRADER: Stock = Stock::new(
    "zz_spawners.gd",
    &[
        "_window_open",
        "trader_window",
        "trader_allowed_in",
        "trader_when",
        "shop_block",
        "_stock_all",
        "_stock",
        "_shut",
        "_price_for",
        "_clean_price",
    ],
);

fn nested(row: &VarDictionary, field: &str) -> VarDictionary {
    row.get(field)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn shop(spawners: &mut Obj) -> VarDictionary {
    if TRADER.own(spawners) & 16 != 0 {
        return spawners.call("shop_block", &[]).to();
    }
    let Some(spawner) = obj(spawners, "spawner") else {
        return VarDictionary::new();
    };
    let root = crate::any_dict::read(dict(&spawner, "_structure"));
    nested(&nested(&root, "game"), "shop")
}

fn window_name(game: &Obj) -> &'static str {
    if int(game, "phase") != 2 {
        return "setup";
    }
    if obj(game, "grace").is_some_and(|grace| flag(&grace, "_active")) {
        return "grace";
    }
    if crate::zz_asks::is_survival(game)
        && obj(game, "survival")
            .and_then(|run| obj(&run, "waves"))
            .is_none_or(|waves| int(&waves, "stage") != 2)
    {
        return "breather";
    }
    "round"
}

pub(super) fn window(spawners: &mut Obj, game: &Obj) -> bool {
    if !TRADER.extends(spawners) || TRADER.own(spawners) & 7 != 0 {
        return spawners.call("_window_open", &[]).booleanize();
    }
    let Some(cfg) = obj(game, "config") else {
        return false;
    };
    let window = window_name(game);
    let forced = int(&cfg, &format!("trader_{window}"));
    if forced >= 0 {
        return forced == 1;
    }
    if matches!(window, "setup" | "grace") {
        return true;
    }
    let mut when = int(&cfg, "trader_when");
    if when < 0 {
        if TRADER.own(spawners) & 8 != 0 {
            when = spawners.call("trader_when", &[]).to();
        } else {
            let value = shop(spawners).get("available").unwrap_or_default();
            when = match value.get_type() {
                VariantType::FLOAT | VariantType::INT => (real(&value) as i64).clamp(0, 2),
                _ => match value.stringify().to_string().to_lowercase().as_str() {
                    "setup" => 0,
                    "waves" => 1,
                    _ => 2,
                },
            };
        }
    }
    if window == "breather" {
        when >= 1
    } else {
        when == 2
    }
}

pub(super) fn stock_all(spawners: &mut Obj) {
    if !TRADER.extends(spawners) || TRADER.own(spawners) & 32 != 0 {
        spawners.call("_stock_all", &[]);
        return;
    }
    for (id, row) in dict(spawners, "_traders").iter_shared() {
        let trader = row.to::<VarDictionary>();
        for slot in 0..trader.at("slots").to::<i64>() {
            stock(spawners, &id.to(), slot);
        }
    }
}

fn clean(spawners: &mut Obj, price: &Variant) -> i64 {
    if TRADER.own(spawners) & 512 != 0 {
        return spawners
            .call("_clean_price", std::slice::from_ref(price))
            .to();
    }
    let amount = match price.get_type() {
        VariantType::INT | VariantType::FLOAT => real(price),
        VariantType::STRING => price
            .stringify()
            .to_string()
            .parse::<f64>()
            .unwrap_or_default(),
        _ => 0.,
    };
    if amount.is_finite() {
        amount.clamp(0., 1_000_000.) as i64
    } else {
        1_000_000
    }
}

fn weapon_table(spawners: &Obj) -> Option<Gd<godot::classes::Script>> {
    spawners
        .get_script()?
        .get_script_constant_map()
        .get("ZzWeapons")?
        .try_to()
        .ok()
}

fn tier(spawners: &Obj, id: &StringName) -> &'static str {
    let Some(def) = weapon_table(spawners)
        .and_then(|table| table.get("_by_id").to::<VarDictionary>().get(id))
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return "";
    };
    let tags = def.get("tags").to::<Array<StringName>>();
    ["sidearm", "primary", "heavy", "melee", "thrown"]
        .into_iter()
        .find(|tier| tags.contains(&StringName::from(*tier)))
        .unwrap_or("")
}

fn sold(
    spawners: &mut Obj,
    game: &Obj,
    config: &Obj,
    id: &StringName,
    shop: &VarDictionary,
) -> bool {
    if flag(config, "loot_sold_weapons")
        || !crate::zz_asks::trader(spawners, "trader_enabled", "enabled")
    {
        return false;
    }
    if obj(game, "shop").is_some_and(|mut menu| {
        crate::zz_own::says_again(&menu, &["menu_enabled"])
            && !menu.call("menu_enabled", &[]).booleanize()
    }) {
        return false;
    }
    if shop.get("menu").is_some_and(|v| !v.booleanize()) {
        return false;
    }
    let id = weapon_table(spawners).map_or_else(
        || id.clone(),
        |table| crate::zz_hands::resolve(&table, id.clone()),
    );
    let name = GString::from(&id);
    if shop
        .get("disabled")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        .is_some_and(|items| items.iter_shared().any(|item| item.stringify() == name))
    {
        return false;
    }
    let mut price = nested(shop, "prices")
        .get(tier(spawners, &id))
        .unwrap_or_default();
    if let Some(rule) = nested(shop, "items").get(&name) {
        if let Ok(row) = rule.try_to::<VarDictionary>() {
            if row.get("enabled").is_some_and(|v| !v.booleanize()) {
                return false;
            }
            price = row.get("price").unwrap_or(price);
        } else {
            price = rule;
        }
    }
    clean(spawners, &price) > 0
}

fn price(spawners: &mut Obj, data: &VarDictionary, id: &StringName, shop: &VarDictionary) -> i64 {
    if TRADER.own(spawners) & 256 != 0 {
        let mut merged = data.duplicate_shallow();
        if !merged.contains_key("tier_price") {
            merged.set("tier_price", true);
        }
        return spawners.call("_price_for", vslice![id, merged]).to();
    }
    let amount = data.get("price").unwrap_or_else(|| {
        if data.get("tier_price").is_some_and(|v| !v.booleanize()) {
            return Variant::nil();
        }
        nested(shop, "prices")
            .get(tier(spawners, id))
            .unwrap_or_default()
    });
    clean(spawners, &amount)
}

fn retry(spawners: &Obj, game: &Obj, trader: &VarDictionary, id: &StringName, slot: i64) {
    let mut empty = dict(spawners, "_empty_tries");
    let count = empty.get(id).map_or(0, |v| v.to::<i64>());
    if count >= 5 {
        return;
    }
    empty.set(id, count + 1);
    let delay = trader.get("restock").map_or(0., |v| real(&v)).max(10.);
    list(spawners, "_restock")
        .push(&vdict! {"at"=>now(game)+delay,"site"=>id,"slot"=>slot}.to_variant());
}

pub(super) fn stock(spawners: &mut Obj, id: &StringName, slot: i64) {
    if !TRADER.extends(spawners) || TRADER.own(spawners) & 64 != 0 {
        spawners.call("_stock", vslice![id, slot]);
        return;
    }
    if !flag(spawners, "_present") {
        return;
    }
    let Some(game) = obj(spawners, "game") else {
        return;
    };
    let (Some(config), Some(mut loot), Some(mut source)) = (
        obj(&game, "config"),
        obj(&game, "loot"),
        obj(spawners, "spawner"),
    ) else {
        return;
    };
    let Some(trader) = dict(spawners, "_traders")
        .get(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let mut generations = dict(spawners, "_generation");
    let generation = generations.get(id).map_or(0, |v| v.to::<i64>());
    let rolled = if crate::zz_own::says_again(&source, &["roll"]) {
        source
            .call("roll", vslice![id, generation])
            .to::<VarDictionary>()
    } else {
        crate::weapon_ticks::GSSimWeaponTicks::spawner_roll(source, id.clone(), generation)
    };
    generations.set(id, generation + 1);
    let kind = rolled
        .get("kind")
        .map_or_else(|| "weapon".to_owned(), |v| v.stringify().to_string());
    let shut = if TRADER.own(spawners) & 128 != 0 {
        spawners.call("_shut", vslice![rolled]).booleanize()
    } else {
        kind == "box" && !flag(&config, "boxes_enabled")
    };
    if rolled.is_empty() || shut {
        retry(spawners, &game, &trader, id, slot);
        return;
    }
    dict(spawners, "_empty_tries").remove(id);
    let yaw = real(&trader.at("yaw")) as f32;
    let side = Vector3::new(yaw.cos(), 0., -yaw.sin());
    let spacing = real(&trader.at("spacing")) as f32;
    let offset = slot as f32 - (trader.at("slots").to::<i64>() - 1) as f32 * 0.5;
    let at = trader.at("at").to::<Vector3>() + side * offset * spacing;
    let item = rolled.at("id").to::<StringName>();
    let kind = match kind.as_str() {
        "weapon" | "ammo" | "medkit" | "pills" | "throwable" | "box" | "defib" | "backpack" => {
            kind.as_str()
        }
        _ => "weapon",
    };
    let data = nested(&rolled, "data");
    let shop = shop(spawners);
    let mut cost = price(spawners, &data, &item, &shop);
    if kind == "defib" && !data.contains_key("price") {
        cost = int(&config, "defib_price").max(0);
    }
    if matches!(kind, "weapon" | "throwable") && sold(spawners, &game, &config, &item, &shop) {
        return;
    }
    let kind = StringName::from(kind);
    let floor = if crate::zz_own::says_again(&loot, &["rest"]) {
        loot.call("rest", vslice![kind, at]).to::<Vector3>()
    } else if kind == StringName::from("box") {
        #[cfg(all(
            feature = "survivors",
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        ))]
        let ground = crate::zz::loot::ray(&game, at + Vector3::UP * 0.3, at + Vector3::DOWN * 50.);
        #[cfg(not(all(
            feature = "survivors",
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        )))]
        let ground = loot.call("rest", vslice![kind, at]).to::<Vector3>();
        if ground.is_finite() { ground } else { at }
    } else {
        at
    };
    #[cfg(all(
        feature = "survivors",
        feature = "zombie",
        feature = "present",
        feature = "figure",
        feature = "volumes"
    ))]
    let lid = crate::zz::loot::add(&mut loot, kind, item, floor, -1., cost);
    #[cfg(not(all(
        feature = "survivors",
        feature = "zombie",
        feature = "present",
        feature = "figure",
        feature = "volumes"
    )))]
    let lid = loot
        .call("add", vslice![kind, item, floor, -1., cost])
        .to::<i64>();
    dict(spawners, "_price_of").set(lid, cost);
    dict(spawners, "_shelf").set(lid, vdict! {"site"=>id,"slot"=>slot});
}

#[godot_api]
impl GSSimZzTicks {
    #[func]
    fn stock_shelf(mut spawners: Obj, id: StringName, slot: i64) {
        stock(&mut spawners, &id, slot);
    }
}
