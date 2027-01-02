//! Authoritative trader menu. The sale and the wire state use the same
//! prices, availability, caps, item ordering and reach rules.
use super::{Obj, dict, flag, float, int, list, num, obj, pickup, useful};
use crate::any_dict::AnyPush as _;
use crate::{
    gs_weapon::carry,
    stock::Stock,
    zz_survivor,
    zz_tick::{GSSimZzTick, as_obj},
    zz_ticks::shelves,
};
use godot::{classes::Json, prelude::*};

static SHOP: Stock = Stock::new(
    "zz_shop.gd",
    &[
        "items",
        "buy",
        "in_reach",
        "menu_enabled",
        "radius",
        "multiplier",
        "_give",
        "_block",
        "state_json",
    ],
);
static TRADERS: Stock = Stock::new(
    "zz_spawners.gd",
    &[
        "trader_enabled",
        "trader_open",
        "trader_sites",
        "trader_positions",
        "closed_message",
    ],
);
const CATEGORIES: [&str; 5] = ["weapons", "grenades", "ammo", "supplies", "entities"];

fn nested(row: &VarDictionary, key: &str) -> VarDictionary {
    row.get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn block(shop: &mut Obj, game: &Obj) -> VarDictionary {
    if SHOP.own(shop) & 128 != 0 {
        return shop.call("_block", &[]).to();
    }
    obj(game, "spawners").map_or_else(VarDictionary::new, |mut spawners| {
        shelves::shop(&mut spawners)
    })
}

pub(crate) fn enabled(shop: &mut Obj, game: &Obj) -> bool {
    if SHOP.own(shop) & 8 != 0 {
        return shop.call("menu_enabled", &[]).booleanize();
    }
    let Some(mut spawners) = obj(game, "spawners") else {
        return false;
    };
    let menu = block(shop, game).get("menu").is_none_or(|v| v.booleanize());
    menu && if TRADERS.own(&spawners) & 1 != 0 {
        spawners.call("trader_enabled", &[]).booleanize()
    } else {
        crate::zz_asks::trader(&spawners, "trader_enabled", "enabled")
    }
}

fn radius(shop: &mut Obj, block: &VarDictionary) -> f64 {
    if SHOP.own(shop) & 16 != 0 {
        return shop.call("radius", &[]).to();
    }
    block
        .get("radius")
        .map_or(3.5, |v| float(&v))
        .clamp(1., 30.)
}

fn multiplier(shop: &mut Obj, game: &Obj, block: &VarDictionary) -> f64 {
    if SHOP.own(shop) & 32 != 0 {
        return shop.call("multiplier", &[]).to();
    }
    let base = block
        .get("price_multiplier")
        .map_or(1., |v| float(&v))
        .clamp(0., 100.);
    let Some(boxes) = obj(game, "boxes") else {
        return base;
    };
    let Some(fx) = list(&boxes, "effects")
        .iter_shared()
        .map(|v| v.to::<VarDictionary>())
        .find(|fx| {
            fx.contains_key("handler")
                && fx.at("what").stringify() == "depression"
                && fx.at("who").stringify().is_empty()
        })
    else {
        return base;
    };
    let stacks = fx.at("stacks").to::<i64>();
    if stacks <= 0 {
        return base;
    }
    let jitter = nested(&fx, "data").get("price").map_or(1., |v| float(&v));
    let price = obj(game, "config").map_or(1., |config| num(&config, "box_depression_price"));
    base * price.powf(stacks as f64) * jitter
}

fn open(spawners: &mut Obj) -> bool {
    if TRADERS.own(spawners) & 2 != 0 {
        return spawners.call("trader_open", &[]).booleanize();
    }
    flag(spawners, "_open")
}

fn sites(spawners: &mut Obj, visible: bool) -> Vec<Vector3> {
    if TRADERS.own(spawners) & if visible { 8 } else { 4 } != 0 {
        let method = if visible {
            "trader_positions"
        } else {
            "trader_sites"
        };
        return spawners
            .call(method, &[])
            .to::<VarArray>()
            .iter_shared()
            .map(|v| v.to())
            .collect();
    }
    if visible && !flag(spawners, "_present") {
        return Vec::new();
    }
    dict(spawners, "_traders")
        .values_array()
        .iter_shared()
        .map(|v| v.to::<VarDictionary>().at("at").to())
        .collect()
}

fn reach(shop: &mut Obj, game: &Obj, player: &Obj) -> bool {
    if SHOP.own(shop) & 4 != 0 {
        return shop.call("in_reach", vslice![*player]).booleanize();
    }
    let Some(mut spawners) = obj(game, "spawners") else {
        return false;
    };
    if !open(&mut spawners) {
        return false;
    }
    let block = block(shop, game);
    let radius = radius(shop, &block);
    let feet = zz_survivor::feet(player);
    sites(&mut spawners, true)
        .into_iter()
        .any(|p| f64::from(p.distance_to(feet)) <= radius)
}

fn reserve(def: &Obj) -> i64 {
    let cap = int(def, "reserve_max");
    if cap > 0 { cap } else { int(def, "reserve") }
}

fn description(def: &Obj, tier: &str) -> String {
    let mut parts = vec![GString::from(tier).capitalize().to_string()];
    if let Some(damage) = dict(def, "params").get("damage") {
        parts.push(format!("{} damage", damage.stringify()));
    }
    if int(def, "magazine") > 0 {
        parts.push(format!("magazine {}", int(def, "magazine")));
    }
    if reserve(def) > 0 {
        parts.push(format!("reserve {}", reserve(def)));
    }
    let desc = def.get("description").stringify();
    if desc.is_empty() {
        parts.join(" · ")
    } else {
        format!(
            "{desc}
{}",
            parts.join(" · ")
        )
    }
}

fn weapon_rows(spawners: &mut Obj, block: &VarDictionary, out: &mut Vec<VarDictionary>) {
    let Some(table) = shelves::weapon_table(spawners) else {
        return;
    };
    let constants = table.get_script_constant_map();
    let legacy = nested(&constants, "LEGACY");
    let packs = constants.get("ZzPackList").and_then(|v| as_obj(&v));
    let old = packs.as_ref().is_some_and(|p| {
        dict(p, "providers").contains_key("zz_modern_weapons")
            && !nested(&crate::any_dict::read(dict(p, "config")), "weapons")
                .get("legacy")
                .is_some_and(|v| v.booleanize())
    });
    let authors = packs.map_or_else(VarDictionary::new, |p| {
        crate::any_dict::read(dict(&p, "pack_of"))
    });
    let prices = nested(block, "prices");
    let overrides = nested(block, "items");
    let ammo = nested(block, "ammo");
    let mag = ammo.get("magazine_share").map_or(0.08, |v| float(&v));
    let refill = ammo.get("refill_share").map_or(0.2, |v| float(&v));
    for row in table.get("_defs").to::<VarArray>().iter_shared() {
        let Some(def) = as_obj(&row) else { continue };
        let key = def.get("id").to::<StringName>();
        let id = GString::from(&key);
        if id == "fists"
            || (old
                && (legacy.contains_key(&key)
                    || authors
                        .get(&id)
                        .is_some_and(|v| v.stringify() != "zz_modern_weapons")))
        {
            continue;
        }
        let tier = shelves::tier(spawners, &key);
        let base = prices.get(tier);
        if base.is_none() && !overrides.contains_key(&id) {
            continue;
        }
        let cost = shelves::clean(spawners, &base.unwrap_or_default());
        let cat = if tier == "thrown" {
            "grenades"
        } else {
            "weapons"
        };
        let mut title = def.get("display_name").stringify();
        if title.is_empty() {
            title = id.capitalize();
        }
        out.push(vdict!{"id"=>&id,"name"=>&title,"cat"=>cat,"price"=>cost,"w"=>&id,"tier"=>tier,"desc"=>description(&def,tier)});
        if cat == "weapons"
            && !def.get("ammo_type").stringify().is_empty()
            && !flag(&def, "infinite_reserve")
            && tier != "melee"
        {
            out.push(vdict!{"id"=>format!("mag:{id}"),"name"=>format!("{title}: magazine"),"cat"=>"ammo","w"=>&id,"price"=>((cost as f64*mag).round() as i64).max(5),"desc"=>format!("Adds {} rounds.",int(&def,"magazine").max(1))});
            out.push(vdict!{"id"=>format!("refill:{id}"),"name"=>format!("{title}: refill"),"cat"=>"ammo","w"=>&id,"price"=>((cost as f64*refill).round() as i64).max(10),"desc"=>format!("Fills the reserve to its cap of {}.",reserve(&def))});
        }
    }
}

fn supplies(game: &Obj, spawners: &mut Obj, block: &VarDictionary, out: &mut Vec<VarDictionary>) {
    let ammo = nested(block, "ammo");
    let supplies = nested(block, "supplies");
    let armour = supplies
        .get("armour_amount")
        .map_or(50, |v| float(&v) as i64);
    let defib = obj(game, "config").map_or(0, |c| int(&c, "defib_price"));
    for (id, name, cat, price, desc) in [
        (
            "refill_all",
            "Refill every gun",
            "ammo",
            150,
            "Tops up the ammunition of every weapon you carry.".to_owned(),
        ),
        (
            "medkit",
            "Medkit",
            "supplies",
            150,
            "A medkit for you or a friend (one at a time).".to_owned(),
        ),
        (
            "pills",
            "Pills",
            "supplies",
            50,
            "Borrowed health, quickly.".to_owned(),
        ),
        (
            "heal",
            "Patch up",
            "supplies",
            100,
            "Back to full health.".to_owned(),
        ),
        (
            "defib",
            "Defibrillator",
            "supplies",
            defib,
            "Shocks a dead teammate back (hold E at the body).".to_owned(),
        ),
        (
            "armour",
            "Armour",
            "supplies",
            200,
            format!("+{armour} armour."),
        ),
    ] {
        if id == "defib" && defib <= 0 {
            continue;
        }
        let group = if cat == "ammo" { &ammo } else { &supplies };
        let cost = if id == "defib" {
            defib
        } else {
            shelves::clean(
                spawners,
                &group.get(id).unwrap_or_else(|| price.to_variant()),
            )
        };
        out.push(vdict! {"id"=>id,"name"=>name,"cat"=>cat,"price"=>cost,"desc"=>desc});
    }
    if let Some(layer) = obj(game, "carry")
        && let Some(rules) = obj(&layer, "carry")
        && flag(&rules, "enabled")
    {
        let bonus = rules.get("backpack_tiers").to::<PackedFloat32Array>();
        let prices = layer.get("_prices").to::<PackedInt32Array>();
        for (i, amount) in bonus.as_slice().iter().enumerate() {
            let price = prices.get(i).unwrap_or_default();
            if price <= 0 {
                continue;
            }
            let tier = i + 1;
            let weight = num(&rules, "base_limit") + f64::from(*amount);
            out.push(vdict!{"id"=>format!("backpack:{tier}"),"name"=>format!("Backpack {tier}"),"cat"=>"supplies","price"=>price,"desc"=>format!("Carry up to {weight:.0}.")});
        }
    }
    if let Some(mut boxes) = obj(game, "boxes") {
        let types = dict(&boxes, "types");
        for (key, price) in nested(block, "boxes").iter_shared() {
            let id = StringName::from(&key.stringify());
            let Some(row) = types
                .get(&id)
                .and_then(|v| v.try_to::<godot::builtin::AnyDictionary>().ok())
            else {
                continue;
            };
            if !useful(&mut boxes, &row) {
                continue;
            }
            let title = row
                .get("title")
                .map_or_else(|| GString::from(&id), |v| v.stringify());
            out.push(vdict!{"id"=>format!("box:{id}"),"name"=>format!("{title} box"),"cat"=>"entities","price"=>shelves::clean(spawners,&price),"desc"=>"A box you carry and deploy where you stand."});
        }
    }
}

fn items(shop: &mut Obj, game: &Obj) -> VarArray {
    if SHOP.own(shop) & 1 != 0 {
        return shop.call("items", &[]).to();
    }
    let Some(mut spawners) = obj(game, "spawners") else {
        return VarArray::new();
    };
    let block = block(shop, game);
    let overrides = nested(&block, "items");
    let disabled = block
        .get("disabled")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    let categories = block
        .get("categories")
        .and_then(|v| v.try_to::<VarArray>().ok());
    let factor = multiplier(shop, game, &block);
    let mut out = Vec::new();
    weapon_rows(&mut spawners, &block, &mut out);
    supplies(game, &mut spawners, &block, &mut out);
    let mut kept = VarArray::new();
    for mut item in out {
        let id = item.at("id");
        let cat = item.at("cat");
        if disabled.contains(&id)
            || !categories.as_ref().map_or_else(
                || CATEGORIES.contains(&cat.stringify().to_string().as_str()),
                |cats| cats.contains(&cat),
            )
        {
            continue;
        }
        if let Some(rule) = overrides.get(&id) {
            let price = if let Ok(row) = rule.try_to::<VarDictionary>() {
                if row.get("enabled").is_some_and(|v| !v.booleanize()) {
                    continue;
                }
                row.get("price")
            } else {
                (!rule.is_nil()).then_some(rule)
            };
            if let Some(price) = price {
                item.set("price", shelves::clean(&mut spawners, &price));
            }
        }
        let price = (float(&item.at("price")) * factor).round() as i64;
        item.set("price", price);
        kept.push(&item.to_variant());
        if kept.len() >= 400 {
            break;
        }
    }
    kept
}

pub(crate) fn state(shop: &mut Obj) -> GString {
    if !SHOP.extends(shop) || SHOP.own(shop) & 256 != 0 {
        return shop.call("state_json", &[]).to();
    }
    let Some(game) = obj(shop, "game") else {
        return GString::new();
    };
    let block = block(shop, &game);
    let menu = enabled(shop, &game);
    let mut at = VarArray::new();
    let mut is_open = false;
    let mut closed = GString::new();
    if let Some(mut spawners) = obj(&game, "spawners") {
        is_open = open(&mut spawners);
        for p in sites(&mut spawners, false) {
            let snap = |x: f32| (f64::from(x) * 100.).round() / 100.;
            at.push(&varray![snap(p.x), snap(p.y), snap(p.z)].to_variant());
        }
        if TRADERS.own(&spawners) & 16 != 0 {
            closed = spawners.call("closed_message", &[]).stringify();
        } else if let Some(config) = obj(&game, "config") {
            closed = config.get("trader_closed_message").stringify();
        }
    }
    let rows = if menu {
        items(shop, &game)
    } else {
        VarArray::new()
    };
    Json::stringify(&vdict!{"menu"=>menu,"open"=>is_open,"radius"=>radius(shop,&block),"at"=>&at,"closed_message"=>&closed,"items"=>&rows}.to_variant())
}

fn backpack(game: &Obj, arsenal: Option<&mut Obj>, tier: i64) -> bool {
    let Some(arsenal) = arsenal else { return false };
    if !obj(game, "carry")
        .and_then(|layer| obj(&layer, "carry"))
        .is_some_and(|rules| flag(&rules, "enabled"))
    {
        return false;
    }
    if crate::zz_own::says_again(arsenal, &["equip_backpack"]) {
        return arsenal.call("equip_backpack", vslice![tier]).booleanize();
    }
    let max = obj(arsenal, "carry").map_or(0, |c| {
        c.get("backpack_tiers").to::<PackedFloat32Array>().len() as i64
    });
    if tier <= int(arsenal, "backpack_tier") || tier > max {
        return false;
    }
    arsenal.set("backpack_tier", &tier.to_variant());
    arsenal.emit_signal("carried_changed", &[]);
    true
}

fn give(
    shop: &mut Obj,
    game: &mut Obj,
    player: &mut Obj,
    id: &GString,
    item: &VarDictionary,
) -> GString {
    if SHOP.own(shop) & 64 != 0 {
        return shop.call("_give", vslice![*player, *id, *item]).stringify();
    }
    let key = id.to_string();
    let mut arsenal = obj(player, "weapons").and_then(|rig| obj(&rig, "arsenal"));
    let refuse = |text: &str| GString::from(text);
    let ok = GString::new();
    match key.as_str() {
        "medkit" | "pills" => {
            let pills = key == "pills";
            if !pickup::kit(game, player, pills, false) {
                return refuse(if pills {
                    "Your pills are full."
                } else {
                    "Your medkits are full."
                });
            }
            return ok;
        }
        "heal" => {
            let Some(mut health) = obj(player, "health") else {
                return refuse("You are at full health.");
            };
            if num(&health, "health") >= num(&health, "max_health") {
                return refuse("You are at full health.");
            }
            let health_now = health.get("max_health");
            health.set("health", &health_now);
            return ok;
        }
        "armour" => {
            let Some(mut health) = obj(player, "health") else {
                return refuse("Your armour is full.");
            };
            let current = num(&health, "armour");
            let max = num(&health, "max_armour");
            if current >= max {
                return refuse("Your armour is full.");
            }
            let amount = nested(&block(shop, game), "supplies")
                .get("armour_amount")
                .map_or(50., |v| float(&v));
            let next = (current + amount).min(max);
            health.set("armour", &next.to_variant());
            health.emit_signal("armour_changed", vslice![next]);
            return ok;
        }
        "defib" => {
            if int(player, "defibs") >= 1 {
                return refuse("You already have a defibrillator.");
            }
            if let Some(config) = obj(game, "config") {
                player.set("defibs", &config.get("defib_charges"));
            }
            return ok;
        }
        "refill_all" => {
            if arsenal.is_none() || pickup::ammo(player, 1., PackedStringArray::new()) <= 0 {
                return refuse("Your ammunition is full.");
            }
            return ok;
        }
        _ => {}
    }
    if let Some(tier) = key.strip_prefix("backpack:") {
        let worn = arsenal.as_ref().map_or(0, |a| int(a, "backpack_tier"));
        if !backpack(game, arsenal.as_mut(), tier.parse().unwrap_or_default()) {
            return refuse(if worn > 0 {
                "You already wear a bigger pack."
            } else {
                "You have no use for a backpack."
            });
        }
        return ok;
    }
    if let Some(kind) = key.strip_prefix("box:") {
        let Some(mut boxes) = obj(game, "boxes") else {
            return refuse("Your hands are full.");
        };
        let kind = StringName::from(kind);
        let mut carried = list(player, "carried");
        let cap = obj(game, "config").map_or(0, |config| int(&config, "box_carry"));
        if crate::zz_own::says_again(&boxes, &["carry", "can_carry"]) {
            if !boxes.call("carry", vslice![*player, kind]).booleanize() {
                return refuse("Your hands are full.");
            }
        } else if carried.len() as i64 >= cap || !dict(&boxes, "types").contains_key(&kind) {
            return refuse("Your hands are full.");
        } else {
            carried.push(&kind.to_variant());
        }
        return ok;
    }
    let weapon = StringName::from(&item.get("w").unwrap_or_default().stringify());
    let Some(def) = obj(game, "spawners")
        .and_then(|sp| shelves::weapon_table(&sp))
        .and_then(|table| table.get("_by_id").to::<VarDictionary>().get(&weapon))
        .and_then(|v| as_obj(&v))
    else {
        return refuse("That is not for sale.");
    };
    let pool = def.get("ammo_type").to::<StringName>();
    let owned = arsenal.as_mut().is_some_and(|a| {
        if crate::zz_own::says_again(a, &["carries"]) {
            return a.call("carries", vslice![weapon]).booleanize();
        }
        let mut has = false;
        carry::visit(a, |_, slot| {
            has |= crate::gs_weapon::inventory::slot_id(&slot) == weapon;
        });
        has
    });
    let refill = key.starts_with("refill:");
    if refill || key.starts_with("mag:") {
        let Some(arsenal) = arsenal.as_mut().filter(|_| owned) else {
            return refuse("You do not carry that gun.");
        };
        let count = obj(arsenal, "_ammo")
            .and_then(|ammo| dict(&ammo, "_pools").get(&pool))
            .map_or(0, |v| v.to::<i64>());
        let room = reserve(&def) - count;
        let want = if refill {
            room
        } else {
            int(&def, "magazine").max(1).min(room)
        };
        if want <= 0 || carry::add_ammo(arsenal, &pool, want) <= 0 {
            return refuse("That gun's ammunition is full.");
        }
        return ok;
    }
    if owned {
        if item.at("cat").stringify() == "grenades" && !pool.is_empty() {
            if !arsenal
                .as_mut()
                .is_some_and(|a| carry::add_ammo(a, &pool, 1) > 0)
            {
                return refuse("You cannot carry more.");
            }
            return ok;
        }
        return refuse("You already carry it.");
    }
    let weapon = pickup::resolve(game, weapon);
    if !pickup::give(game, player, &weapon) {
        let why = game.get("arm_failure").stringify();
        return if why.is_empty() {
            refuse("You cannot carry that.")
        } else {
            why
        };
    }
    if item.at("cat").stringify() == "weapons" {
        pickup::select(game, player, &weapon);
    }
    ok
}

pub(crate) fn buy(shop: &mut Obj, player: &mut Obj, id: &GString) -> bool {
    if !SHOP.extends(shop) || SHOP.own(shop) & 2 != 0 {
        return shop.call("buy", vslice![*player, *id]).booleanize();
    }
    let Some(mut game) = obj(shop, "game") else {
        return false;
    };
    if !enabled(shop, &game) || !zz_survivor::is_up(player) {
        return false;
    }
    let who = player.get("player_id");
    if !reach(shop, &game, player) {
        game.emit_signal("refused", vslice![who, "The trader is not here."]);
        return false;
    }
    let Some(found) = items(shop, &game)
        .iter_shared()
        .map(|v| v.to::<VarDictionary>())
        .find(|item| item.at("id").stringify() == *id)
    else {
        game.emit_signal("refused", vslice![who, "That is not for sale."]);
        return false;
    };
    let price = found.at("price").to::<i64>();
    if int(player, "points") < price {
        game.emit_signal(
            "refused",
            vslice![who, format!("That costs {price} points.")],
        );
        return false;
    }
    let why = give(shop, &mut game, player, id, &found);
    if !why.is_empty() {
        game.emit_signal("refused", vslice![who, why]);
        return false;
    }
    let left = (int(player, "points") - price).max(0);
    player.set("points", &left.to_variant());
    game.emit_signal(
        "told",
        vslice![who, format!("Bought {}.", found.at("name").stringify())],
    );
    true
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn shop_items(mut shop: Obj) -> VarArray {
        let _entered = crate::stock::entered(&shop, "items");
        obj(&shop, "game").map_or_else(VarArray::new, |game| items(&mut shop, &game))
    }
    #[func]
    fn shop_enabled(mut shop: Obj) -> bool {
        let _entered = crate::stock::entered(&shop, "menu_enabled");
        obj(&shop, "game").is_some_and(|game| enabled(&mut shop, &game))
    }
    #[func]
    fn shop_radius(mut shop: Obj) -> f64 {
        let _entered = crate::stock::entered(&shop, "radius");
        let block =
            obj(&shop, "game").map_or_else(VarDictionary::new, |game| block(&mut shop, &game));
        radius(&mut shop, &block)
    }
    #[func]
    fn shop_multiplier(mut shop: Obj) -> f64 {
        let _entered = crate::stock::entered(&shop, "multiplier");
        let Some(game) = obj(&shop, "game") else {
            return 1.;
        };
        let block = block(&mut shop, &game);
        multiplier(&mut shop, &game, &block)
    }
    #[func]
    fn shop_reach(mut shop: Obj, player: Obj) -> bool {
        let _entered = crate::stock::entered(&shop, "in_reach");
        obj(&shop, "game").is_some_and(|game| reach(&mut shop, &game, &player))
    }
    #[func]
    fn shop_buy(mut shop: Obj, player: Option<Obj>, id: GString) -> bool {
        let _entered = crate::stock::entered(&shop, "buy");
        player.is_some_and(|mut player| buy(&mut shop, &mut player, &id))
    }
    #[func]
    fn shop_state(mut shop: Obj) -> GString {
        let _entered = crate::stock::entered(&shop, "state_json");
        state(&mut shop)
    }
}
