//! The number a weapon slot's fitting has on the wire: `GSWeaponAttachments.code_bits` and `encode` of the slot's
//! catalogue definition, from the layouts gs-weapon keeps per definition, with no script call.

use crate::any_dict;
use crate::roster_tick::field;
use godot::builtin::{AnyArray, VarArray};
use godot::prelude::*;

/// `GSWeaponNetSync.FITTED_BITS`.
const WIRE_BITS: i64 = 32;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read here, made once.
        pub(crate) struct FittingNames { $($n: StringName),* }
        impl FittingNames {
            pub(crate) fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! { catalogue, _indexed, _by_id, _layouts, _fitted, attachments, fitting, def, id, slot, mounts, tags }

/// The code of `held` in `arsenal`, or `None` where gs-weapon has not built that definition's layout (or its catalogue's
/// index) yet: its script does on being asked.
pub(crate) fn code(k: &FittingNames, arsenal: &Gd<Object>, held: &Gd<Object>) -> Option<i64> {
    let catalogue: Gd<Object> = field(arsenal, &k.catalogue)?;
    let attachments: Gd<Object> = field(arsenal, &k.attachments)?;
    let fitting: Gd<Object> = field(held, &k.fitting)?;
    if !field::<bool>(&catalogue, &k._indexed)? {
        return None;
    }
    let id = field::<Gd<Object>>(held, &k.def)?.get(&k.id);
    let Some(base) = any_dict::element(&catalogue.get(&k._by_id)).get(&id) else {
        return Some(0);
    };
    let base: Gd<Object> = base.try_to().ok()?;
    let mut key = VarArray::new();
    for part in [&k.id, &k.slot, &k.mounts, &k.tags] {
        key.push(&base.get(part));
    }
    let layout = any_dict::element(&attachments.get(&k._layouts)).get(&key)?;
    let layout: VarArray = layout.try_to().ok()?;
    let mounts: AnyArray = layout.get(0)?.try_to().ok()?;
    let lists: AnyArray = layout.get(1)?.try_to().ok()?;
    let bits: PackedInt32Array = layout.get(2)?.try_to().ok()?;
    let on = any_dict::element(&fitting.get(&k._fitted));
    let mut chosen = Vec::with_capacity(bits.len());
    for (mount, list) in mounts.iter_shared().zip(lists.iter_shared()) {
        let list: AnyArray = list.try_to().ok()?;
        let at = on
            .get(&mount)
            .and_then(|want| list.iter_shared().position(|have| have == want));
        chosen.push(at.map_or(0, |i| i as i64 + 1));
    }
    Some(packed(&chosen, bits.as_slice()))
}

/// The cached layout is optional. On a first pull the native catalogue builds
/// the layout and returns the same wire code as the subsequent cached reads.
pub(crate) fn resolve(
    k: &FittingNames,
    arsenal: &Gd<Object>,
    held: &Gd<Object>,
    hook: &Callable,
) -> i64 {
    if let Some(code) = code(k, arsenal, held) {
        return code;
    }
    if !hook.is_null() {
        return hook
            .call(&[arsenal.to_variant(), held.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    crate::gs_weapon::net_pull::fitting_code(arsenal).unwrap_or_default()
}

/// `chosen` in as many bits each, the first lowest; 0 where they do not all fit the wire.
fn packed(chosen: &[i64], bits: &[i32]) -> i64 {
    if bits.iter().map(|b| i64::from(*b)).sum::<i64>() > WIRE_BITS {
        return 0;
    }
    let mut shift = 0;
    let mut code = 0;
    for (index, width) in chosen.iter().zip(bits) {
        code |= index << shift;
        shift += width;
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_pack_low_mount_first_and_only_where_they_fit() {
        assert_eq!(packed(&[], &[]), 0);
        assert_eq!(packed(&[3, 0, 1], &[2, 3, 1]), 0b10_0011);
        assert_eq!(packed(&[1, 1], &[31, 1]), 1 | 1 << 31);
        assert_eq!(packed(&[1, 1], &[31, 2]), 0);
    }
}
