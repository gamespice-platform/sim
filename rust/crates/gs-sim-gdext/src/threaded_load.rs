//! Threaded resource loading by name. godot-rust leaves the typed `load_threaded_*` methods out of the
//! web build without threads, but the engine has them there, so every target calls them this way.

use godot::classes::resource_loader::ThreadLoadStatus;
use godot::classes::{Resource, ResourceLoader};
use godot::global::Error;
use godot::prelude::*;

/// `hint` is the expected class, or "" for any.
pub(crate) fn request(loader: &mut Gd<ResourceLoader>, path: &impl ToGodot, hint: &str) -> Error {
    loader
        .call(
            "load_threaded_request",
            &[path.to_variant(), hint.to_variant()],
        )
        .to::<Error>()
}

pub(crate) fn status(loader: &mut Gd<ResourceLoader>, path: &impl ToGodot) -> ThreadLoadStatus {
    loader
        .call("load_threaded_get_status", &[path.to_variant()])
        .to::<ThreadLoadStatus>()
}

pub(crate) fn get(loader: &mut Gd<ResourceLoader>, path: &impl ToGodot) -> Option<Gd<Resource>> {
    loader
        .call("load_threaded_get", &[path.to_variant()])
        .try_to::<Gd<Resource>>()
        .ok()
}
