//! Effective arena ADS rows. Their source dictionaries and revision are the host's.
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static RULES: Stock = Stock::new(
    "aw_ads_rules.gd",
    &[
        "value_for",
        "_value_now",
        "aim_row_for",
        "view_row_for",
        "wall_for",
        "strafe_for",
        "zoom_for",
        "zoom_levels_for",
        "enabled_for",
        "aim_time_for",
        "move_speed_for",
        "spread_for",
        "recoil_for",
        "view_scale_for",
        "quickscope_fire_min_for",
        "wall_shot_for",
        "sway_for",
        "scope_fade_start_for",
        "scope_lens_min_for",
        "aim_zoom_for",
        "aim_arms_for",
        "set_def_row",
    ],
);
static VIEW: Stock = Stock::new("aw_view_model.gd", &["zoom_scales", "_wall_numbers"]);
const VALUE: u32 = 1;
const NOW: u32 = 2;
const AIM_ROW: u32 = 4;
const VIEW_ROW: u32 = 8;
const WALL: u32 = 16;
const STRAFE: u32 = 32;
const ZOOM: u32 = 64;
const LEVELS: u32 = 128;
const NUMBERS: u32 = !255;

fn owns(rules: &Obj, hook: u32) -> bool {
    !RULES.extends(rules) || RULES.own(rules) & hook != 0
}

pub(crate) fn set_row(rules: &Obj, id: &StringName, row: &Variant) {
    if owns(rules, 1 << 21) {
        rules.clone().call("set_def_row", &vslice![id, row]);
        return;
    }
    stock_set_row(rules, id, row)
}

pub(super) fn stock_set_row(rules: &Obj, id: &StringName, row: &Variant) {
    let key = GString::from(id);
    let mut source = rules.get("_def_row_from").to::<VarDictionary>();
    if source.get(&key).is_some_and(|value| value == *row) {
        return;
    }
    let mut clean = VarDictionary::new();
    if let Ok(row) = row.try_to::<VarDictionary>() {
        source.set(&key, row.duplicate_deep());
        let specs = rules.get("_specs").to::<VarDictionary>();
        for (name, value) in row.iter_shared() {
            let Some(spec) = specs
                .get(&name)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let kind = spec.at("default").get_type();
            match kind {
                VariantType::BOOL if value.get_type() == kind => clean.set(name, value),
                VariantType::STRING
                    if value.get_type() == kind
                        && Color::from_html(&value.to::<GString>()).is_some() =>
                {
                    clean.set(name, value)
                }
                _ if matches!(value.get_type(), VariantType::FLOAT | VariantType::INT)
                    && !matches!(kind, VariantType::BOOL | VariantType::STRING) =>
                {
                    let number = crate::game_frame::float(&value);
                    if number >= spec.at("min").to::<f64>() && number <= spec.at("max").to::<f64>()
                    {
                        clean.set(name, number)
                    }
                }
                _ => {}
            }
        }
    } else {
        source.set(&key, row)
    }
    let mut rows = rules.get("def_rows").to::<VarDictionary>();
    if clean.is_empty() {
        rows.remove(&key);
    } else {
        rows.set(&key, clean)
    }
    let rev = rules.get("revision").to::<i64>() + 1;
    rules.clone().set("revision", &rev.to_variant());
}

fn base(rules: &mut Obj, id: &StringName, key: &GString) -> Variant {
    if owns(rules, NOW) {
        return rules.call("_value_now", &vslice![id, key]);
    }
    let name = GString::from(id);
    let seeds = rules.get("_def_row_from").to::<VarDictionary>();
    if !seeds.contains_key(&name) {
        rules.call("_seed_def_row", &[id.to_variant()]);
    }
    for store in ["weapons", "def_rows"] {
        let rows = rules.get(store).to::<VarDictionary>();
        if let Some(v) = rows
            .get(&name)
            .and_then(|row| row.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get(key))
        {
            return v;
        }
    }
    if let Some(v) = rules.get("base").to::<VarDictionary>().get(key) {
        return v;
    }
    rules
        .get("_specs")
        .to::<VarDictionary>()
        .get(key)
        .and_then(|entry| entry.try_to::<VarDictionary>().ok())
        .and_then(|spec| spec.get("default"))
        .unwrap_or_default()
}

fn keep(rules: &mut Obj) -> bool {
    if !rules.get("cache_values").booleanize() {
        return false;
    }
    let revision = rules.get("revision");
    if rules.get("_cache_rev") != revision {
        for name in ["_cache", "_wall_cache", "_aim_rows", "_view_rows"] {
            rules.get(name).call("clear", &[]);
        }
        rules.set("_cache_rev", &revision);
    }
    true
}

pub(super) fn value(rules: &mut Obj, id: &StringName, key: &GString) -> Variant {
    if !keep(rules) {
        return base(rules, id, key);
    }
    let cache = rules.get("_cache");
    let row = cache.call(
        "get_or_add",
        &[id.to_variant(), VarDictionary::new().to_variant()],
    );
    let mut row = row.to::<VarDictionary>();
    if let Some(value) = row.get(key) {
        return value;
    }
    let value = base(rules, id, key);
    row.set(key, &value);
    value
}

pub(crate) fn rule(rules: &Obj, id: &StringName, key: &str) -> Variant {
    let mut rules = rules.clone();
    let key = GString::from(key);
    if owns(&rules, VALUE) {
        return rules.call("value_for", &vslice![id, key]);
    }
    value(&mut rules, id, &key)
}

fn number(rules: &Obj, id: &StringName, key: &str) -> f64 {
    crate::game_frame::float(&rule(rules, id, key))
}

fn rows(
    rules: &mut Obj,
    id: &StringName,
    cache: &str,
    build: impl FnOnce(&mut Obj) -> Variant,
) -> Variant {
    if !keep(rules) {
        return build(rules);
    }
    let rows = rules.get(cache);
    let key = id.to_variant();
    if rows.call("has", std::slice::from_ref(&key)).booleanize() {
        return rows.call("get", &[key]);
    }
    let result = build(rules);
    rows.call("set", &[key, result.clone()]);
    result
}

pub(crate) fn wall(rules: &Obj, id: &StringName) -> Variant {
    if owns(rules, WALL) {
        return rules.clone().call("wall_for", &[id.to_variant()]);
    }
    stock_wall(rules, id)
}

pub(super) fn stock_wall(rules: &Obj, id: &StringName) -> Variant {
    let mut rules = rules.clone();
    rows(&mut rules, id, "_wall_cache", |rules| {
        let mut out = VarDictionary::new();
        for key in [
            "reach",
            "margin",
            "stiffness",
            "damping",
            "push",
            "nudge",
            "max",
            "floor_look",
            "lean",
            "spread",
            "lean_rate",
            "cast",
            "impulse",
        ] {
            out.set(key, number(rules, id, &format!("wall_{key}")));
        }
        out.to_variant()
    })
}

fn strafe(rules: &Obj, id: &StringName) -> Variant {
    if owns(rules, STRAFE) {
        return rules.clone().call("strafe_for", &[id.to_variant()]);
    }
    let mut out = VarDictionary::new();
    for key in ["tilt", "yaw", "aimed", "response"] {
        let v = number(rules, id, &format!("strafe_{key}"));
        if v >= 0.0 {
            out.set(key, v);
        }
    }
    out.to_variant()
}

pub(crate) fn aim_row(rules: &Obj, id: &StringName) -> Variant {
    if owns(rules, AIM_ROW) {
        return rules.clone().call("aim_row_for", &[id.to_variant()]);
    }
    stock_aim_row(rules, id)
}

pub(super) fn stock_aim_row(rules: &Obj, id: &StringName) -> Variant {
    let mut rules = rules.clone();
    rows(&mut rules, id, "_aim_rows", |rules| {
        let enabled = rule(rules, id, "enabled").booleanize();
        let stance = |key: &str| if enabled { number(rules, id, key) } else { 1.0 };
        let values = PackedFloat64Array::from([
            i64::from(enabled) as f64,
            number(rules, id, "aim_time").max(0.0),
            stance("move_speed_multiplier"),
            stance("spread_multiplier"),
            number(rules, id, "recoil_multiplier"),
            number(rules, id, "quickscope_fire_min"),
            number(rules, id, "view_scale"),
            i64::from(rule(rules, id, "wall_shot").booleanize()) as f64,
        ]);
        let mut row = VarArray::new();
        row.push(&values.to_variant());
        row.push(&wall(rules, id));
        row.to_variant()
    })
}

pub(crate) fn view_row(rules: &Obj, id: &StringName) -> Variant {
    if owns(rules, VIEW_ROW) {
        return rules.clone().call("view_row_for", &[id.to_variant()]);
    }
    stock_view_row(rules, id)
}

pub(super) fn stock_view_row(rules: &Obj, id: &StringName) -> Variant {
    let mut rules = rules.clone();
    rows(&mut rules, id, "_view_rows", |rules| {
        let values = PackedFloat64Array::from([
            number(rules, id, "aim_time").max(0.0),
            number(rules, id, "sway_multiplier"),
            number(rules, id, "scope_fade_start"),
        ]);
        let mut out = VarArray::new();
        out.push(&values.to_variant());
        out.push(&strafe(rules, id));
        out.to_variant()
    })
}

pub(crate) fn zoom(rules: &Obj, id: &StringName, base: f64) -> f64 {
    if owns(rules, ZOOM) {
        return rules.clone().call("zoom_for", &vslice![id, base]).to();
    }
    let value = number(rules, id, "zoom");
    if value > 0.0 { value } else { base }
}

pub(crate) fn stock(rules: &Obj) -> bool {
    !owns(rules, NUMBERS | VALUE | NOW | WALL | VIEW_ROW)
}

pub(crate) fn stock_wall(view: &Gd<Node3D>) -> bool {
    VIEW.extends(view) && VIEW.own(view) & 2 == 0
}

pub(crate) fn scales(view: &Gd<Node3D>, art: &Obj, rules: Option<&Obj>) -> PackedFloat32Array {
    if !VIEW.extends(view) || VIEW.own(view) & 1 != 0 {
        return view.clone().call("zoom_scales", &[]).to();
    }
    stock_scales(view, art, rules)
}

pub(super) fn stock_scales(
    view: &Gd<Node3D>,
    art: &Obj,
    rules: Option<&Obj>,
) -> PackedFloat32Array {
    let fitted = view.get("_dressed").to::<VarDictionary>();
    if fitted
        .get("zoom")
        .is_some_and(|v| crate::game_frame::float(&v) > 0.0)
    {
        return fitted
            .get("zooms")
            .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
            .map(|levels| {
                levels
                    .iter_shared()
                    .map(|v| crate::game_frame::float(&v) as f32)
                    .collect()
            })
            .unwrap_or_default();
    }
    let mut levels = if let Some(rules) = rules
        && owns(rules, LEVELS)
    {
        rules.clone().call(
            "zoom_levels_for",
            &[art.get("id"), art.get("aim_zoom_levels")],
        )
    } else {
        art.get("aim_zoom_levels")
    }
    .to::<godot::builtin::AnyArray>()
    .iter_shared()
    .map(|v| crate::game_frame::float(&v))
    .collect::<Vec<_>>();
    if let Some(rules) = rules.filter(|rules| !owns(rules, LEVELS)) {
        let id = art.get("id").to::<StringName>();
        for (i, key) in ["zoom_level_1", "zoom_level_2"].iter().enumerate() {
            let degrees = number(rules, &id, key);
            if degrees > 0.0 {
                if levels.len() <= i {
                    levels.resize(i + 1, degrees);
                }
                levels[i] = degrees;
            }
        }
    }
    levels
        .into_iter()
        .filter(|d| *d > 0.0)
        .map(|d| (d / 90.0).clamp(0.01, 1.0) as f32)
        .collect()
}
