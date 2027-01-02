//! Hide the head and selected box-avatar meshes while preserving shadow and body offsets.
use super::{Body, GSSimRagdollBodies, Mesh, Obj};
use crate::any_dict::AnyPush as _;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::Node;
use godot::prelude::*;
static CUT: Stock = Stock::new(
    "gs_player_first_person_body.gd",
    &["apply", "restore", "_is_head", "_is_shown"],
);

fn named(body: &Body, mesh: &Mesh, names: &PackedStringArray) -> bool {
    let mut at = Some(mesh.clone().upcast::<Node>());
    while let Some(node) = at {
        let name = node.get_name().to_string().to_lowercase();
        if names
            .as_slice()
            .iter()
            .any(|s| !s.is_empty() && name.contains(&s.to_string()))
        {
            return true;
        }
        if node.instance_id() == body.instance_id() {
            break;
        }
        at = node.get_parent();
    }
    false
}

pub(crate) fn restore(cut: &mut Obj) {
    if !CUT.extends(cut) || CUT.own(cut) & 2 != 0 {
        cut.call("restore", &[]);
        return;
    }
    restore_stock(cut);
}

fn restore_stock(cut: &mut Obj) {
    let mut hidden = cut.get("_hidden").to::<AnyArray>();
    let mut was = cut.get("_was").to::<AnyArray>();
    for (i, mesh) in hidden.iter_shared().enumerate() {
        if let Ok(mut mesh) = mesh.try_to::<Mesh>()
            && mesh.is_instance_valid()
        {
            mesh.set("cast_shadow", &was.at(i));
        }
    }
    if let Ok(mut body) = cut.get("_body").try_to::<Body>()
        && body.is_instance_valid()
    {
        let moved = cut.get("_moved").to::<Vector3>();
        let position_now = body.get_position() - body.get_transform().basis * moved;
        body.set_position(position_now);
    }
    hidden.clear();
    was.clear();
    cut.set("_body", &Variant::nil());
    cut.set("_moved", &Vector3::ZERO.to_variant());
}

pub(crate) fn apply(cut: &mut Obj, body: Body) {
    if !CUT.extends(cut) || CUT.own(cut) != 0 {
        cut.call("apply", vslice![body]);
        return;
    }
    apply_stock(cut, body);
}

fn apply_stock(cut: &mut Obj, mut body: Body) {
    if cut.get("_body") == body.to_variant() {
        return;
    }
    restore_stock(cut);
    cut.set("_body", &body.to_variant());
    let mut hidden = cut.get("_hidden").to::<AnyArray>();
    let mut was = cut.get("_was").to::<AnyArray>();
    let shown = cut.get("own_body_shown").booleanize();
    let heads = cut.get("head_names").to::<PackedStringArray>();
    let visible = cut.get("shown_names").to::<PackedStringArray>();
    let meshes = super::visible(&body.clone().upcast());
    for mut mesh in meshes.iter_shared() {
        if shown
            && !named(&body, &mesh, &heads)
            && (visible.is_empty() || named(&body, &mesh, &visible))
        {
            continue;
        }
        hidden.push(&mesh.to_variant());
        was.push(&mesh.get("cast_shadow"));
        mesh.set("cast_shadow", &3i64.to_variant());
    }
    if !shown {
        return;
    }
    let moved = Vector3::new(0., 0., cut.get("back_offset").to());
    cut.set("_moved", &moved.to_variant());
    let position = body.get_position() + body.get_transform().basis * moved;
    body.set_position(position);
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn restore_first(mut cut: Obj) {
        restore_stock(&mut cut);
    }
    #[func]
    fn apply_first(mut cut: Obj, body: Option<Body>) {
        if let Some(body) = body {
            apply_stock(&mut cut, body);
        }
    }
}
