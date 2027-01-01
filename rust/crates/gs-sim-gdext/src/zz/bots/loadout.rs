//! The weapon pack has already populated its catalogue before the first bot
//! command. Read its live definitions and pack overrides on each cache refill.
use super::GSSimZzBots;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::dict,
    zz_tick::{Obj, int, rows},
};
use godot::{classes::Script, prelude::*};

static HOOKS: Stock = Stock::new("zz_bots.gd", &["_weapon_facts", "_primary_slots"]);
static SPAWNERS: Stock = Stock::new("zz_spawners.gd", &["refusal", "price_of"]);
static DROPS: Stock = Stock::new("gs_weapon_drops.gd", &["snapshot", "count"]);

fn catalogue(owner: &Obj) -> Option<(Obj, Obj, VarDictionary)> {
    let mut script = owner.get_script()?;
    let weapons = loop {
        if let Some(weapons) = script.get_script_constant_map().get("ZzWeapons") {
            break weapons.try_to::<Gd<Script>>().ok()?;
        }
        script = script.get_base_script()?;
    };
    let constants = weapons.get_script_constant_map();
    let packs = constants.get("ZzPackList")?.try_to::<Obj>().ok()?;
    let rules = dict(&packs, "config")
        .get(&"weapons".to_variant())
        .map(|raw| crate::any_dict::element(&raw))
        .unwrap_or_default();
    Some((weapons.upcast(), packs, rules))
}

fn rating(def: &Obj, id: &Variant, rules: &VarDictionary) -> f64 {
    if let Some(value) = rules
        .get("rating")
        .and_then(|v| crate::any_dict::element(&v).get(&id.stringify()))
    {
        return crate::game_frame::float(&value);
    }
    let Some(tuning) = obj(def, "tuning") else {
        return 0.;
    };
    if !tuning
        .get_property_list()
        .iter_shared()
        .any(|row| row.at("name").to_string() == "damage")
    {
        return 0.;
    }
    let per_use = num(&tuning, "damage") * num(&tuning, "pellets").max(1.)
        + num(&tuning, "splash_damage") * 0.25;
    per_use / (num(def, "use_interval_ticks") / num(def, "authored_tick_rate").max(1.)).max(0.05)
}

pub(in crate::zz) fn facts(owner: &mut Obj, id: &Variant) -> VarDictionary {
    if HOOKS.own(owner) & 1 != 0 {
        return owner.call("_weapon_facts", std::slice::from_ref(id)).to();
    }
    let Some((weapons, _, rules)) = catalogue(owner) else {
        return VarDictionary::new();
    };
    let Some(def) = dict(&weapons, "_by_id")
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return VarDictionary::new();
    };
    let tags = def.get("tags").to::<Array<StringName>>();
    let explosive = tags.contains(&StringName::from("explosive"))
        && !tags.contains(&StringName::from("thrown"));
    vdict! {"explosive"=>explosive,"rating"=>rating(&def,id,&rules),"slot"=>int(&def,"slot")}
}

pub(in crate::zz) fn primary(owner: &mut Obj) -> PackedInt64Array {
    if HOOKS.own(owner) & 2 != 0 {
        return owner.call("_primary_slots", &[]).to();
    }
    let mut out = PackedInt64Array::new();
    let Some((weapons, packs, rules)) = catalogue(owner) else {
        return out;
    };
    let legacy = weapons
        .clone()
        .cast::<Script>()
        .get_script_constant_map()
        .at("LEGACY")
        .to::<VarDictionary>();
    let modern = "zz_modern_weapons";
    let restricted = dict(&packs, "providers").contains_key(&modern.to_variant())
        && !rules.get("legacy").is_some_and(|v| v.booleanize());
    let providers = dict(&packs, "pack_of");
    let defs = rows(&weapons.get("_defs"));
    for tier in ["primary", "heavy"] {
        for def in defs.iter().filter_map(|raw| raw.try_to::<Obj>().ok()) {
            let id = def.get("id");
            if id.to_string() == "fists"
                || !def
                    .get("tags")
                    .to::<Array<StringName>>()
                    .contains(&StringName::from(tier))
            {
                continue;
            }
            if restricted
                && (legacy.contains_key(&id)
                    || providers
                        .get(&id.stringify().to_variant())
                        .is_some_and(|v| v.to_string() != modern))
            {
                continue;
            }
            let slot = int(&def, "slot");
            if !out.as_slice().contains(&slot) {
                out.push(slot)
            }
        }
    }
    out
}

pub(in crate::zz) fn refused(spawners: &mut Obj, who: &Obj, id: i64) -> bool {
    if !SPAWNERS.extends(spawners) || SPAWNERS.own(spawners) != 0 {
        return !spawners
            .call("refusal", vslice![id, *who])
            .to_string()
            .is_empty();
    }
    if dict(spawners, "_shelf").contains_key(&id.to_variant())
        && !spawners.get("_open").booleanize()
    {
        return true;
    }
    let price = dict(spawners, "_price_of")
        .get(&id.to_variant())
        .map_or(0, |v| v.to::<i64>());
    price > 0 && int(who, "points") < price
}

pub(in crate::zz) fn dropped(drops: &Obj) -> Option<Vec<(Variant, Vector3)>> {
    if !DROPS.extends(drops) || DROPS.own(drops) != 0 {
        return None;
    }
    let entries = dict(drops, "_entries");
    Some(
        entries
            .values_array()
            .iter_shared()
            .filter_map(|entry| {
                let row = crate::any_dict::element(&entry);
                let body = row
                    .get("body")?
                    .try_to::<Gd<godot::classes::Node3D>>()
                    .ok()?;
                let state = crate::any_dict::element(&row.get("state")?);
                Some((state.get("id")?, body.get_global_position()))
            })
            .collect(),
    )
}

#[godot_api(secondary)]
impl GSSimZzBots {
    #[func]
    fn weapon_facts(mut owner: Obj, id: StringName) -> VarDictionary {
        let _entered = crate::stock::entered(&owner, "_weapon_facts");
        facts(&mut owner, &id.to_variant())
    }
    #[func]
    fn primary_slots(mut owner: Obj) -> PackedInt64Array {
        let _entered = crate::stock::entered(&owner, "_primary_slots");
        primary(&mut owner)
    }
}
