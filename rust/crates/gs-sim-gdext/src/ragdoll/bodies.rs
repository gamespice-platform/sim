//! Native entry points shared by the body's break effects and the ragdoll yard.
mod build;
pub(super) mod drive;
pub(super) mod hooks;
mod joints;
pub(crate) mod live;
mod part;
mod push;
pub(crate) mod scan;
mod shape;
pub(super) mod skeleton;
use crate::stock::Stock;
use godot::classes::{MeshInstance3D, Node, Node3D};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted,init)]
pub struct GSSimRagdollBodies {}

#[godot_api]
impl GSSimRagdollBodies {}

pub(crate) fn drop_weapon(yard: &mut Gd<Object>, model: &Gd<Object>, velocity: Vector3) {
    static YARD: Stock = Stock::new("gs_player_ragdolls.gd", &["drop_prop"]);
    if YARD.extends(yard)
        && YARD.own(yard) == 0
        && let Ok(native) = yard.get("_body_native").try_to::<Gd<GSSimRagdollBodies>>()
        && let Ok(parent) = yard.clone().try_cast::<Node3D>()
        && let Ok(model) = model.clone().try_cast::<Node3D>()
    {
        GSSimRagdollBodies::drop_prop(native, parent, Some(model), velocity);
    } else {
        yard.call("drop_prop", vslice![*model, velocity]);
    }
}

pub(super) fn meshes(root: &Gd<Node>, hidden: bool) -> Array<Gd<MeshInstance3D>> {
    static WORN: Stock = Stock::new("gs_humanoid_worn.gd", &[]);
    fn visit(node: &Gd<Node>, out: &mut Array<Gd<MeshInstance3D>>, root: bool, hidden: bool) {
        if WORN.extends(&node.clone().upcast::<Object>()) {
            return;
        }
        if !root
            && let Ok(spatial) = node.clone().try_cast::<Node3D>()
            && (spatial.get("top_level").booleanize()
                || (!spatial.is_visible() && !hidden && !node.has_meta("gs_worn_over")))
        {
            return;
        }
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
            && mesh.get_mesh().is_some()
            && mesh.get("cast_shadow").to::<i64>() != 3
        {
            out.push(&mesh);
        }
        for child in node.get_children().iter_shared() {
            visit(&child, out, false, hidden);
        }
    }
    let mut out = Array::new();
    visit(root, &mut out, true, hidden);
    out
}
