//! Shared attachment mounting, scope visibility and the loaded third-person rocket.
use super::{materials, matte, rig_hooks::GSSimRigHooks, world_shot, zee};
use crate::stock::Stock;
use godot::classes::{BaseMaterial3D, DisplayServer, MeshInstance3D, PackedScene, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
const AW: &str = "res://addons/fc_weapons/art/aw_model_cache.gd";
const ZEE: &str = "res://addons/zee_weapons/art/zee_model_cache.gd";
const HOUSING: &str = "res://addons/fc_weapons/view/aw_scope_housing.gd";
const GLASS: &str = "res://addons/fc_weapons/view/aw_scope_glass.gd";
static VIEW: Stock = Stock::new("aw_view_model.gd", &["_show_own_scope", "_add_built"]);
static WORLD: Stock = Stock::new(
    "aw_world_model.gd",
    &["_show_scope_housing", "_lift_attachments", "_build_seated"],
);
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
pub(super) fn merged(path: &Variant, zee: bool) -> Option<Model> {
    let mut cache = script(if zee { ZEE } else { AW })?;
    let field = if zee { "_scenes" } else { "_merged" };
    if let Some(scene) = crate::any_dict::element(&cache.get(field))
        .get(path)
        .and_then(|v| v.try_to::<Gd<PackedScene>>().ok())
    {
        return scene.instantiate()?.try_cast().ok();
    }
    cache
        .call(
            if zee {
                "instantiate"
            } else {
                "instantiate_merged"
            },
            &[path.clone()],
        )
        .try_to()
        .ok()
}
pub(super) fn sockets(weapon: &Model, art: &Obj) {
    let mut root = weapon.clone();
    for (mount, at) in crate::any_dict::element(&art.get("sockets")).iter_shared() {
        let name = format!("socket_{}", mount.stringify());
        if zee::dress::child(weapon, &name).is_some() {
            continue;
        }
        let mut socket = Node3D::new_alloc();
        socket.set_name(name.as_str());
        socket.set_transform(at.to());
        root.add_child(&socket);
    }
}
pub(super) fn parts(art: &Obj, parent: &mut Model, zee: bool) -> Array<Model> {
    let mut out = Array::new();
    for value in crate::any_dict::array(art.get("attachments").to()).iter_shared() {
        let entry = crate::any_dict::element(&value);
        let Some(path) = entry.get("path") else {
            continue;
        };
        let Some(mut node) = merged(&path.stringify().to_variant(), zee) else {
            continue;
        };
        let rotation = entry.get("rotation").map_or(Vector3::ZERO, |v| v.to());
        let offset = entry.get("offset").map_or(Vector3::ZERO, |v| v.to());
        parent.add_child(&node);
        node.set_transform(Transform3D::new(
            crate::weapon_fx::aim::degrees(rotation),
            offset,
        ));
        out.push(&node);
    }
    out
}
pub(super) fn show(model: &mut Obj, world: bool) {
    let hooks = if world { &WORLD } else { &VIEW };
    if hooks.own(model) & 1 != 0 {
        model.call(
            if world {
                "_show_scope_housing"
            } else {
                "_show_own_scope"
            },
            &[],
        );
        return;
    }
    show_stock(model, world)
}
fn show_stock(model: &mut Obj, world: bool) {
    let replaced = crate::any_dict::element(&model.get("_dressed"))
        .get("replaced")
        .is_some_and(|v| v.booleanize());
    for mut part in model.get("_attachments").to::<Array<Model>>().iter_shared() {
        if part.is_instance_valid() && part.has_meta("aw_scope_housing") {
            part.set_visible(!replaced);
        }
    }
    if !world {
        model.set("_own_scope_off", &replaced.to_variant());
        if replaced && let Ok(mut glass) = model.get("_scope_glass").try_to::<Model>() {
            glass.set_visible(false);
        }
    }
}
pub(super) fn lift(model: &mut Obj) {
    if WORLD.own(model) & 2 != 0 {
        model.call("_lift_attachments", &[]);
        return;
    }
    lift_stock(model)
}
fn lift_stock(model: &Obj) {
    let Ok(weapon) = model.get("_weapon").try_to::<Model>() else {
        return;
    };
    for socket in weapon
        .find_children_ex("socket_*")
        .type_("Node3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        for node in socket
            .find_children_ex("*")
            .type_("MeshInstance3D")
            .owned(false)
            .done()
            .iter_shared()
        {
            let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
                continue;
            };
            let Some(resource) = mesh.get_mesh() else {
                continue;
            };
            for i in 0..resource.get_surface_count() {
                let Some(toned) = mesh.get_surface_override_material(i) else {
                    continue;
                };
                let Ok(base) = toned.clone().try_cast::<BaseMaterial3D>() else {
                    continue;
                };
                if !base.has_meta("src") {
                    continue;
                }
                let kept = base
                    .get_meta_ex("kept")
                    .default(&0.5f64.to_variant())
                    .done()
                    .to::<f64>();
                let color = base.get("albedo_color").to::<Color>();
                let factor = (0.5 / kept) as f32;
                let tint = Color::from_rgba(
                    color.r * factor,
                    color.g * factor,
                    color.b * factor,
                    color.a,
                );
                if let Some(lifted) = matte::matte(&toned, 0.2, 0.6, 0.3, tint, 0.5) {
                    mesh.set_surface_override_material(i, &lifted);
                }
            }
        }
    }
}
pub(super) fn seated(model: &mut Model, art: &Obj) {
    if WORLD.own(model) & 4 != 0 {
        model.call("_build_seated", &vslice![art]);
        return;
    }
    seated_stock(model, art)
}
fn seated_stock(model: &mut Model, art: &Obj) {
    if super::reload_begin::style(art, false) != "rocket_muzzle" {
        return;
    }
    let row = crate::any_dict::element(&art.get("reload"));
    let name = row.get("round").map_or_else(
        || StringName::from("rocket"),
        |v| StringName::from(&v.stringify()),
    );
    let Some(mut node) = super::prop::loaded(name) else {
        return;
    };
    let (Ok(weapon), Ok(mut holder)) = (
        model.get("_weapon").try_to::<Model>(),
        model.get("_holder").try_to::<Model>(),
    ) else {
        node.free();
        return;
    };
    let axis = art
        .get("model_forward")
        .to::<Vector3>()
        .normalized_or_zero();
    let reach = art.get("muzzle_distance").to::<f64>();
    let reach = if reach > 0.0 {
        reach
    } else {
        world_shot::barrel_length(art, axis)
    };
    let at = axis * (reach as f32 - 0.22) + art.get("muzzle_offset").to::<Vector3>();
    let basis = Basis::from_quaternion(Quaternion::from_rotation_arc(Vector3::UP, axis));
    node.set_transform(weapon.get_transform() * Transform3D::new(basis, at));
    node.set_visible(model.get("_seated_in").booleanize());
    model.set("_seated", &node.to_variant());
    holder.add_child(&node);
}
pub(super) fn first(view: &mut Obj, art: &Obj) {
    let Ok(mut holder) = view.get("_holder").try_to::<Model>() else {
        return;
    };
    let mut attachments = view.get("_attachments").to::<Array<Model>>();
    for part in parts(art, &mut holder, false).iter_shared() {
        materials::on_top(view, part.clone().upcast(), false);
        attachments.push(&part);
    }
    let style = art.get("scope_style");
    if let Some(mut housing) = script(HOUSING)
        && let Ok(mut node) = housing.call("build", &[style.clone()]).try_to::<Model>()
    {
        let at = Transform3D::new(Basis::IDENTITY, node.get_position());
        if VIEW.own(view) & 2 != 0 {
            let Ok(part) = view
                .call("_add_built", &vslice![node, at])
                .try_to::<Model>()
            else {
                return;
            };
            node = part;
        } else {
            holder.add_child(&node);
            node.set_transform(at);
            materials::on_top(view, node.clone().upcast(), false);
        }
        attachments.push(&node);
        housing.call("hide_baked_body", &vslice![holder, style]);
    }
    if art.get("aim_scoped").booleanize()
        && DisplayServer::singleton().get_name() != "headless"
        && let Some(mut glass) = script(GLASS)
        && let Ok(node) = glass
            .call("build", &vslice![style, view.get("view_layer")])
            .try_to::<Model>()
    {
        holder.add_child(&node);
        attachments.push(&node);
        view.set("_scope_glass", &node.to_variant());
        glass.call("hide_baked", &vslice![holder, node]);
    }
    show(view, false);
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn art_parts(art: Obj, mut holder: Model, zee: bool) -> Array<Model> {
        parts(&art, &mut holder, zee)
    }
    #[func]
    fn zee_sockets(weapon: Option<Model>, art: Option<Obj>) {
        if let (Some(weapon), Some(art)) = (weapon, art) {
            sockets(&weapon, &art)
        }
    }
    #[func]
    fn scope_visibility(mut model: Obj, world: bool) {
        show_stock(&mut model, world)
    }
    #[func]
    fn lift_attachments(model: Obj) {
        lift_stock(&model)
    }
    #[func]
    fn seated_rocket(mut model: Model, art: Obj) {
        seated_stock(&mut model, &art)
    }
    #[func]
    fn mount_first(mut view: Obj, art: Obj) {
        first(&mut view, &art)
    }
}
