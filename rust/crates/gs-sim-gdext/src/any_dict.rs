//! Dictionaries from GDScript, typed or not. A `VarDictionary` parameter refuses a `Dictionary[K, V]` by aborting the
//! process, and `try_to::<VarDictionary>` answers it as if it were not there, so both take an [`AnyDictionary`] and
//! come here. An untyped one is used as it is; only a typed one is copied.

use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary, Variant};
use godot::meta::ToGodot;

/// [param d] as the untyped dictionary the readers take.
pub(crate) fn read(d: AnyDictionary) -> VarDictionary {
    d.try_cast_var_dictionary()
        .unwrap_or_else(|typed| copy(&typed))
}

/// An array element or a script's answer as [`read`] takes it; empty when it is no dictionary.
pub(crate) fn element(v: &Variant) -> VarDictionary {
    v.try_to::<AnyDictionary>().map(read).unwrap_or_default()
}

/// [param f] on [param d], what it writes and erases landing in [param d].
pub(crate) fn edit<R>(d: AnyDictionary, f: impl FnOnce(&mut VarDictionary) -> R) -> R {
    let mut typed = match d.try_cast_var_dictionary() {
        Ok(mut plain) => return f(&mut plain),
        Err(typed) => typed,
    };
    let mut plain = copy(&typed);
    let out = f(&mut plain);
    // Refilled, so keys [param f] erased go and the order is the one it left. `AnyDictionary` has no `set`; the
    // engine's own, on the Variant, writes to the same dictionary.
    typed.clear();
    let target = typed.to_variant();
    for (key, value) in plain.iter_shared() {
        target.call("set", &[key, value]);
    }
    out
}

fn copy(d: &AnyDictionary) -> VarDictionary {
    let mut out = VarDictionary::new();
    for (key, value) in d.iter_shared() {
        out.set(&key, &value);
    }
    out
}

/// An array parameter, typed or not: `VarArray` refuses a typed one. A typed one is copied, its elements shared.
pub(crate) fn array(a: AnyArray) -> VarArray {
    a.try_cast_var_array()
        .unwrap_or_else(|typed| typed.iter_shared().collect())
}

/// An empty array of no element type: `AnyArray` has no `Default`.
pub(crate) fn no_array() -> AnyArray {
    VarArray::new().upcast_any_array()
}

/// An empty dictionary of no key or value type: `AnyDictionary` has no `Default`.
pub(crate) fn no_dict() -> AnyDictionary {
    VarDictionary::new().upcast_any_dictionary()
}
