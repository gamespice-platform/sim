//! Game and shell settings reads for the input and presentation paths.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{float, obj};
use crate::net_glue::{flag, int, whole};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{INode, Node, Time};
use godot::prelude::*;
type Obj = Gd<Object>;
static STORE: Stock = Stock::new(
    "gs_settings_manager.gd",
    &[
        "get_value",
        "get_bool",
        "get_string",
        "get_float",
        "get_int",
        "_default_of",
        "_clamped_value",
    ],
);
static SCHEMA: Stock = Stock::new("gs_settings_schema.gd", &["find", "_ensure_index"]);
fn definition(manager: &Obj, key: &StringName) -> Option<Obj> {
    let mut schema = obj(manager, "schema")?;
    if !SCHEMA.extends(&schema) || SCHEMA.own(&schema) != 0 {
        return schema.call("find", vslice![*key]).try_to().ok();
    }
    let mut index = schema.get("_by_key").to::<VarDictionary>();
    let defs = schema.get("defs").to::<AnyArray>();
    if index.len() != defs.len() {
        index.clear();
        for raw in defs.iter_shared() {
            if let Ok(def) = raw.try_to::<Obj>() {
                index.set(&def.get("key"), &raw);
            }
        }
    }
    index.get(key)?.try_to().ok()
}
fn current(manager: &mut Obj, key: &StringName) -> Variant {
    let values = manager.get("_values").to::<VarDictionary>();
    let clamps = manager.get("_clamps").to::<VarDictionary>();
    if let Some(bound) = clamps.get(key) {
        let own = values.get(key).unwrap_or_default();
        if STORE.own(manager) & 64 != 0 {
            return manager.call("_clamped_value", vslice![*key, own]);
        }
        let Some(def) = definition(manager, key) else {
            return own;
        };
        if bound.is_nil() {
            return own;
        }
        return match whole(&def, "kind") {
            1 => int(&own).min(int(&bound)).to_variant(),
            2 => float(&own).min(float(&bound)).to_variant(),
            _ => bound,
        };
    }
    if let Some(value) = values.get(key) {
        return value;
    }
    if STORE.own(manager) & 32 != 0 {
        return manager.call("_default_of", vslice![*key]);
    }
    definition(manager, key).map_or_else(Variant::nil, |def| def.get("default_value"))
}
pub(crate) fn value(manager: &Obj, key: &StringName) -> Variant {
    let mut manager = manager.clone();
    if !STORE.extends(&manager) || STORE.own(&manager) & 1 != 0 {
        return manager.call("get_value", vslice![*key]);
    }
    current(&mut manager, key)
}

pub(crate) fn read(manager: &Obj, key: &StringName, fallback: Variant, method: &str) -> Variant {
    let bit = match method {
        "get_bool" => 2,
        "get_string" => 4,
        "get_float" => 8,
        "get_int" => 16,
        _ => 1,
    };
    if !STORE.extends(manager) || STORE.own(manager) & bit != 0 {
        return manager.clone().call(method, vslice![*key, fallback]);
    }
    let v = value(manager, key);
    if v.is_nil() {
        return fallback;
    }
    match method {
        "get_bool" => v.booleanize().to_variant(),
        "get_string" => v.stringify().to_variant(),
        "get_float" => float(&v).to_variant(),
        "get_int" => int(&v).to_variant(),
        _ => v,
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimSettingsNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimSettingsNode {
    fn process(&mut self, _delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if flag(&host, "_dirty")
            && flag(&host, "persist")
            && Time::singleton().get_ticks_msec() as i64 - whole(&host, "_dirty_since_ms")
                >= whole(&host, "write_delay_ms")
        {
            host.call("flush", &[]);
        }
    }
}
#[godot_api]
impl GSSimSettingsNode {
    #[func(gd_self)]
    fn get_value(this: Gd<Self>, key: StringName) -> Variant {
        current(&mut this.upcast(), &key)
    }
    #[func(gd_self)]
    fn get_bool(this: Gd<Self>, key: StringName, #[opt(default = false)] fallback: bool) -> bool {
        let v = value(&this.clone().upcast(), &key);
        if v.is_nil() { fallback } else { v.booleanize() }
    }
    #[func(gd_self)]
    fn get_int(this: Gd<Self>, key: StringName, #[opt(default = 0)] fallback: i64) -> i64 {
        let v = value(&this.clone().upcast(), &key);
        if v.is_nil() { fallback } else { int(&v) }
    }
    #[func(gd_self)]
    fn get_float(this: Gd<Self>, key: StringName, #[opt(default = 0.0)] fallback: f64) -> f64 {
        let v = value(&this.clone().upcast(), &key);
        if v.is_nil() { fallback } else { float(&v) }
    }
    #[func(gd_self)]
    fn get_string(
        this: Gd<Self>,
        key: StringName,
        #[opt(default=&GString::default())] fallback: GString,
    ) -> GString {
        let v = value(&this.clone().upcast(), &key);
        if v.is_nil() { fallback } else { v.stringify() }
    }
}
