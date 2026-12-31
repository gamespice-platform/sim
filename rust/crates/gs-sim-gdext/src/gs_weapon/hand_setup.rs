//! Equip-time geometry and holder setup.
use super::{aw_build, hand_model, materials, prop, rig_hooks::GSSimRigHooks, zee};
use crate::{stock::Stock, weapon_fx::pull::GSSimViewPull};
use godot::classes::Camera3D;
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
static AW: Stock = Stock::new(
    "aw_view_model.gd",
    &[
        "_add_built",
        "_add_part",
        "_drop_parts",
        "fit_lens",
        "_forget_mesh_walks",
        "_build_structure",
    ],
);
static ZEE: Stock = Stock::new(
    "zee_view_model.gd",
    &[
        "_add_built",
        "_add_part",
        "_magazine_at_rest",
        "_build_structure",
    ],
);
pub(super) fn structure(view: &mut Obj, zee: bool) {
    let own = if zee {
        ZEE.own(view) & 8 != 0
    } else {
        AW.own(view) & 32 != 0
    };
    if own || !view.get("_built").booleanize() {
        view.call("_build_structure", &[]);
    }
}
pub(super) fn forget(view: &mut Obj) {
    if AW.own(view) & 16 != 0 {
        view.call("_forget_mesh_walks", &[]);
        return;
    }
    if let Ok(mut pull) = view.get("_puller").try_to::<Gd<GSSimViewPull>>() {
        pull.bind_mut().forget();
    }
}
pub(super) fn lens(view: &mut Obj) -> Vector2 {
    if AW.own(view) & 8 != 0 {
        return view.call("fit_lens", &[]).to();
    }
    lens_stock(view)
}
fn lens_stock(view: &Obj) -> Vector2 {
    let fov = view.get("hands_fov").to::<f64>();
    if fov > 1.0 && fov < 179.0 {
        let size = 1.0 / (fov.to_radians() * 0.5).tan();
        let shift = ((size - 1.0) * 0.55 * view.get("hands_depth_comp").to::<f64>()).max(-0.1);
        return Vector2::new(fov as f32, -shift as f32);
    }
    let camera = view
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|node| node.get_parent())
        .and_then(|node| node.try_cast::<Camera3D>().ok());
    Vector2::new(camera.map_or(90.0, |camera| camera.get_fov()), 0.)
}
pub(super) fn drop_parts(view: &mut Obj, art: &Obj) {
    if AW.own(view) & 4 != 0 {
        view.call("_drop_parts", &vslice![art]);
        return;
    }
    drop_stock(view, art)
}
fn drop_stock(view: &Obj, art: &Obj) {
    let Ok(weapon) = view.get("_weapon").try_to::<Model>() else {
        return;
    };
    for part in crate::any_dict::array(art.get("view_drop").to()).iter_shared() {
        let name = part.stringify();
        let Some(node) = weapon.find_child_ex(&name).owned(false).done() else {
            godot_error!(
                "AwViewModel: {} has no part {} to drop (art view drop).",
                art.get("id").stringify(),
                name
            );
            continue;
        };
        if let Some(mut parent) = node.get_parent() {
            parent.remove_child(&node);
        }
        node.free();
    }
}
fn attach(view: &mut Obj, part: Option<Model>, at: Transform3D, zee: bool) -> Option<Model> {
    let mut part = part?;
    let mut holder = view.get("_holder").try_to::<Model>().ok()?;
    holder.add_child(&part);
    part.set_transform(at);
    materials::on_top(view, part.clone().upcast(), zee);
    Some(part)
}
fn load(view: &Obj, path: &Variant, zee: bool) -> Option<Model> {
    if path.to::<GString>().is_empty() {
        return None;
    }
    if zee {
        hand_model::zee_model(view, path)
    } else {
        aw_build::cache(path)
    }
}
pub(super) fn magazine(view: &mut Obj, art: &Obj, zee: bool) {
    let path = art.get("magazine_path");
    let part = art.get("magazine_part").to::<StringName>();
    let imported = !path.to::<GString>().is_empty();
    if !imported && part.is_empty() {
        return;
    }
    let at = if zee {
        zee::magazine_transform(&mut art.clone())
    } else {
        crate::reload_seq::magazine_rest(art)
    };
    let own = if zee { ZEE.own(view) } else { AW.own(view) };
    let item = if imported && own & 2 != 0 {
        view.call("_add_part", &vslice![path, at]).try_to().ok()
    } else if imported {
        attach(view, load(view, &path, zee), at, zee)
    } else {
        let piece = prop::build(part, zee);
        if own & 1 != 0 {
            view.call("_add_built", &vslice![piece, at]).try_to().ok()
        } else {
            attach(view, piece, at, zee)
        }
    };
    view.set("_magazine", &item.to_variant());
    if zee && let Some(mut node) = item {
        let show = if own & 4 != 0 {
            view.call("_magazine_at_rest", &[]).booleanize()
        } else {
            !art.get("magazine_loose").booleanize() && zee::own_magazine(view, art).is_none()
        };
        node.set_visible(show);
    }
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn hand_attach(
        mut view: Obj,
        part: Option<Model>,
        at: Transform3D,
        zee: bool,
    ) -> Option<Model> {
        attach(&mut view, part, at, zee)
    }
    #[func]
    fn hand_load(mut view: Obj, path: GString, at: Transform3D, zee: bool) -> Option<Model> {
        let part = load(&view, &path.to_variant(), zee);
        attach(&mut view, part, at, zee)
    }
    #[func]
    fn hand_lens(view: Obj) -> Vector2 {
        lens_stock(&view)
    }
    #[func]
    fn hand_drop(view: Obj, art: Obj) {
        drop_stock(&view, &art)
    }
}
