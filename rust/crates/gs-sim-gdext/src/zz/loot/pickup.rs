//! Pickup results and the rule that a map station remains in place.
use crate::any_dict::AnyPush as _;
use crate::{
    game_frame::{num, obj},
    gs_weapon::{carry, inventory, turn},
    stock::Stock,
    zz_asks::{dict, list},
    zz_tick::{GSSimZzTick, Obj, flag, int},
};
use godot::prelude::*;

static LOOT: Stock = Stock::new("zz_loot.gd", &["use", "price_of"]);
static GAME: Stock = Stock::new("zz_game.gd", &["arm", "_draw", "wear_backpack"]);
static KITS: Stock = Stock::new(
    "zz_consumables.gd",
    &["add_pills", "add_medkit", "pills_full", "medkits_full"],
);

fn arsenal(player: &Obj) -> Option<Obj> {
    obj(player, "weapons").and_then(|rig| obj(&rig, "arsenal"))
}

pub(super) fn resolve(game: &Obj, id: StringName) -> StringName {
    let mut script = game.get_script();
    while let Some(class) = script {
        if let Some(value) = class.get_script_constant_map().get("ZzWeapons")
            && let Ok(weapons) = value.try_to::<Gd<godot::classes::Script>>()
        {
            return crate::zz_hands::resolve(&weapons, id);
        }
        script = class.get_base_script();
    }
    id
}

pub(super) fn give(game: &mut Obj, player: &mut Obj, id: &StringName) -> bool {
    if GAME.own(game) & 1 != 0 {
        return game.call("arm", vslice![*player, *id]).booleanize();
    }
    game.set("arm_failure", &GString::new().to_variant());
    if obj(player, "weapons").is_none() && !game.call("_build_rig", vslice![*player]).booleanize() {
        return false;
    }
    let mut rig = obj(player, "weapons");
    let mut arsenal = arsenal(player);
    let (Some(rig), Some(arsenal)) = (rig.as_mut(), arsenal.as_mut()) else {
        return false;
    };
    {
        let thrown = inventory::definition(arsenal, id).is_some_and(|def| int(&def, "slot") == 5);
        let wider = if thrown {
            game.get("hands")
                .try_to::<Gd<crate::zz_hands::GSSimZzHands>>()
                .ok()
                .and_then(|hands| hands.bind().widen(arsenal))
        } else {
            None
        };
        let answer = if !flag(rig, "_ready_for_use") || crate::zz_own::says_again(rig, &["give"]) {
            rig.call("give", vslice![*id, true]).try_to::<Obj>().ok()
        } else {
            Some(inventory::give(arsenal, id, true))
        };
        if let Some((mut rules, capacity)) = wider {
            rules.set("slot_capacity", &capacity.to_variant());
        }
        if answer.as_ref().is_some_and(|result| flag(result, "ok")) {
            game.emit_signal("player_armed", vslice![player.get("player_id"), *id]);
            true
        } else {
            if let Some(error) = answer.and_then(|result| obj(&result, "error"))
                && error.get("code").stringify() == "quota"
            {
                game.set("arm_failure", &error.get("message"));
            }
            false
        }
    }
}

fn arm(game: &mut Obj, player: &mut Obj, item: &StringName, draw: bool) -> bool {
    let id = resolve(game, item.clone());
    if !give(game, player, &id) {
        let why = game.get("arm_failure");
        if !why.stringify().is_empty() {
            game.emit_signal("refused", vslice![player.get("player_id"), why]);
        }
        return false;
    }
    if draw {
        select(game, player, &id);
    }
    true
}

pub(super) fn select(game: &mut Obj, player: &Obj, id: &StringName) {
    if GAME.own(game) & 2 != 0 {
        game.call("_draw", vslice![*player, *id]);
        return;
    }
    let Some(mut arsenal) = arsenal(player) else {
        return;
    };
    let Some(def) = inventory::definition(&arsenal, id) else {
        return;
    };
    let slot = int(&def, "slot");
    let equipped = if crate::zz_own::says_again(&arsenal, &["equip", "_force_select"]) {
        arsenal.call("equip", vslice![slot]).booleanize()
    } else if int(&arsenal, "_current") != slot && dict(&arsenal, "_slots").contains_key(slot) {
        carry::force(&mut arsenal, slot);
        true
    } else {
        false
    };
    if !equipped {
        turn::select(arsenal, slot, int(game, "_tick"));
    }
    player.clone().set("wanted_slot", &slot.to_variant());
}

pub(crate) fn ammo(player: &Obj, fraction: f64, types: PackedStringArray) -> i64 {
    let Some(mut arsenal) = arsenal(player) else {
        return 0;
    };
    let Some(ammo) = obj(&arsenal, "_ammo") else {
        return 0;
    };
    let mut pools = dict(&ammo, "_pools")
        .keys_array()
        .iter_shared()
        .filter_map(|v| v.try_to_relaxed::<StringName>().ok())
        .filter(|pool| types.is_empty() || types.as_slice().contains(&GString::from(pool)))
        .collect::<Vec<_>>();
    pools.sort_by_key(|pool| pool.to_string());
    let caps = dict(&ammo, "_caps");
    let mut total = 0;
    for pool in pools {
        let cap = caps.get(&pool).map_or(0, |v| v.to::<i64>());
        let amount = ((cap as f64 * fraction).ceil() as i64).max(1);
        total += carry::add_ammo(&mut arsenal, &pool, amount);
    }
    total
}

pub(crate) fn kit(game: &mut Obj, player: &mut Obj, pills: bool, say: bool) -> bool {
    let Some(mut kits) = obj(game, "consumables") else {
        return false;
    };
    let (method, field, limit, weight, item) = if pills {
        ("add_pills", "pills", "pills_max", "weight_pills", "pills")
    } else {
        (
            "add_medkit",
            "medkits",
            "medkit_max",
            "weight_medkit",
            "medkit",
        )
    };
    if !KITS.extends(&kits) || KITS.own(&kits) != 0 {
        return kits.call(method, vslice![*player, say]).booleanize();
    }
    let count = int(player, field);
    let max = int(&kits, limit);
    let full = max > 0 && count >= max;
    let fits = obj(game, "carry").is_none_or(|mut layer| {
        let Some(arsenal) = arsenal(player) else {
            return true;
        };
        if crate::zz_own::says_again(&layer, &["kit_fits", "loaded"]) {
            return layer.call("kit_fits", vslice![*player, item]).booleanize();
        }
        if !obj(&layer, "carry").is_some_and(|rules| flag(&rules, "enabled")) {
            return true;
        }
        let Some(config) = obj(&layer, "kits") else {
            return true;
        };
        let used = carry::weight(&arsenal)
            + num(&config, "weight_medkit").max(0.) * int(player, "medkits") as f64
            + num(&config, "weight_pills").max(0.) * int(player, "pills") as f64;
        used + num(&config, weight).max(0.) <= carry::capacity(&arsenal) + 0.001
    });
    if full || !fits {
        if say {
            let why = if !full {
                "Too heavy to carry."
            } else if pills {
                "Your pills are full."
            } else {
                "Your medkits are full."
            };
            game.emit_signal("refused", vslice![player.get("player_id"), why]);
        }
        return false;
    }
    player.set(field, &(count + 1).to_variant());
    true
}

fn backpack(game: &mut Obj, player: &Obj, tier: i64) -> bool {
    if GAME.own(game) & 4 != 0 {
        return game
            .call("wear_backpack", vslice![*player, tier])
            .booleanize();
    }
    let id = player.get("player_id");
    let Some(mut arsenal) = arsenal(player).filter(|_| {
        obj(game, "carry")
            .and_then(|layer| obj(&layer, "carry"))
            .is_some_and(|rules| flag(&rules, "enabled"))
    }) else {
        game.emit_signal("refused", vslice![id, "You have no use for a backpack."]);
        return false;
    };
    let put = if crate::zz_own::says_again(&arsenal, &["equip_backpack"]) {
        arsenal.call("equip_backpack", vslice![tier]).booleanize()
    } else {
        let max = obj(&arsenal, "carry").map_or(0, |rules| {
            rules.get("backpack_tiers").to::<PackedFloat32Array>().len() as i64
        });
        if tier <= int(&arsenal, "backpack_tier") || tier > max {
            false
        } else {
            arsenal.set("backpack_tier", &tier.to_variant());
            arsenal.emit_signal("carried_changed", &[]);
            true
        }
    };
    if !put {
        game.emit_signal("refused", vslice![id, "You already wear a bigger pack."]);
        return false;
    }
    game.emit_signal(
        "told",
        vslice![
            id,
            format!("Backpack: you can carry {:.0}.", carry::capacity(&arsenal))
        ],
    );
    true
}

pub(crate) fn take(loot: &mut Obj, id: i64, player: &mut Obj) {
    if !LOOT.extends(loot) || LOOT.own(loot) & 1 != 0 {
        loot.call("use", vslice![id, *player]);
        return;
    }
    let Some(row) = dict(loot, "entries")
        .get(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let Some(mut game) = obj(loot, "game") else {
        return;
    };
    let Some(config) = obj(&game, "config") else {
        return;
    };
    let by = player.get("player_id").to::<StringName>();
    let item = row.at("item").to::<StringName>();
    let kind = row.at("kind").stringify().to_string();
    let spent = match kind.as_str() {
        "weapon" | "throwable" => arm(&mut game, player, &item, kind == "weapon"),
        "ammo" => {
            let station = row.contains_key("types");
            let price = if LOOT.own(loot) & 2 != 0 {
                loot.call("price_of", vslice![id]).to::<i64>()
            } else {
                row.get("price").map_or(0, |v| v.to::<i64>())
            };
            let fixed = obj(&game, "spawners").is_some_and(|mut spawners| {
                if crate::zz_own::says_again(&spawners, &["lays"]) {
                    return spawners.call("lays", vslice![id]).booleanize();
                }
                dict(&spawners, "_inst_of").contains_key(id)
            });
            let share = if station {
                num(&config, "ammo_station_fraction")
            } else {
                row.get("fraction")
                    .map_or(1., |v| crate::game_frame::float(&v))
            };
            let types = row
                .get("types")
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default();
            let filled = ammo(player, share, types);
            game.emit_signal("ammo_given", vslice![by]);
            !station && (price > 0 || row.contains_key("fraction") || fixed) && filled > 0
        }
        "medkit" | "pills" => kit(&mut game, player, kind == "pills", true),
        "defib" => {
            if int(player, "defibs") >= 1 {
                game.emit_signal("refused", vslice![by, "You already have a defibrillator."]);
                return;
            }
            player.set("defibs", &config.get("defib_charges"));
            true
        }
        "backpack" => backpack(&mut game, player, GString::from(&item).to_int()),
        "box" => {
            let Some(mut boxes) = obj(&game, "boxes") else {
                return;
            };
            let cap = int(&config, "box_carry");
            if cap > 0 {
                let mut carried = list(player, "carried");
                if carried.len() as i64 >= cap {
                    game.emit_signal(
                        "refused",
                        vslice![by, "Your hands are full: deploy the box you have first."],
                    );
                    return;
                }
                super::remove(loot, id, by);
                if crate::zz_own::says_again(&boxes, &["carry", "can_carry"]) {
                    boxes.call("carry", vslice![*player, item]);
                } else if dict(&boxes, "types").contains_key(&item) {
                    carried.push(&item.to_variant());
                }
            } else {
                super::remove(loot, id, by);
                super::opening::open(&mut boxes, item, player, row.at("at").to(), false);
            }
            return;
        }
        _ => false,
    };
    if spent {
        super::remove(loot, id, by);
    }
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn take_loot(mut loot: Obj, id: i64, mut player: Obj) {
        let _entered = crate::stock::entered(&loot, "use");
        take(&mut loot, id, &mut player);
    }
    #[func]
    fn give_ammo(player: Obj, fraction: f64, types: PackedStringArray) -> i64 {
        ammo(&player, fraction, types)
    }
}
