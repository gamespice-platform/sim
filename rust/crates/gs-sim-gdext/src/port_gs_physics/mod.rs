//! `GSPhysicsSurfaceSet.material_of`: the surface recorded on a body, asked once per surface a shot meets.
//!
//! The game hands the function over as `material_fn`; [`told`] knows that callable and reads the node itself, and calls
//! any other callable as before.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::cell::Cell;

use godot::classes::{Node, Script};
use godot::prelude::*;

/// `GSPhysicsSurfaceSet.META_MATERIAL`.
const META: &str = "gs_material";
const FILE: &str = "gs_physics_surface_set.gd";

thread_local! {
    /// The surface set's script once seen, so its path is read once.
    static SCRIPT: Cell<Option<InstanceId>> = const { Cell::new(None) };
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimPhysicsSurface {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPhysicsSurface {
    /// The id recorded on `node`, or empty.
    #[func]
    fn material_of(node: Variant) -> StringName {
        recorded(&node)
    }
}

fn recorded(node: &Variant) -> StringName {
    let Ok(node) = node.try_to::<Gd<Node>>() else {
        return StringName::default();
    };
    if !node.has_meta(META) {
        return StringName::default();
    }
    let meta = node.get_meta(META);
    meta.try_to::<StringName>()
        .unwrap_or_else(|_| StringName::from(&meta.stringify()))
}

/// Whether `ask` is the surface set's own `material_of`.
fn is_ours(ask: &Callable) -> bool {
    let Some(object) = ask.object() else {
        return false;
    };
    if ask.method_name() != Some(StringName::from("material_of")) {
        return false;
    }
    let id = object.instance_id();
    if SCRIPT.get() == Some(id) {
        return true;
    }
    let ours = object
        .try_cast::<Script>()
        .is_ok_and(|s| s.get_path().to_string().rsplit('/').next() == Some(FILE));
    if ours {
        SCRIPT.set(Some(id));
    }
    ours
}

/// What `material_fn` says of `collider`.
pub(crate) fn told(ask: &Callable, collider: &Variant) -> Variant {
    if is_ours(ask) {
        return recorded(collider).to_variant();
    }
    ask.call(std::slice::from_ref(collider))
}
