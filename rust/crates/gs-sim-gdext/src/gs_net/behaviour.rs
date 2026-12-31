//! Native declaration and encoding endpoints for behaviours, including the public compatibility
//! path used when a game overrides the base codec or asks for an individual declaration.
use super::codec_state::GSSimNetBehaviourNode;
use crate::game_frame::obj;
use crate::net_bits::var;
use crate::net_glue::{at, flag, len, whole};
use crate::stock::Stock;
use godot::prelude::*;
use std::collections::HashMap;
type Obj = Gd<Object>;
static READS: Stock = Stock::new(
    "gs_net_behaviour.gd",
    &["_net_read_property", "_native_values", "estimated_bits"],
);
static HOOKS: Stock = Stock::new(
    "gs_net_behaviour.gd",
    &[
        "_net_state_applied",
        "_net_write_property",
        "_native_direct_reads",
        "replicate",
    ],
);
static VAR: Stock = Stock::new("gs_net_var.gd", &["bind_config", "spec", "codec"]);

fn direct(behaviour: &Obj) -> bool {
    READS.extends(behaviour) && READS.own(behaviour) == 0
}

fn spec(behaviour: &mut Obj) -> VarArray {
    let mut names = Array::<StringName>::new();
    let mut rows = VarArray::new();
    let mut slots = HashMap::new();
    let vars = behaviour.get("net_vars");
    for i in 0..len(&vars) {
        let Ok(mut decl) = at(&vars, i).try_to::<Obj>() else {
            continue;
        };
        let property = decl.get("property").to::<StringName>();
        let slot = *slots.entry(property.clone()).or_insert_with(|| {
            names.push(&property);
            names.len() - 1
        });
        let row = if VAR.own(&decl) & 2 != 0 {
            decl.call("spec", &[(slot as i64).to_variant()])
        } else {
            var::spec_row(&decl, slot).to_variant()
        };
        rows.push(&row);
    }
    behaviour.set("_native_props", &names.to_variant());
    let reads = if HOOKS.own(behaviour) & 4 != 0 {
        behaviour.call("_native_direct_reads", &[]).booleanize()
    } else {
        direct(behaviour)
    };
    varray![&names, &rows, len(&vars), reads]
}

fn encode(behaviour: &Obj, index: i64, value: Variant, pads: i64) -> VarArray {
    let vars = behaviour.get("net_vars");
    if index < 0 || index >= len(&vars) || pads <= 0 {
        return VarArray::new();
    }
    let Ok(decl) = at(&vars, index).try_to::<Obj>() else {
        return VarArray::new();
    };
    let shortcuts =
        obj(behaviour, "_net_statics").is_some_and(|s| flag(&s, "native_encode_shortcuts"));
    let cache = behaviour.get("_native_encoded");
    if shortcuts {
        if whole(&decl, "audience") == gs_sim_snapshot::net_core::AUD_OWNER
            && obj(behaviour, "identity").is_some_and(|id| whole(&id, "owner_peer_id") <= 0)
        {
            return VarArray::new();
        }
        let held = cache.call("get", &[index.to_variant()]);
        if !held.is_nil()
            && at(&held, 1) == pads.to_variant()
            && at(&held, 0).get_type() == value.get_type()
            && at(&held, 0) == value
        {
            return at(&held, 2).to();
        }
    }
    let pre = crate::net_core::encode_custom(
        &decl,
        &value,
        pads as usize,
        var::HOOKS.own(&decl) & 1 != 0,
    );
    let mut out = VarArray::new();
    for (bytes, bits) in pre.data.iter().zip(pre.bits) {
        out.push(&PackedByteArray::from(bytes.as_slice()).to_variant());
        out.push(&bits.to_variant());
    }
    cache.call(
        "set",
        &[
            index.to_variant(),
            varray![&value, pads, &out.clone()].to_variant(),
        ],
    );
    out
}

pub(super) fn replicate(behaviour: &Obj, property: StringName, kind: i64) -> Variant {
    let Some(mut factory) = obj(behaviour, "_net_var_type") else {
        return Variant::nil();
    };
    let Ok(mut declaration) = factory.call("new", &[]).try_to::<Obj>() else {
        return Variant::nil();
    };
    declaration.set("property", &property.to_variant());
    declaration.set("type", &kind.to_variant());
    let config = behaviour.get("_config");
    if VAR.own(&declaration) & 1 != 0 {
        declaration.call("bind_config", &[config]);
    } else {
        declaration.set("_config", &config);
    }
    let vars = behaviour.get("net_vars");
    if len(&vars) >= 63 {
        godot_error!("replicate({property}) refused, a behaviour carries at most 63 declarations");
    } else {
        vars.call("append", &[declaration.to_variant()]);
    }
    declaration.to_variant()
}

#[godot_api(secondary)]
impl GSSimNetBehaviourNode {
    #[func(gd_self)]
    fn replicate(this: Gd<Self>, property: StringName, kind: i64) -> Variant {
        replicate(&this.upcast(), property, kind)
    }
    #[func(gd_self)]
    fn replicate_custom(
        this: Gd<Self>,
        property: StringName,
        writer_fn: Callable,
        reader_fn: Callable,
    ) -> Variant {
        let mut behaviour = this.upcast::<Object>();
        let kind = behaviour.get("_custom_kind");
        let value = if HOOKS.own(&behaviour) & 8 != 0 {
            behaviour.call("replicate", &[property.to_variant(), kind])
        } else {
            replicate(&behaviour, property, crate::net_glue::int(&kind))
        };
        let Ok(mut decl) = value.try_to::<Obj>() else {
            return value;
        };
        decl.call("codec", &[writer_fn.to_variant(), reader_fn.to_variant()])
    }
    #[func(gd_self)]
    fn _native_spec(this: Gd<Self>) -> VarArray {
        spec(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _native_encode(this: Gd<Self>, index: i64, value: Variant, pads: i64) -> VarArray {
        encode(&this.upcast(), index, value, pads)
    }
    #[func(gd_self)]
    fn _native_direct_reads(this: Gd<Self>) -> bool {
        direct(&this.upcast())
    }
    #[func(gd_self)]
    fn _native_direct_writes(this: Gd<Self>) -> bool {
        let behaviour = this.upcast::<Object>();
        flag(&behaviour, "batch_writes") && HOOKS.own(&behaviour) & 2 == 0
    }
    #[func(gd_self)]
    fn listens_state_applied(this: Gd<Self>) -> bool {
        let mut behaviour = this.upcast::<Object>();
        if whole(&behaviour, "_listens_state_applied") < 0 {
            let listens = HOOKS.own(&behaviour) & 1 != 0;
            behaviour.set("_listens_state_applied", &i64::from(listens).to_variant());
        }
        whole(&behaviour, "_listens_state_applied") == 1
    }
    #[func(gd_self)]
    fn _overrides(this: Gd<Self>, method_name: StringName) -> bool {
        let behaviour = this.upcast::<Object>();
        let name = method_name.to_string();
        let Some(mut script) = behaviour.get_script() else {
            return true;
        };
        let count = |s: &Gd<godot::classes::Script>| {
            s.clone()
                .get_script_method_list()
                .iter_shared()
                .filter(|row| {
                    row.get("name")
                        .is_some_and(|n| n.stringify().to_string() == name)
                })
                .count()
        };
        let all = count(&script);
        loop {
            if script.get_global_name() == StringName::from("GSNetBehaviour") {
                return all > count(&script);
            }
            if !script.is_class("GDScript") {
                return true;
            }
            let Some(base) = script.get_base_script() else {
                return true;
            };
            script = base;
        }
    }
    #[func(gd_self)]
    fn use_net_work(this: Gd<Self>, work: Variant, file: GString) {
        let mut behaviour = this.upcast::<Object>();
        let mut current = behaviour.get_script();
        let mut direct = false;
        while let Some(mut script) = current {
            if script.get_path().to_string().rsplit('/').next() == Some(file.to_string().as_str()) {
                let own = script.get_script_method_list();
                let all = behaviour.get_script().unwrap().get_script_method_list();
                let count = |list: &Array<VarDictionary>, name: &str| {
                    list.iter_shared()
                        .filter(|row| {
                            row.get("name")
                                .is_some_and(|n| n.stringify().to_string() == name)
                        })
                        .count()
                };
                direct = ["_net_apply_input", "_net_simulate"]
                    .into_iter()
                    .all(|name| count(&own, name) == count(&all, name));
                break;
            }
            current = script.get_base_script();
        }
        behaviour.set("net_work", &if direct { work } else { Variant::nil() });
    }
}
