//! The scene tree's root window as an `Option` on every build: the desktop API declares it
//! nullable, the web build's generated one does not.

use godot::classes::{SceneTree, Window};
use godot::obj::Gd;

#[allow(clippy::useless_conversion, dead_code)]
pub(crate) fn of(tree: &Gd<SceneTree>) -> Option<Gd<Window>> {
    Option::<Gd<Window>>::from(tree.get_root())
}
