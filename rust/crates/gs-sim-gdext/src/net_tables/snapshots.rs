//! The public snapshot object carries full entity dictionaries and an explicit despawn list.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::RefCounted;
use godot::prelude::*;
type Obj = Gd<Object>;
fn entities(snapshot: &Obj) -> VarDictionary {
    snapshot.get("entities").to()
}
fn same(old: &Variant, new: &Variant) -> bool {
    old.get_type() == new.get_type() && old == new
}
fn changed(old: &VarDictionary, new: &VarDictionary) -> VarDictionary {
    let mut delta = VarDictionary::new();
    for (id, value) in new.iter_shared() {
        let values = value.to::<VarDictionary>();
        let Some(before) = old.get(&id) else {
            delta.set(&id, &values.duplicate_shallow());
            continue;
        };
        let before = before.to::<VarDictionary>();
        let mut row = VarDictionary::new();
        for (key, value) in values.iter_shared() {
            if before.get(&key).is_none_or(|old| !same(&old, &value)) {
                row.set(&key, &value)
            }
        }
        if !row.is_empty() {
            delta.set(&id, &row)
        }
    }
    delta
}
fn copy(source: &Obj, tick: i64) -> Option<Obj> {
    let result = source
        .get_script()?
        .call("new", vslice![tick])
        .try_to::<Obj>()
        .ok()?;
    let mut values = entities(&result);
    for (id, value) in entities(source).iter_shared() {
        values.set(&id, &value.to::<VarDictionary>().duplicate_shallow())
    }
    Some(result)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimNetSnapshot {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimNetSnapshot {
    #[func(gd_self)]
    fn is_full_state(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("baseline_tick").to::<i64>() == 0
    }
    #[func(gd_self)]
    fn has(this: Gd<Self>, net_id: i64) -> bool {
        entities(&this.upcast()).contains_key(net_id)
    }
    #[func(gd_self)]
    fn values_for(this: Gd<Self>, net_id: i64) -> VarDictionary {
        entities(&this.upcast())
            .get(net_id)
            .map(|v| v.to())
            .unwrap_or_default()
    }
    #[func(gd_self)]
    fn set_values(this: Gd<Self>, net_id: i64, values: VarDictionary) {
        entities(&this.upcast()).set(net_id, &values)
    }
    #[func(gd_self)]
    fn entity_count(this: Gd<Self>) -> i64 {
        entities(&this.upcast()).len() as i64
    }
    #[func(gd_self)]
    fn net_ids(this: Gd<Self>) -> PackedInt64Array {
        let mut ids = entities(&this.upcast())
            .keys_array()
            .iter_shared()
            .map(|id| id.to::<i64>())
            .collect::<Vec<_>>();
        ids.sort_unstable();
        PackedInt64Array::from(ids.as_slice())
    }
    #[func(gd_self)]
    fn delta_to(this: Gd<Self>, newer: Obj) -> VarDictionary {
        changed(&entities(&this.upcast()), &entities(&newer))
    }
    #[func(gd_self)]
    fn apply_delta(this: Gd<Self>, delta: VarDictionary, new_tick: i64) -> Option<Obj> {
        let source = this.upcast::<Object>();
        let mut result = copy(&source, new_tick)?;
        result.set("baseline_tick", &source.get("tick"));
        let mut values = entities(&result);
        for (id, row) in delta.iter_shared() {
            let mut entity = values
                .get(&id)
                .map(|v| v.to::<VarDictionary>())
                .unwrap_or_default();
            for (key, value) in row.to::<VarDictionary>().iter_shared() {
                entity.set(&key, &value)
            }
            values.set(&id, &entity)
        }
        Some(result)
    }
    #[func]
    fn _same(a: Variant, b: Variant) -> bool {
        same(&a, &b)
    }
    #[func(gd_self)]
    fn duplicate_deep(this: Gd<Self>) -> Option<Obj> {
        let source = this.upcast::<Object>();
        let mut result = copy(&source, source.get("tick").to())?;
        for key in ["received_at_ms", "baseline_tick", "despawned"] {
            result.set(key, &source.get(key))
        }
        let mut spawned = result.get("spawned").to::<Array<VarDictionary>>();
        for row in source
            .get("spawned")
            .to::<Array<VarDictionary>>()
            .iter_shared()
        {
            spawned.push(&row.duplicate_shallow())
        }
        Some(result)
    }
}
