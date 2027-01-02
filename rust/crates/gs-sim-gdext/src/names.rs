//! Cached property and method names for a module that drives a script node: build once, borrow every frame.

/// `names!(Keys { doc, lightning, upper = "Upper" })`: a struct of `StringName`s, each its field's name or the text given.
macro_rules! names {
    ($name:ident { $($field:ident $(= $text:literal)?),* $(,)? }) => {
        pub(crate) struct $name {
            $(pub(crate) $field: godot::prelude::StringName,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self {
                    $($field: godot::prelude::StringName::from($crate::names::text!($field $($text)?)),)*
                }
            }
        }
    };
}

macro_rules! text {
    ($field:ident) => {
        stringify!($field)
    };
    ($field:ident $text:literal) => {
        $text
    };
}

pub(crate) use {names, text};

use godot::prelude::*;

/// A property of the type the script declares it as; the default when it is not.
pub(crate) fn read<T: FromGodot + Default>(of: &Gd<impl Inherits<Object>>, name: &StringName) -> T {
    of.upcast_ref()
        .get(name)
        .try_to_relaxed()
        .unwrap_or_default()
}

/// An array property, typed or not; empty when it is none.
pub(crate) fn read_array(of: &Gd<impl Inherits<Object>>, name: &StringName) -> AnyArray {
    of.upcast_ref()
        .get(name)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

/// A dictionary property, typed or not; empty when it is none.
pub(crate) fn read_dict(of: &Gd<impl Inherits<Object>>, name: &StringName) -> AnyDictionary {
    of.upcast_ref()
        .get(name)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}

/// A property that holds an object, or `None` when it is null or freed.
pub(crate) fn held<T: GodotClass + Inherits<Object>>(
    of: &Gd<impl Inherits<Object>>,
    name: &StringName,
) -> Option<Gd<T>> {
    of.upcast_ref()
        .get(name)
        .try_to::<Option<Gd<T>>>()
        .ok()
        .flatten()
}

/// Writes a property.
pub(crate) fn write(of: &mut Gd<impl Inherits<Object>>, name: &StringName, value: impl ToGodot) {
    of.upcast_mut().set(name, &value.to_variant());
}

/// A property that holds an object; `None` for null and for one that was freed.
pub(crate) fn alive<T: GodotClass + Inherits<Object>>(
    of: &Gd<impl Inherits<Object>>,
    name: &StringName,
) -> Option<Gd<T>> {
    let object = of
        .upcast_ref()
        .get(name)
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()?;
    object.try_cast::<T>().ok()
}
