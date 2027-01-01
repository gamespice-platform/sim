//! Dictionaries from GDScript, typed or not. The binding's `VarDictionary` takes both (rust/vendor/godot-core, patched:
//! upstream refuses a `Dictionary[K, V]`), so what these answer is the script's own dictionary and never a copy: what is
//! written to it lands there, through the engine's setter when it is typed.

use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary, Variant};
use godot::meta::error::ConvertError;
use godot::meta::shape::GodotShape;
use godot::meta::{AsArg, FromGodot, GodotConvert, GodotImmutable, ToGodot};

/// A `#[func]` parameter whose type `#[opt]` refuses a default for: a dictionary, a Variant or an object. The script sees
/// the plain type.
#[derive(Clone, Debug)]
pub(crate) struct Opt<T>(pub(crate) T);

impl<T: GodotConvert> GodotConvert for Opt<T> {
    type Via = T::Via;

    fn godot_shape() -> GodotShape {
        T::godot_shape()
    }
}

impl<T: ToGodot> ToGodot for Opt<T> {
    /// `ByValue`, which the binding does not export.
    type Pass = <i64 as ToGodot>::Pass;

    fn to_godot(&self) -> Self::Via {
        self.0.to_godot_owned()
    }

    fn to_variant(&self) -> Variant {
        self.0.to_variant()
    }
}

impl<T: FromGodot> FromGodot for Opt<T> {
    fn try_from_godot(via: Self::Via) -> Result<Self, ConvertError> {
        T::try_from_godot(via).map(Self)
    }

    fn try_from_variant(variant: &Variant) -> Result<Self, ConvertError> {
        T::try_from_variant(variant).map(Self)
    }
}

// SAFETY: `#[func]` evaluates the default anew in every call that leaves the argument out, on the calling thread, so no
// two calls ever share one.
unsafe impl<T: GodotConvert> GodotImmutable for Opt<T> {}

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
