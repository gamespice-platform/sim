//! GSWeaponNativeWorld's definition, type and pool tables, shared by the script and the seated world.
use super::{seat::GSSimWeaponSeat, turn, uses};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;
static DEFS: Stock = Stock::new(
    "gs_weapon_native_defs.gd",
    &[
        "number",
        "pool_of",
        "type_of",
        "projectile_of",
        "row_of",
        "type_rows",
    ],
);
static BALLISTICS: Stock = Stock::new("gs_weapon_ballistics.gd", &[]);

fn own(defs: &Obj, mask: u32) -> bool {
    !DEFS.extends(defs) || DEFS.own(defs) & mask != 0
}

fn index(defs: &Obj, key: &Variant, table: &str, numbers: &str) -> i64 {
    let map = defs.get(numbers);
    if let Some(known) = map.to::<AnyDictionary>().get(key) {
        return known.to();
    }
    let list = defs.get(table);
    let next = list.to::<AnyArray>().len() as i64;
    map.call("set", vslice![*key, next]);
    list.call("append", std::slice::from_ref(key));
    next
}

pub(crate) fn number(defs: &mut Obj, def: &Variant) -> i64 {
    if own(defs, 1) {
        return defs.call("number", std::slice::from_ref(def)).to();
    }
    index(defs, def, "defs", "index_by_def")
}

pub(crate) fn pool_of(defs: &mut Obj, pool: &StringName) -> i64 {
    if own(defs, 2) {
        return defs.call("pool_of", vslice![*pool]).to();
    }
    if pool.is_empty() {
        return -1;
    }
    index(defs, &pool.to_variant(), "pools", "pool_index")
}

pub(crate) fn type_of(defs: &mut Obj, kind: &Variant) -> i64 {
    if own(defs, 4) {
        return defs.call("type_of", std::slice::from_ref(kind)).to();
    }
    if kind.is_nil() {
        return -1;
    }
    index(defs, kind, "types", "type_index")
}

fn projectile(defs: &mut Obj, id: &StringName) -> i64 {
    if own(defs, 8) {
        return defs.call("projectile_of", vslice![*id]).to();
    }
    let mut list = defs.get("projectiles").to::<Array<StringName>>();
    if let Some(index) = list.iter_shared().position(|item| item == *id) {
        return index as i64;
    }
    let next = list.len() as i64;
    list.push(id);
    next
}

pub(crate) fn type_rows(defs: &mut Obj) -> Array<VarDictionary> {
    if own(defs, 32) {
        return defs.call("type_rows", &[]).to();
    }
    let mut rows = Array::new();
    for kind in defs.get("types").to::<AnyArray>().iter_shared() {
        let kind = kind.to::<Obj>();
        let mut row = VarDictionary::new();
        row.set("name", &kind.get("id").stringify());
        for key in [
            "falloff_start",
            "falloff_end",
            "falloff_floor",
            "armour_share",
            "armour_wear",
            "self_scale",
            "friendly_scale",
            "uses_hit_groups",
            "knockback_per_point",
            "lethal_is_final",
        ] {
            row.set(key, &kind.get(key));
        }
        rows.push(&row);
    }
    rows
}

fn ballistics(
    defs: &mut Obj,
    row: &mut VarDictionary,
    b: Option<&Obj>,
    action: i64,
    params: &VarDictionary,
) {
    if let Some(b) = b {
        for key in [
            "damage",
            "min_charge_damage",
            "max_range",
            "pellets",
            "fixed_pattern",
            "speed",
            "min_speed",
            "gravity_scale",
            "radius",
            "life_ticks",
            "splash_radius",
            "splash_damage",
            "splash_hurts_owner",
        ] {
            row.set(key, &b.get(key));
        }
        row.set("damage_type", type_of(defs, &b.get("damage_type")));
        row.set("splash_type", type_of(defs, &b.get("splash_type")));
        return;
    }
    let param = |name: &str, default: f64| {
        params.get(name).map_or(default, |v| match v.get_type() {
            VariantType::INT | VariantType::FLOAT => crate::game_frame::float(&v),
            _ => default,
        })
    };
    let (damage, reach, speed) = match action {
        1 => (param("damage", 50.0), param("reach", 2.0), 60.0),
        2 => (param("damage", 50.0), 200.0, param("speed", 60.0)),
        3 => (param("damage", 0.0), 200.0, param("speed", 18.0)),
        4 => (param("damage", 8.0), param("max_range", 20.0), 60.0),
        _ => (20.0, 200.0, 60.0),
    };
    row.set("damage", damage);
    row.set("min_charge_damage", damage);
    row.set("damage_type", -1);
    row.set("max_range", reach);
    row.set("pellets", 1);
    row.set("fixed_pattern", false);
    row.set("speed", speed);
    row.set("min_speed", speed);
    row.set("gravity_scale", 0.0);
    row.set("radius", 0.1);
    row.set("life_ticks", 384);
    row.set("splash_radius", 0.0);
    row.set("splash_damage", 0.0);
    row.set("splash_type", -1);
    row.set("splash_hurts_owner", true);
}

fn action(defs: &mut Obj, row: &mut VarDictionary, def: &Obj, params: &VarDictionary, action: i64) {
    let value = |key: &str| {
        def.get("tuning")
            .try_to::<Obj>()
            .ok()
            .map(|tuning| tuning.get(key))
            .filter(|v| !v.is_nil())
            .or_else(|| params.get(key))
    };
    let number = |key: &str, default: f64| {
        value(key).map_or(default, |v| match v.get_type() {
            VariantType::INT | VariantType::FLOAT => crate::game_frame::float(&v),
            _ => default,
        })
    };
    match action {
        1 => {
            row.set("arc_degrees", number("arc_degrees", 30.0));
            row.set("rays", (number("rays", 3.0) as i64).max(1));
        }
        2 | 3 => {
            let id = value("projectile_id").unwrap_or_else(|| def.get("id"));
            row.set(
                "projectile",
                projectile(defs, &StringName::from(&id.stringify())),
            );
            if action == 3 {
                row.set("fuse_ticks", number("fuse_ticks", 256.0) as i64);
                row.set(
                    "cook_speed",
                    value("speed_scales_with_cook")
                        .is_some_and(|v| v.try_to_relaxed::<bool>().unwrap_or(false)),
                );
            }
        }
        4 => {
            row.set("ramp_ticks", number("ramp_ticks", 0.0) as i64);
            row.set("ramp_from", number("ramp_from", 0.4));
        }
        _ => {}
    }
}

pub(super) fn row_of(defs: &mut Obj, def: &Obj, arsenal: &Obj) -> VarDictionary {
    if own(defs, 16) {
        return defs.call("row_of", vslice![*def, *arsenal]).to();
    }
    let b = def
        .get("tuning")
        .try_to::<Obj>()
        .ok()
        .filter(|b| BALLISTICS.extends(b));
    let params = def.get("params").to::<VarDictionary>();
    let stock = crate::stock::constant(defs, "STOCK")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let kind = stock
        .get(&def.get("behaviour_path"))
        .map_or(5, |v| v.to::<i64>());
    let mut row = VarDictionary::new();
    row.set("name", &def.get("id").stringify());
    row.set(
        "id",
        defs.get("index_by_def")
            .to::<AnyDictionary>()
            .get(&def.to_variant())
            .map_or(-1, |v| v.to::<i64>()),
    );
    row.set("mode", &def.get("fire_mode"));
    row.set("authored_rate", &def.get("authored_tick_rate"));
    row.set("cost", &def.get("cost_per_use"));
    row.set("ammo", pool_of(defs, &def.get("ammo_type").to()));
    row.set(
        "charge_hold_seconds",
        params
            .get("charge_max_hold_sec")
            .map_or(0.0, |value| crate::game_frame::float(&value)),
    );
    row.set("action", kind);
    let modes = turn::with(arsenal.clone(), |turn| turn.modes(def));
    row.set("modes", &modes.iter_shared().collect::<PackedInt64Array>());
    for key in [
        "slot",
        "magazine",
        "reserve",
        "reserve_max",
        "infinite_reserve",
        "auto_reload",
        "reload_per_round",
        "use_interval_ticks",
        "fire_buffer_seconds",
        "burst_count",
        "burst_interval_ticks",
        "charge_ticks",
        "min_charge",
        "charge_requires_min",
        "reload_ticks",
        "reload_start_ticks",
        "deploy_ticks",
        "holster_ticks",
        "weight",
    ] {
        row.set(key, &def.get(key));
    }
    let (tuning, recoil) = if let Some(b) = b.as_ref() {
        uses::definition_rows(defs, def, arsenal, b)
    } else {
        (
            PackedFloat64Array::from(&[0.0; 16][..]),
            PackedFloat64Array::new(),
        )
    };
    row.set("tuning", &tuning);
    ballistics(defs, &mut row, b.as_ref(), kind, &params);
    action(defs, &mut row, def, &params, kind);
    if b.is_some() {
        row.set("recoil", &recoil)
    }
    let extend = defs.get("extend").to::<Callable>();
    if extend.is_valid() {
        #[cfg(all(
            feature = "world",
            feature = "present",
            feature = "players",
            feature = "motor"
        ))]
        if crate::fc_tick::gun_turn::weapon_rows::extend(&extend, def, &mut row) {
            return row;
        }
        extend.call(vslice![*def, row]);
    }
    row
}

#[godot_api(secondary)]
impl GSSimWeaponSeat {
    #[func]
    fn definition_row(mut defs: Obj, def: Obj, arsenal: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&defs, "row_of");
        row_of(&mut defs, &def, &arsenal)
    }
    #[func]
    fn type_rows(mut defs: Obj) -> Array<VarDictionary> {
        let _entered = crate::stock::entered(&defs, "type_rows");
        type_rows(&mut defs)
    }
    #[func]
    fn number(mut defs: Obj, def: Obj) -> i64 {
        let _entered = crate::stock::entered(&defs, "number");
        number(&mut defs, &def.to_variant())
    }
    #[func]
    fn pool_of(mut defs: Obj, pool: StringName) -> i64 {
        let _entered = crate::stock::entered(&defs, "pool_of");
        pool_of(&mut defs, &pool)
    }
    #[func]
    fn type_of(mut defs: Obj, kind: Option<Obj>) -> i64 {
        let _entered = crate::stock::entered(&defs, "type_of");
        type_of(&mut defs, &kind.to_variant())
    }
    #[func]
    fn projectile_of(mut defs: Obj, id: StringName) -> i64 {
        let _entered = crate::stock::entered(&defs, "projectile_of");
        projectile(&mut defs, &id)
    }
}
