//! The parts of the stats scripts that walk a list: schema checks, values, the
//! tracker's settle-all, the reporter's session cap and the file store's copy.
use super::tracker::{merge, reindex, settle, valid};
use crate::{any_dict::element, stock::Stock};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;
static VALUES: Stock = Stock::new("gs_stats_values.gd", &["to_dictionary"]);

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimStatRules;

fn defs(stats: &AnyArray) -> impl Iterator<Item = Obj> + '_ {
    stats.iter_shared().filter_map(|v| v.try_to::<Obj>().ok())
}

fn first(stats: &AnyArray, id: &Variant) -> Option<Obj> {
    defs(stats).find(|def| def.get("id") == *id)
}

fn axes(def: &Obj) -> PackedStringArray {
    def.get("breakdowns").try_to().unwrap_or_default()
}

#[godot_api]
impl GSSimStatRules {
    /// Whether every breakdown is an axis name, once.
    #[func]
    fn axes_ok(breakdowns: PackedStringArray) -> bool {
        crate::calls::hit("GSSimStatRules.axes_ok");
        let names = breakdowns.as_slice();
        names
            .iter()
            .enumerate()
            .all(|(at, name)| valid(&name.to_string()) && !names[..at].contains(name))
    }

    #[func]
    fn first_def(stats: AnyArray, id: StringName) -> Variant {
        crate::calls::hit("GSSimStatRules.first_def");
        first(&stats, &id.to_variant()).map_or_else(Variant::nil, |def| def.to_variant())
    }

    #[func]
    fn published(stats: AnyArray) -> VarArray {
        crate::calls::hit("GSSimStatRules.published");
        defs(&stats)
            .filter(|def| def.get("publish").booleanize())
            .map(|def| def.to_variant())
            .collect()
    }

    #[func]
    fn reindex(mut schema: Obj) {
        crate::calls::hit("GSSimStatRules.reindex");
        reindex(&mut schema);
    }

    /// Why a derived stat is refused, as [message, detail]; empty when it is sound.
    #[func]
    fn derived_refusal(
        stats: AnyArray,
        def: Obj,
        seen: AnyDictionary,
        per_minute: i64,
        duration: i64,
    ) -> PackedStringArray {
        crate::calls::hit("GSSimStatRules.derived_refusal");
        let id = def.get("id").stringify();
        let refusal = |message: &str, part: &str| {
            PackedStringArray::from(&[
                GString::from(message),
                GString::from(format!("{id}: {part}").as_str()),
            ])
        };
        let Some(derived) = def.get("derived").try_to::<Obj>().ok() else {
            return PackedStringArray::new();
        };
        let inputs = [derived.get("num"), derived.get("den")];
        for input in &inputs {
            let name = input.stringify().to_string();
            if !seen.contains_key(input) {
                return refusal("A derived stat reads an undeclared stat.", &name);
            }
            if first(&stats, input).is_some_and(|d| !d.get("derived").is_nil()) {
                return refusal("A derived stat cannot read another derived stat.", &name);
            }
        }
        let (Some(a), Some(b)) = (first(&stats, &inputs[0]), first(&stats, &inputs[1])) else {
            return PackedStringArray::new();
        };
        let (left, right) = (axes(&a), axes(&b));
        for axis in axes(&def).as_slice() {
            if !left.as_slice().contains(axis) || !right.as_slice().contains(axis) {
                return refusal(
                    "A derived stat breaks down only by axes both inputs do.",
                    &axis.to_string(),
                );
            }
        }
        if derived.get("op").to::<i64>() == per_minute
            && b.get("value_type").to::<i64>() != duration
        {
            return refusal(
                "per_minute divides by a DURATION stat.",
                &b.get("id").stringify().to_string(),
            );
        }
        PackedStringArray::new()
    }

    /// `GSStatsValues.record` after its finite check: the total and each breakdown cell.
    #[func]
    fn record_values(values: Obj, def: Obj, reading: f64, dims: AnyDictionary) -> f64 {
        crate::calls::hit("GSSimStatRules.record_values");
        let id = def.get("id");
        let next = merge(&values, &id, "values", &def, reading);
        let id = id.stringify();
        for (axis, value) in crate::any_dict::read(dims).iter_shared() {
            let key = format!("{id}|{}:{}", axis.stringify(), value.stringify());
            let key = GString::from(key.as_str()).to_variant();
            merge(&values, &key, "cells", &def, reading);
        }
        next
    }

    #[func]
    fn settle_all(mut tracker: Obj) {
        crate::calls::hit("GSSimStatRules.settle_all");
        let players = tracker.get("_players").to::<VarDictionary>();
        for id in players.keys_array().iter_shared() {
            settle(&mut tracker, &id.to::<StringName>());
        }
    }

    /// Drops the oldest entries past `most`.
    #[func]
    fn trim_oldest(mut held: VarDictionary, most: i64) {
        crate::calls::hit("GSSimStatRules.trim_oldest");
        let extra = (held.len() as i64 - most).max(0) as usize;
        for key in held.keys_array().iter_shared().take(extra) {
            held.remove(&key);
        }
    }

    /// The file store's rows as plain data, sharing nothing with the live values.
    #[func]
    fn snapshot(rows: AnyDictionary) -> VarDictionary {
        crate::calls::hit("GSSimStatRules.snapshot");
        let mut out = VarDictionary::new();
        for (id, row) in crate::any_dict::read(rows).iter_shared() {
            let row = element(&row);
            let Some(mut values) = row.get("values").and_then(|v| v.try_to::<Obj>().ok()) else {
                continue;
            };
            let totals = if !VALUES.extends(&values) || VALUES.own(&values) != 0 {
                values.call("to_dictionary", &[]).to::<VarDictionary>()
            } else {
                let mut plain = VarDictionary::new();
                for (stat, value) in values.get("values").to::<VarDictionary>().iter_shared() {
                    plain.set(&stat.stringify(), value.to::<f64>());
                }
                plain
            };
            let mut copy = VarDictionary::new();
            copy.set("name", &row.get("name").unwrap_or_default());
            copy.set("values", &totals);
            let cells = values.get("cells").to::<VarDictionary>();
            copy.set("cells", &cells.duplicate_shallow());
            out.set(&id.stringify(), &copy);
        }
        out
    }
}
