//! fc-weapons chores: attachment packs, shared flashes and pose key rows.

use godot::classes::{Node3D, Object};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponArt {}

#[godot_api]
impl GSSimWeaponArt {
    /// The first non-empty entry the pack sources (`name -> Callable(id)`) give for `id`.
    #[func]
    fn attachment(sources: VarDictionary, id: StringName) -> VarDictionary {
        crate::calls::hit("GSSimWeaponArt.attachment");
        let id = id.to_variant();
        sources
            .values_array()
            .iter_shared()
            .filter_map(|source| source.try_to::<Callable>().ok())
            .filter(|source| source.is_valid())
            .filter_map(|source| {
                source
                    .call(std::slice::from_ref(&id))
                    .try_to::<VarDictionary>()
                    .ok()
            })
            .find(|entry| !entry.is_empty())
            .unwrap_or_default()
    }

    /// Whether every live flash of `rings` (`size -> [Node3D]`) has finished building.
    #[func]
    fn flashes_ready(rings: VarDictionary) -> bool {
        crate::calls::hit("GSSimWeaponArt.flashes_ready");
        rings
            .values_array()
            .iter_shared()
            .filter_map(|ring| ring.try_to::<VarArray>().ok())
            .all(|ring| {
                ring.iter_shared()
                    // A freed flash fails the conversion and counts as nothing to wait for.
                    .filter_map(|flash| flash.try_to::<Gd<Node3D>>().ok())
                    .all(|flash| flash.upcast::<Object>().call("is_ready", &[]).booleanize())
            })
    }

    /// `[time, position, degrees]` keys as the motion kernels take them: seven floats a key.
    #[func]
    fn key_rows(keys: VarArray) -> PackedFloat64Array {
        crate::calls::hit("GSSimWeaponArt.key_rows");
        let rows: Vec<f64> = keys
            .iter_shared()
            .flat_map(|key| {
                let key = key.try_to::<VarArray>().unwrap_or_default();
                let time = key
                    .get(0)
                    .and_then(|v| v.try_to::<f64>().ok())
                    .unwrap_or(0.0);
                let vector = |i: usize| {
                    key.get(i)
                        .and_then(|v| v.try_to::<Vector3>().ok())
                        .unwrap_or(Vector3::ZERO)
                };
                let (p, r) = (vector(1), vector(2));
                [
                    time, p.x as f64, p.y as f64, p.z as f64, r.x as f64, r.y as f64, r.z as f64,
                ]
            })
            .collect();
        PackedFloat64Array::from(rows.as_slice())
    }
}
