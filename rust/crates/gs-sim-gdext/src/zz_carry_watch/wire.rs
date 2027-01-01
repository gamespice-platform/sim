//! The load a player carries, both to the local HUD and to the owner's mirror.
use super::{GSSimZzCarryWatch, Obj};
use crate::{
    game_frame::{num, obj},
    gs_weapon::{carry, fitting, inventory},
    stock::Stock,
    zz_asks::dict,
    zz_tick::{flag, int},
};
use godot::{
    classes::{Json, Node3D},
    prelude::*,
};

static LAYER: Stock = Stock::new("zz_carry.gd", &["state_json", "describe_kits", "loaded"]);
static GAME: Stock = Stock::new("zz_game.gd", &["_too_heavy"]);

fn snap(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}

pub(crate) fn state(layer: &mut Obj, player: &Obj) -> VarDictionary {
    let Some(arsenal) = obj(player, "weapons").and_then(|rig| obj(&rig, "arsenal")) else {
        return vdict! {"on"=>false};
    };
    let Some(mut rules) = obj(layer, "carry") else {
        return vdict! {"on"=>false};
    };
    let on = flag(&rules, "enabled");
    let kits = obj(layer, "kits");
    let mut iw = VarDictionary::new();
    if LAYER.own(layer) & 2 != 0 {
        iw = layer.call("describe_kits", &[]).to();
    } else if let Some(kits) = kits.as_ref() {
        iw.set("medkit", &kits.get("weight_medkit"));
        iw.set("pills", &kits.get("weight_pills"));
    }
    let mut by_slot = std::collections::BTreeMap::<i64, Vec<Obj>>::new();
    carry::visit(&arsenal, |slot, item| {
        by_slot.entry(slot).or_default().push(item)
    });
    let mut guns = VarArray::new();
    let mut slots = VarDictionary::new();
    let mut catalogue = obj(&arsenal, "attachments");
    let mut factor = num(&rules, "multiplier");
    for (_, row) in dict(&rules, "_mods").iter_shared() {
        factor *= row.to::<VarDictionary>().at("weight").to::<f64>();
    }
    if crate::zz_own::says_again(&rules, &["weight_factor"]) {
        factor = rules.call("weight_factor", &[]).to();
    }
    for (slot, items) in by_slot {
        let mut ids = VarArray::new();
        for item in items {
            let id = GString::from(&inventory::slot_id(&item));
            let Some(def) = obj(&item, "def") else {
                continue;
            };
            let code = if let (Some(catalogue), Some(mut fit)) =
                (catalogue.as_mut(), obj(&item, "fitting"))
            {
                fitting::encode(catalogue, &def, &mut fit)
            } else {
                0
            };
            let mut weight = num(&def, "weight");
            if on {
                weight = if crate::zz_own::says_again(&rules, &["weight_of"]) {
                    rules.call("weight_of", vslice![def]).to()
                } else {
                    weight * factor
                };
            }
            ids.push(&id.to_variant());
            guns.push(&varray![&id, slot, snap(weight, 100.), code].to_variant());
        }
        slots.set(slot.to_string(), &ids);
    }
    let mut result = vdict! {"guns"=>&guns,"iw"=>&iw,"on"=>on};
    if !on {
        return result;
    }
    let mut loaded = carry::weight(&arsenal);
    if LAYER.own(layer) & 4 != 0 {
        loaded = layer.call("loaded", vslice![*player, arsenal]).to();
    } else if let Some(kits) = kits {
        loaded += int(player, "medkits") as f64 * num(&kits, "weight_medkit").max(0.);
        loaded += int(player, "pills") as f64 * num(&kits, "weight_pills").max(0.);
    }
    let limit = carry::capacity(&arsenal);
    let scale = if crate::zz_own::says_again(&rules, &["speed_scale"]) {
        rules.call("speed_scale", vslice![loaded, limit]).to()
    } else if int(&rules, "over_limit") != 0 || loaded <= limit || loaded <= 0. {
        1.
    } else {
        (1. - (loaded - limit) / loaded.max(0.001))
            .clamp(num(&rules, "slow_floor").clamp(0.05, 1.), 1.)
    };
    result.set("w", snap(loaded, 10.));
    result.set("l", snap(limit, 10.));
    result.set("tier", int(&arsenal, "backpack_tier"));
    result.set(
        "max",
        rules.get("backpack_tiers").to::<PackedFloat32Array>().len() as i64,
    );
    result.set("scale", snap(scale, 100.));
    result.set("cur", int(&arsenal, "_current"));
    result.set("slots", &slots);
    result
}

pub(crate) fn state_json(layer: &mut Obj, player: &Obj) -> GString {
    if !LAYER.extends(layer) || LAYER.own(layer) & 1 != 0 {
        return layer.call("state_json", vslice![*player]).to();
    }
    Json::stringify(&state(layer, player).to_variant())
}

pub(crate) fn drop_overweight(game: &mut Obj, player: &Obj, id: &StringName) {
    if !GAME.extends(game) || GAME.own(game) != 0 {
        game.call("_too_heavy", vslice![*player, *id]);
        return;
    }
    let title = obj(player, "weapons")
        .and_then(|rig| obj(&rig, "arsenal"))
        .and_then(|arsenal| inventory::definition(&arsenal, id))
        .map(|def| def.get("display_name").stringify())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| GString::from(id).capitalize());
    game.emit_signal(
        "told",
        vslice![
            player.get("player_id"),
            format!("Too heavy: you dropped {title}.")
        ],
    );
    if let Some(mut loot) = obj(game, "loot")
        && let Ok(node) = player.clone().try_cast::<Node3D>()
    {
        let kind = StringName::from("weapon");
        let point = node.get_global_position();
        #[cfg(all(
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        ))]
        crate::zz::loot::add(&mut loot, kind, id.clone(), point, 120., 0);
        #[cfg(not(all(
            feature = "zombie",
            feature = "present",
            feature = "figure",
            feature = "volumes"
        )))]
        loot.call("add", vslice![kind, id, point, 120.]);
    }
}

#[godot_api(secondary)]
impl GSSimZzCarryWatch {
    #[func]
    fn dirty(mut player: Obj) {
        player.set("carry_dirty", &true.to_variant());
    }
    #[func]
    fn state_json(mut layer: Obj, player: Obj) -> GString {
        let _entered = crate::stock::entered(&layer, "state_json");
        state_json(&mut layer, &player)
    }
    #[func]
    fn drop_overweight(mut game: Obj, player: Obj, id: StringName) {
        let _entered = crate::stock::entered(&game, "_too_heavy");
        drop_overweight(&mut game, &player, &id);
    }
}
