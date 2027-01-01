use super::{Obj, View};
use godot::classes::Script;
use godot::prelude::*;
use godot::tools::try_load;

thread_local! {
    static MOUNTS:VarDictionary=try_load::<Script>("res://addons/zz_modern_weapons/zz_weapon_pack.gd").ok()
        .and_then(|s|s.get_script_constant_map().get("MOUNTS")).and_then(|v|v.try_to().ok()).unwrap_or_default();
}

fn sockets(id: &StringName) -> VarDictionary {
    try_load::<Script>("res://addons/zz_modern_weapons/zz_weapon_art.gd")
        .ok()
        .and_then(|script| script.get("_sockets").try_to::<VarDictionary>().ok())
        .and_then(|rows| rows.get(id))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(in crate::zz_modern) fn models(
    mut model: View,
    id: &StringName,
    catalogue: Option<Obj>,
    fit: Option<Obj>,
) -> i64 {
    let points = sockets(id);
    let mounts = MOUNTS
        .with(|table| table.get(id))
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    let inverse = model.get_transform().affine_inverse();
    for mount in mounts.iter_shared() {
        let key = mount.stringify();
        let Some(point) = points.get(&key).and_then(|v| v.try_to::<Vector3>().ok()) else {
            continue;
        };
        let name = format!("socket_{key}");
        if model.has_node(&NodePath::from(name.as_str())) {
            continue;
        }
        let mut socket = Node3D::new_alloc();
        socket.set_name(&name);
        socket.set_position(inverse * point);
        model.add_child(&socket);
    }
    crate::gs_weapon::aw_dress::models::dress(&model.clone().upcast(), catalogue, fit)
}

fn marker(model: &View, mount: &str, name: &str) -> Option<(Vector3, View)> {
    let socket = model.get_node_or_null(&NodePath::from(format!("socket_{mount}").as_str()))?;
    for child in socket.get_children().iter_shared() {
        if child.is_queued_for_deletion() {
            continue;
        }
        let Some(mark) = child
            .get_node_or_null(&NodePath::from(name))
            .and_then(|n| n.try_cast::<Node3D>().ok())
        else {
            continue;
        };
        let mut at = Transform3D::IDENTITY;
        let mut object = Some(mark.clone().upcast::<Node>());
        while let Some(node) = object.filter(|n| n.instance_id() != model.instance_id()) {
            object = node.get_parent();
            if let Ok(part) = node.try_cast::<Node3D>() {
                at = part.get_transform() * at;
            }
        }
        return Some(((model.get_transform() * at).origin, mark));
    }
    None
}

pub(in crate::zz_modern) fn apply(mut view: View, world: bool) {
    let Ok(model) = view.get("_model").try_to::<View>() else {
        return;
    };
    let id = view.get("weapon_id").to::<StringName>();
    let fit = view
        .get("fitting")
        .try_to::<Obj>()
        .ok()
        .filter(|f| f.get("weapon_id").to::<StringName>() == id);
    let catalogue = view.get("attachments").try_to::<Obj>().ok();
    models(model.clone(), &id, catalogue.clone(), fit.clone());
    let parameter = |key: &str| {
        crate::gs_weapon::aw_dress::models::fitted(catalogue.clone()?, fit.clone()?, key)
    };
    view.set(
        "_quiet",
        &parameter("suppressed")
            .is_some_and(|v| v.booleanize())
            .to_variant(),
    );
    if let Ok(mut muzzle) = view.get("_muzzle").try_to::<View>() {
        let at =
            marker(&model, "muzzle", "Tip").map_or_else(|| view.get("_base_muzzle").to(), |m| m.0);
        muzzle.set_position(at);
    }
    if world {
        return;
    }
    let Ok(mut pose) = view.get("pose").try_to::<Obj>() else {
        return;
    };
    let mut profile = view
        .get("_base_profile")
        .to::<VarDictionary>()
        .duplicate_shallow();
    if let Some((at, mark)) = marker(&model, "optic", "Sight") {
        let relief = if mark.has_meta("relief") {
            mark.get_meta("relief")
                .try_to_relaxed::<f64>()
                .unwrap_or(0.22)
        } else {
            0.22
        };
        profile.set("aim", Vector3::new(-at.x, -at.y, -relief as f32 - at.z));
    }
    let zoom = parameter("optic_zoom")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default()
        .max(0.);
    view.set("_scope_zoom", &zoom.to_variant());
    if zoom > 0. {
        profile.set("zoom", zoom);
        profile.set("scoped", true);
    }
    pose.set("profile", &profile.to_variant());
}
