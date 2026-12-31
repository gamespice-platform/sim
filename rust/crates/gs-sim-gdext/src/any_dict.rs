//! Dictionaries from GDScript, typed or not. The binding's `VarDictionary` takes both (rust/vendor/godot-core, patched:
//! upstream refuses a `Dictionary[K, V]`), so what these answer is the script's own dictionary and never a copy: what is
//! written to it lands there, through the engine's setter when it is typed.

use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary, Variant};
use godot::meta::{AsArg, ToGodot};

/// Writes to an [`AnyDictionary`] or [`AnyArray`], which have no `set` or `push` of their own. They land in the script's
/// own container, through the engine's setter when it is typed.
pub(crate) trait AnySet {
    fn set(&self, key: impl AsArg<Variant>, value: impl AsArg<Variant>);
}

pub(crate) trait AnyPush {
    fn push(&self, value: impl AsArg<Variant>);
}

impl AnySet for AnyDictionary {
    fn set(&self, key: impl AsArg<Variant>, value: impl AsArg<Variant>) {
        read(self.clone()).set(key, value);
    }
}

impl AnyPush for AnyArray {
    fn push(&self, value: impl AsArg<Variant>) {
        array(self.clone()).push(value);
    }
}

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

/// An array parameter, typed or not, as the script's own array.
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
