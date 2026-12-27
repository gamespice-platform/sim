//! The box around a node's drawn meshes, for code that sizes something to a model.

use godot::classes::{MeshInstance3D, Node, Node3D};
use godot::prelude::*;

/// Every drawn mesh under `node`, in the frame `to` gives it.
pub(crate) fn measure(node: &Gd<Node>, to: Transform3D, mut found: Aabb) -> Aabb {
    if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>() {
        let own = mesh.get_aabb();
        if mesh.is_visible() && own.has_volume() {
            let own = to * own;
            found = if found.has_volume() {
                found.merge(own)
            } else {
                own
            };
        }
    }
    for child in node.get_children().iter_shared() {
        if let Ok(child3) = child.clone().try_cast::<Node3D>() {
            found = measure(&child, to * child3.get_transform(), found);
        }
    }
    found
}
