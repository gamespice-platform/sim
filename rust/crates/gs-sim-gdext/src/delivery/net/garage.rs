//! Build the owner’s garage panel from its account and the shared route catalogue.
use super::{Obj, Stock, dict, float, num, obj};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
static GAME: Stock = Stock::new(
    "dd_game.gd",
    &["garage_view", "is_unlocked", "mountain_name"],
);
static BANK: Stock = Stock::new("dd_bank.gd", &["has_delivered", "owns", "upgrade_level"]);
static CARGO: Stock = Stock::new("dd_cargo.gd", &["get_load"]);
static TRUCKS: Stock = Stock::new("dd_trucks.gd", &["get_truck", "upgrade_cost"]);
static ROAD: Stock = Stock::new("dd_route.gd", &["stages", "challenge_count"]);
fn value(row: &VarDictionary, key: &str) -> Variant {
    row.get(key).unwrap_or_default()
}
fn number(row: &VarDictionary, key: &str, fallback: f64) -> f64 {
    row.get(key).map_or(fallback, |v| float(&v))
}
fn contains(account: &VarDictionary, field: &str, id: &StringName) -> bool {
    value(account, field)
        .try_to::<AnyArray>()
        .is_ok_and(|rows| {
            rows.iter_shared()
                .any(|v| v.stringify() == GString::from(id))
        })
}
fn load(cargo: &mut Obj, id: &StringName) -> VarDictionary {
    if CARGO.own(cargo) != 0 {
        return cargo.call("get_load", vslice![*id]).to();
    }
    let loads = dict(cargo, "loads");
    loads
        .get(id)
        .or_else(|| loads.get(&StringName::from("crates")))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn truck(trucks: &mut Obj, id: &StringName) -> VarDictionary {
    if TRUCKS.own(trucks) & 1 != 0 {
        return trucks.call("get_truck", vslice![*id]).to();
    }
    dict(trucks, "trucks")
        .get(id)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn unlocked(
    game: &mut Obj,
    bank: &mut Obj,
    account: &VarDictionary,
    key: &StringName,
    id: &StringName,
    docs: &AnyDictionary,
    level: i64,
) -> bool {
    if GAME.own(game) & 2 != 0 {
        return game.call("is_unlocked", vslice![*key, *id]).booleanize();
    }
    if !obj(game, "config").is_some_and(|c| c.get("levels_unlock_in_order").booleanize()) {
        return true;
    }
    let mut lowest = 999;
    let mut prior = false;
    for (route, row) in docs.iter_shared() {
        let Ok(doc) = row.try_to::<VarDictionary>() else {
            continue;
        };
        let l = number(&doc, "level", 0.) as i64;
        lowest = lowest.min(l);
        if l == level - 1 {
            let id = StringName::from(&route.stringify());
            prior |= delivered(bank, account, key, &id);
        }
    }
    level <= lowest || prior
}
fn delivered(bank: &mut Obj, account: &VarDictionary, key: &StringName, id: &StringName) -> bool {
    if BANK.own(bank) & 1 != 0 {
        return bank.call("has_delivered", vslice![*key, *id]).booleanize();
    }
    contains(account, "delivered", id)
}
fn routes(
    game: &mut Obj,
    bank: &mut Obj,
    account: &VarDictionary,
    key: &StringName,
    config: &Obj,
) -> VarArray {
    let mut rows = VarArray::new();
    let Some(mut cargo) = obj(game, "cargo") else {
        return rows;
    };
    let docs = dict(game, "documents");
    let roads = dict(game, "routes");
    let Ok(order) = game.get("route_order").try_to::<AnyArray>() else {
        return rows;
    };
    for raw in order.iter_shared() {
        let id = StringName::from(&raw.stringify());
        let Some(doc) = docs.get(&id).and_then(|v| v.try_to::<VarDictionary>().ok()) else {
            continue;
        };
        let Some(mut road) = roads.get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let cargo_id = doc.get("cargo").map_or_else(
            || StringName::from("crates"),
            |v| StringName::from(&v.stringify()),
        );
        let load = load(&mut cargo, &cargo_id);
        let level = number(&doc, "level", 0.) as i64;
        let pay = (number(&doc, "pay", 0.)
            * number(&load, "pay", 1.)
            * (1. + num(config, "level_pay_step") * (level - 1) as f64))
            .round() as i64;
        let stages = if ROAD.own(&road) & 1 != 0 {
            road.call("stages", &[]).to::<i64>()
        } else {
            road.get("checkpoints").call("size", &[]).to::<i64>() + 1
        };
        let challenges = if ROAD.own(&road) & 2 == 0 && num(&road, "_challenge_total") >= 0. {
            num(&road, "_challenge_total") as i64
        } else {
            road.call("challenge_count", &[]).to::<i64>()
        };
        let length = super::super::trip::length(&mut road) as i64;
        let locked = !unlocked(game, bank, account, key, &id, &docs, level);
        rows.push(&vdict!{"id"=>&GString::from(&id),"name"=>&value(&doc,"name"),"level"=>level,"blurb"=>&value(&doc,"blurb"),
            "length"=>length,"stages"=>stages,"cargo"=>&load.get("name").map_or_else(GString::new,|v|v.stringify()),"challenges"=>challenges,
            "pay"=>pay,"locked"=>locked,"delivered"=>delivered(bank,account,key,&id)}.to_variant());
    }
    rows
}
fn catalog(
    trucks: &mut Obj,
    bank: &mut Obj,
    account: &VarDictionary,
    key: &StringName,
    current: &StringName,
) -> VarArray {
    let mut rows = VarArray::new();
    let Ok(order) = trucks.get("order").try_to::<AnyArray>() else {
        return rows;
    };
    for raw in order.iter_shared() {
        let id = StringName::from(&raw.stringify());
        let def = truck(trucks, &id);
        let owned = if BANK.own(bank) & 2 != 0 {
            bank.call("owns", vslice![*key, id]).booleanize()
        } else {
            contains(account, "trucks", &id)
        };
        rows.push(&vdict!{"id"=>&GString::from(&id),"name"=>&def.get("name").unwrap_or_else(||id.to_variant()),"blurb"=>&def.get("blurb").unwrap_or_else(||"".to_variant()),
            "price"=>number(&def,"price",0.) as i64,"pay"=>number(&def,"pay",1.),"owned"=>owned,"selected"=>id==*current}.to_variant());
    }
    rows
}
fn upgrades(
    trucks: &mut Obj,
    bank: &mut Obj,
    account: &VarDictionary,
    key: &StringName,
    current: &StringName,
) -> VarArray {
    let mut rows = VarArray::new();
    let def = truck(trucks, current);
    let price = number(&def, "price", 0.) as i64;
    let scale = obj(trucks, "config").map_or(1., |config| num(&config, "upgrade_cost_scale"));
    let per = value(account, "upgrades")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|all| all.get(&GString::from(current)))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    for (kind, name) in [
        ("engine", "Engine"),
        ("brakes", "Brakes"),
        ("tyres", "Tyres"),
    ] {
        let level = if BANK.own(bank) & 4 != 0 {
            bank.call("upgrade_level", vslice![*key, *current, kind])
                .to::<i64>()
        } else {
            number(&per, kind, 0.) as i64
        };
        let cost = if TRUCKS.own(trucks) & 2 != 0 {
            trucks
                .call("upgrade_cost", vslice![*current, kind, level])
                .to::<i64>()
        } else if !(0..3).contains(&level) {
            -1
        } else {
            let (part, floor) = [(0.25, 300), (0.5, 700), (0.9, 1400)][level as usize];
            ((((price as f64 * part) as i64).max(floor) as f64 * scale) as i64).max(0)
        };
        rows.push(
            &vdict! {"kind"=>kind,"name"=>name,"level"=>level,"levels"=>3_i64,"cost"=>cost}
                .to_variant(),
        );
    }
    rows
}
pub(crate) fn garage_view(game: &mut Obj, key: &StringName) -> VarDictionary {
    if GAME.own(game) & 1 != 0 {
        return game.call("garage_view", vslice![*key]).to();
    }
    let (Some(mut bank), Some(mut trucks), Some(config)) =
        (obj(game, "bank"), obj(game, "trucks"), obj(game, "config"))
    else {
        return VarDictionary::new();
    };
    let account = bank.call("account", vslice![*key]).to::<VarDictionary>();
    let current = StringName::from(&value(&account, "truck").stringify());
    let routes = routes(game, &mut bank, &account, key, &config);
    let catalog = catalog(&mut trucks, &mut bank, &account, key, &current);
    let upgrades = upgrades(&mut trucks, &mut bank, &account, key, &current);
    let mountain = game.call("mountain_name", &[]);
    vdict! {"money"=>number(&account,"money",0.) as i64,"mountain"=>&mountain,"routes"=>&routes,"trucks"=>&catalog,"upgrades"=>&upgrades,"quick_start"=>&config.get("quick_start")}
}
