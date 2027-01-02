//! Effective arena ADS rows. Their source dictionaries and revision are the host's.
use super::rig_hooks::GSSimRigHooks;
use super::view_hooks::GSSimWeaponViewHooks;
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
        "build_key",
        "hands_fov",
    ],
);
static ZEE: Stock = Stock::new(
    "zee_ads_rules.gd",
    &[
        "value_for",
        "aim_row_for",
        "view_row_for",
        "wall_for",
        "strafe_for",
        "set_def_row",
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
        "zoom_for",
    ],
);
fn zee(rules: &Obj) -> bool {
    ZEE.extends(rules)
}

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

fn custom(rules: &Obj, aw: u32, zee_mask: u32) -> bool {
    if zee(rules) {
        ZEE.own(rules) & zee_mask != 0
    } else {
        owns(rules, aw)
    }
}

pub(crate) fn set_row(rules: &Obj, id: &StringName, row: &Variant) {
    if custom(rules, 1 << 21, 32) {
        rules.clone().call("set_def_row", vslice![*id, *row]);
        return;
    }
    stock_set_row(rules, id, row)
}

pub(super) fn stock_set_row(rules: &Obj, id: &StringName, row: &Variant) {
    let key = GString::from(id);
    let zee = zee(rules);
    let mut source = rules
        .get(if zee { "_def_src" } else { "_def_row_from" })
        .to::<VarDictionary>();
    if source.get(&key).is_some_and(|value| {
        if zee {
            godot::global::is_same(&value, row)
        } else {
            value == *row
        }
    }) {
        return;
    }
    let mut clean = VarDictionary::new();
    if let Ok(row) = row.try_to::<VarDictionary>() {
        if zee {
            source.set(&key, &row)
        } else {
            source.set(&key, &row.duplicate_deep())
        }
        let specs = if zee {
            crate::stock::constant(rules, "SPECS")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .unwrap_or_default()
        } else {
            rules.get("_specs").to::<VarDictionary>()
        };
        for (name, value) in row.iter_shared() {
            let Some(spec) = specs
                .get(&name)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let kind = spec.at("default").get_type();
            match kind {
                VariantType::BOOL if value.get_type() == kind => clean.set(&name, &value),
                VariantType::STRING
                    if value.get_type() == kind
                        && Color::from_html(&value.to::<GString>()).is_some() =>
                {
                    clean.set(&name, &value)
                }
                _ if matches!(value.get_type(), VariantType::FLOAT | VariantType::INT)
                    && !matches!(kind, VariantType::BOOL | VariantType::STRING) =>
                {
                    let number = crate::game_frame::float(&value);
                    if number >= spec.at("min").to::<f64>() && number <= spec.at("max").to::<f64>()
                    {
                        clean.set(&name, number)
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
        rows.set(&key, &clean)
    }
    if zee {
        for key in ["_aim_rows", "_view_rows", "_wall_cache"] {
            rules.get(key).call("clear", &[]);
        }
        return;
    }
    let rev = rules.get("revision").to::<i64>() + 1;
    rules.clone().set("revision", &rev.to_variant());
}

fn wall_profile(id: &StringName) -> VarDictionary {
    let Ok(script) = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/fc_weapons/aw_weapon_art.gd",
    ) else {
        return VarDictionary::new();
    };
    let weapons = super::aw_sound::table(&script, "WEAPONS");
    let raw = id.to_string();
    let plain = if weapons.contains_key(id) {
        id.clone()
    } else {
        StringName::from(raw.strip_prefix("aw_").unwrap_or(&raw))
    };
    let Some(row) = weapons.get(&plain).map(|v| crate::any_dict::element(&v)) else {
        return VarDictionary::new();
    };
    let mut out = row
        .get("tier")
        .and_then(|tier| super::aw_sound::table(&script, "WALL_BY_TIER").get(&tier.stringify()))
        .map_or_else(VarDictionary::new, |v| {
            crate::any_dict::element(&v).duplicate_shallow()
        });
    for key in ["wall", "ads"] {
        if let Some(values) = row.get(key) {
            out.extend_dictionary(&crate::any_dict::element(&values), true);
        }
    }
    out
}

fn seed(rules: &Obj, id: &StringName) {
    set_row(rules, id, &wall_profile(id).to_variant());
}

#[godot_api(secondary)]
impl GSSimWeaponViewHooks {
    #[func]
    fn aw_seed_def(rules: Obj, id: StringName) {
        seed(&rules, &id)
    }
    #[func]
    fn aw_hip_muzzle_x(rules: Obj, id: StringName) -> f64 {
        stock_muzzle_x(&rules, &id)
    }
}

/// Where across the screen the hip muzzle is drawn, as an override answers it.
pub(super) fn muzzle_x(rules: &Obj, id: &StringName) -> f64 {
    static MUZZLE: Stock = Stock::new("aw_ads_rules.gd", &["hip_fit_muzzle_x_for"]);
    if MUZZLE.extends(rules) && MUZZLE.own(rules) != 0 {
        let across = rules
            .clone()
            .call("hip_fit_muzzle_x_for", &[id.to_variant()]);
        return crate::game_frame::float(&across);
    }
    stock_muzzle_x(rules, id)
}

/// 0 when the config's row writes its own grip, or the weapon's own row does and the config's writes no muzzle.
fn stock_muzzle_x(rules: &Obj, id: &StringName) -> f64 {
    let name = GString::from(id);
    let writes = |store: &str, key: &str| {
        rules
            .get(store)
            .to::<VarDictionary>()
            .get(&name)
            .is_some_and(|row| crate::any_dict::element(&row).contains_key(key))
    };
    if writes("weapons", "hip_fit_grip_x") {
        return 0.0;
    }
    seed_once(rules, id);
    if !writes("weapons", "hip_fit_muzzle_x") && writes("def_rows", "hip_fit_grip_x") {
        return 0.0;
    }
    number(rules, id, "hip_fit_muzzle_x")
}

/// A weapon no rig has handed its own row yet reads the pack's.
fn seed_once(rules: &Obj, id: &StringName) {
    let given = rules.get("_def_row_from").to::<VarDictionary>();
    if given.contains_key(&GString::from(id)) {
        return;
    }
    static SEED: Stock = Stock::new("aw_ads_rules.gd", &["_seed_def_row"]);
    if SEED.own(rules) != 0 {
        rules.clone().call("_seed_def_row", &[id.to_variant()]);
    } else {
        seed(rules, id);
    }
}

fn base(rules: &mut Obj, id: &StringName, key: &GString) -> Variant {
    let zee = zee(rules);
    if !zee && owns(rules, NOW) {
        return rules.call("_value_now", vslice![*id, *key]);
    }
    let name = GString::from(id);
    if !zee {
        seed_once(rules, id);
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
    let specs = if zee {
        crate::stock::constant(rules, "SPECS")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .unwrap_or_default()
    } else {
        rules.get("_specs").to::<VarDictionary>()
    };
    specs
        .get(key)
        .and_then(|entry| entry.try_to::<VarDictionary>().ok())
        .and_then(|spec| spec.get("default"))
        .unwrap_or_default()
}

fn keep(rules: &mut Obj) -> bool {
    if zee(rules) {
        return true;
    }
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
    if zee(rules) || !keep(rules) {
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

pub(super) fn build_key(rules: &mut Obj, id: &StringName) -> GString {
    if !RULES.extends(rules) || RULES.own(rules) & (1 << 22) != 0 {
        return rules.call("build_key", vslice![*id]).to();
    }
    stock_key(rules, id)
}

fn stock_key(rules: &mut Obj, id: &StringName) -> GString {
    let fov = if RULES.own(rules) & (1 << 23) != 0 {
        rules.call("hands_fov", &[])
    } else {
        let setting = rule(rules, &StringName::default(), "hands_fov");
        let fov = crate::game_frame::float(&setting);
        (if fov >= 1.0 { fov } else { 90.0 }).to_variant()
    };
    let mut text = vec![fov.stringify().to_string()];
    let specs = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/fc_weapons/content/aw_ads_rules.gd",
    )
    .ok()
    .and_then(|class| class.get_script_constant_map().get("SPECS"))
    .map_or_else(VarDictionary::new, |row| crate::any_dict::element(&row));
    for (key, _) in specs.iter_shared() {
        let key = key.stringify();
        text.push(rule(rules, id, &key.to_string()).stringify().to_string());
    }
    GString::from(&text.join(","))
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn ads_build_key(mut rules: Obj, id: StringName) -> GString {
        stock_key(&mut rules, &id)
    }
}

pub(crate) fn rule(rules: &Obj, id: &StringName, key: &str) -> Variant {
    let mut rules = rules.clone();
    let key = GString::from(key);
    if custom(&rules, VALUE, 1) {
        return rules.call("value_for", vslice![*id, key]);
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
    let key = if zee(rules) && cache == "_wall_cache" {
        GString::from(id).to_variant()
    } else {
        id.to_variant()
    };
    if let Some(hit) = rows
        .try_to::<godot::builtin::AnyDictionary>()
        .ok()
        .and_then(|rows| rows.get(&key))
    {
        return hit;
    }
    let result = build(rules);
    rows.call("set", &[key, result.clone()]);
    result
}

pub(crate) fn wall(rules: &Obj, id: &StringName) -> Variant {
    if custom(rules, WALL, 8) {
        return rules.clone().call("wall_for", &[id.to_variant()]);
    }
    stock_wall(rules, id)
}

pub(super) fn stock_wall(rules: &Obj, id: &StringName) -> Variant {
    let mut rules = rules.clone();
    rows(&mut rules, id, "_wall_cache", |rules| {
        let mut out = VarDictionary::new();
        for key in WALL_KEYS {
            out.set(key, number(rules, id, &format!("wall_{key}")));
        }
        if zee(rules) {
            out.set("view_scale", number(rules, id, "view_scale"));
            return out.into_read_only().to_variant();
        }
        out.to_variant()
    })
}

fn strafe(rules: &Obj, id: &StringName) -> Variant {
    if custom(rules, STRAFE, 16) {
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
    if custom(rules, AIM_ROW, 16323) {
        return rules.clone().call("aim_row_for", &[id.to_variant()]);
    }
    stock_aim_row(rules, id)
}

/// What an overriding script answers for one number of a row. `hook` counts in the pack's list; the
/// other family's list holds the same names two places earlier.
fn asked(rules: &Obj, hook: u32, name: &str, id: &StringName) -> Option<Variant> {
    custom(rules, 1 << hook, 1 << (hook - 2)).then(|| {
        let args = [id.to_variant(), 0.0f64.to_variant()];
        // Only the aim time asks for a second number: the art's own.
        rules
            .clone()
            .call(name, &args[..1 + usize::from(hook == 9)])
    })
}
fn asked_number(rules: &Obj, hook: u32, name: &str, id: &StringName) -> Option<f64> {
    asked(rules, hook, name, id).map(|v| crate::game_frame::float(&v))
}
pub(super) fn stock_aim_row(rules: &Obj, id: &StringName) -> Variant {
    let mut rules = rules.clone();
    rows(&mut rules, id, "_aim_rows", |rules| {
        let enabled = asked(rules, 8, "enabled_for", id)
            .unwrap_or_else(|| rule(rules, id, "enabled"))
            .booleanize();
        let wall_shot = asked(rules, 15, "wall_shot_for", id)
            .unwrap_or_else(|| rule(rules, id, "wall_shot"))
            .booleanize();
        let stance = |key: &str| if enabled { number(rules, id, key) } else { 1.0 };
        let values = PackedFloat64Array::from([
            i64::from(enabled) as f64,
            asked_number(rules, 9, "aim_time_for", id)
                .unwrap_or_else(|| number(rules, id, "aim_time").max(0.0)),
            asked_number(rules, 10, "move_speed_for", id)
                .unwrap_or_else(|| stance("move_speed_multiplier")),
            asked_number(rules, 11, "spread_for", id)
                .unwrap_or_else(|| stance("spread_multiplier")),
            asked_number(rules, 12, "recoil_for", id)
                .unwrap_or_else(|| number(rules, id, "recoil_multiplier")),
            asked_number(rules, 14, "quickscope_fire_min_for", id)
                .unwrap_or_else(|| number(rules, id, "quickscope_fire_min")),
            asked_number(rules, 13, "view_scale_for", id)
                .unwrap_or_else(|| number(rules, id, "view_scale")),
            i64::from(wall_shot) as f64,
        ]);
        let mut row = VarArray::new();
        row.push(&values.to_variant());
        row.push(&wall(rules, id));
        row.to_variant()
    })
}

pub(crate) fn view_row(rules: &Obj, id: &StringName) -> Variant {
    if custom(rules, VIEW_ROW, 49349) {
        return rules.clone().call("view_row_for", &[id.to_variant()]);
    }
    stock_view_row(rules, id)
}

pub(super) fn stock_view_row(rules: &Obj, id: &StringName) -> Variant {
    let mut rules = rules.clone();
    rows(&mut rules, id, "_view_rows", |rules| {
        let values = PackedFloat64Array::from([
            asked_number(rules, 9, "aim_time_for", id)
                .unwrap_or_else(|| number(rules, id, "aim_time").max(0.0)),
            asked_number(rules, 16, "sway_for", id)
                .unwrap_or_else(|| number(rules, id, "sway_multiplier")),
            asked_number(rules, 17, "scope_fade_start_for", id)
                .unwrap_or_else(|| number(rules, id, "scope_fade_start")),
        ]);
        let mut out = VarArray::new();
        out.push(&values.to_variant());
        out.push(&strafe(rules, id));
        if zee(rules) {
            out.push(
                &asked(rules, 8, "enabled_for", id).unwrap_or_else(|| rule(rules, id, "enabled")),
            )
        }
        out.to_variant()
    })
}

pub(crate) fn zoom(rules: &Obj, id: &StringName, base: f64) -> f64 {
    if custom(rules, ZOOM, 65536) {
        return rules.clone().call("zoom_for", vslice![*id, base]).to();
    }
    let value = number(rules, id, "zoom");
    if value > 0.0 { value } else { base }
}

pub(crate) fn stock(rules: &Obj) -> bool {
    !owns(rules, NUMBERS | VALUE | NOW | WALL | VIEW_ROW)
}

pub(crate) fn stock_view_wall(view: &Gd<Node3D>) -> bool {
    VIEW.extends(view) && VIEW.own(view) & 2 == 0
}

const WALL_KEYS: [&str; 13] = [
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
];

fn defaults(path: &str) -> VarDictionary {
    let specs = godot::tools::try_load::<godot::classes::Script>(path)
        .ok()
        .and_then(|s| s.get_script_constant_map().get("SPECS"))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let mut row = VarDictionary::new();
    for key in WALL_KEYS {
        let value = specs
            .get(&GString::from(format!("wall_{key}").as_str()))
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .and_then(|spec| spec.get("default"))
            .map_or(0., |v| crate::game_frame::float(&v));
        row.set(key, value);
    }
    row
}

pub(crate) fn default_wall(zee: bool) -> VarDictionary {
    thread_local! {
        static AW:VarDictionary=defaults("res://addons/fc_weapons/content/aw_ads_rules.gd");
        static ZEE_WALL:VarDictionary=defaults("res://addons/zee_weapons/content/zee_ads_rules.gd");
    }
    if zee {
        ZEE_WALL.with(Clone::clone)
    } else {
        AW.with(Clone::clone)
    }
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
