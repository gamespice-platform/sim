//! Equip-time geometry and holder setup.
mod arms;
mod rigged;
use super::{aw_build, hand_model, materials, prop, rig_hooks::GSSimRigHooks, zee};
use crate::view_lights::GSSimViewLights;
use crate::{stock::Stock, weapon_fx::pull::GSSimViewPull};
use godot::classes::{Camera3D, DirectionalLight3D, light_3d::Param};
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
        "_build_light",
        "_keep_world_lights_off_view",
        "_build_arms",
    ],
);
static ZEE: Stock = Stock::new(
    "zee_view_model.gd",
    &[
        "_add_built",
        "_add_part",
        "_magazine_at_rest",
        "_build_structure",
        "_build_light",
        "_build_arms",
    ],
);
static ARENA_ARMS: Stock = Stock::new(
    "aw_view_arms.gd",
    &["set_pose", "reach", "_placement_for", "_arm_transform"],
);
static ZOMBIE_ARMS: Stock = Stock::new(
    "zee_view_arms.gd",
    &["set_pose", "reach", "_placement_for", "_arm_transform"],
);
fn placement(pose: &StringName) -> VarDictionary {
    let (left, turn, right, roll) = match pose.to_string().as_str() {
        "pistol" => (
            (0., -0.30, -0.42),
            (140., -44.),
            (0.19, -0.34, -0.32),
            (146., 42.),
        ),
        "heavy" => (
            (0.02, -0.30, -0.56),
            (140., -44.),
            (0.21, -0.34, -0.34),
            (146., 42.),
        ),
        "melee" => (
            (-0.16, -0.32, -0.34),
            (132., -34.),
            (0.19, -0.34, -0.30),
            (144., 40.),
        ),
        "thrown" => (
            (-0.16, -0.32, -0.32),
            (130., -32.),
            (0.17, -0.34, -0.28),
            (140., 40.),
        ),
        _ => (
            (0.02, -0.30, -0.50),
            (142., -45.),
            (0.2, -0.36, -0.34),
            (148., 45.),
        ),
    };
    vdict! {"left"=>Vector3::new(left.0,left.1,left.2),"left_rotation"=>Vector3::new(turn.0,turn.1,0.0),"right"=>Vector3::new(right.0,right.1,right.2),"right_rotation"=>Vector3::new(roll.0,roll.1,0.0)}
}
fn arm_transform(arms: &Obj, at: Vector3, turn: Vector3) -> Transform3D {
    let basis = crate::weapon_fx::aim::degrees(turn);
    Transform3D::new(
        crate::weapon_fx::aim::scaled(basis, arms.get("arm_scale").to()),
        at + arms.get("arm_offset").to::<Vector3>(),
    )
}
pub(super) fn arm_pose(arms: &mut Obj, pose: StringName, zee: bool, stock: bool) {
    let hooks = if zee { &ZOMBIE_ARMS } else { &ARENA_ARMS };
    let own = hooks.own(arms);
    if !stock && (!hooks.extends(arms) || own & 1 != 0) {
        arms.call("set_pose", vslice![pose]);
        return;
    }
    arms.set("_pose", &pose.to_variant());
    if !arms.get("_built").booleanize() {
        return;
    }
    if arms.get("_reaching").booleanize() {
        let Ok(node) = arms.clone().try_cast::<Node3D>() else {
            return;
        };
        let grip = arms.get("_reach_grip").to::<Vector3>();
        let fore = arms.get("_reach_muzzle").to::<Vector3>();
        let axis = arms.get("_reach_grip_axis").to::<Vector3>();
        let other = arms.get("_reach_fore_axis").to::<Vector3>();
        let radius = arms.get("_reach_radius").to::<f64>();
        if zee {
            if own & 2 != 0 {
                arms.call("reach", vslice![grip, fore, pose, axis, other, radius]);
            } else {
                crate::zee_weapons::arms::GSSimZeeArms::reach(
                    node, grip, fore, pose, axis, other, radius,
                );
            }
        } else {
            let extra = arms.get("_reach_fore_radius").to::<f64>() as f32;
            crate::aw_reach::place(node, grip, fore, pose, axis, other, radius as f32, extra);
        }
        return;
    }
    let rigged = arms.get("_style_built").to::<StringName>() == "rigged";
    let row = if own & 4 != 0 {
        arms.call("_placement_for", vslice![pose]).to()
    } else {
        placement(&pose)
    };
    for (name, at, turn) in [
        ("_left", "left", "left_rotation"),
        ("_right", "right", "right_rotation"),
    ] {
        let Ok(mut part) = arms.get(name).try_to::<Model>() else {
            continue;
        };
        if rigged {
            part.set_visible(false);
            continue;
        }
        if name == "_left" {
            part.set_visible(true);
        }
        let position = row.at(at).to::<Vector3>();
        let rotation = row.at(turn).to::<Vector3>();
        let xf = if own & 8 != 0 {
            arms.call("_arm_transform", vslice![position, rotation])
                .to()
        } else {
            arm_transform(arms, position, rotation)
        };
        part.set_transform(xf);
    }
}

pub(super) fn structure(view: &mut Obj, zee: bool) {
    let own = if zee {
        ZEE.own(view) & 8 != 0
    } else {
        AW.own(view) & 32 != 0
    };
    if own {
        view.call("_build_structure", &[]);
        return;
    }
    build(view, zee);
}

fn child(view: &mut Obj, parent: &mut Model, field: &str, name: &str) -> Model {
    let mut node = Node3D::new_alloc();
    node.set_name(name);
    view.set(field, &node.to_variant());
    parent.add_child(&node);
    node
}

fn build(view: &mut Obj, zee: bool) {
    if view.get("_built").booleanize() {
        return;
    }
    let Ok(mut root) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    let mut animated = child(view, &mut root, "_animated", "Animated");
    let mut aim = child(view, &mut animated, "_aim_node", "Aim");
    child(view, &mut aim, "_holder", "Holder");
    child(view, &mut root, "_hands_frame", "HandsFrame");
    if view.get("show_arms").booleanize() {
        let custom = if zee {
            ZEE.own(view) & 32 != 0
        } else {
            AW.own(view) & 256 != 0
        };
        if custom {
            view.call("_build_arms", &[]);
        } else {
            arms::attach(view, zee);
        }
    }
    let custom_light = if zee {
        ZEE.own(view) & 16 != 0
    } else {
        AW.own(view) & 64 != 0
    };
    if custom_light {
        view.call("_build_light", &[]);
    } else {
        light(view, zee);
    }
    view.set("_built", &true.to_variant());
    if !zee {
        view.set("rig_told", &false.to_variant());
    }
}

fn light(view: &mut Obj, zee: bool) {
    let energy = view.get("view_light_energy").to::<f64>();
    let layer = view.get("view_layer").to::<i64>();
    if energy <= 0.0 || !(1..=20).contains(&layer) {
        return;
    }
    let Ok(mut root) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    let group = StringName::from(if zee {
        "zee_view_light"
    } else {
        "aw_view_light"
    });
    let mut key = DirectionalLight3D::new_alloc();
    key.set_name("ViewLight");
    key.set_param(Param::ENERGY, energy as f32);
    key.set_cull_mask(1 << (layer - 1));
    key.set_layer_mask(1 << (layer - 1));
    key.set_shadow(false);
    key.set("sky_mode", &1i64.to_variant());
    key.set_rotation_degrees(view.get("view_light_rotation").to());
    view.set("_light", &key.to_variant());
    root.add_child(&key);
    let energy = view.get("view_fill_energy").to::<f64>();
    if energy > 0.0
        && let Some(mut fill) = key
            .duplicate_node_ex()
            .done_or_null()
            .and_then(|copy| copy.try_cast::<DirectionalLight3D>().ok())
    {
        fill.set_name("ViewFill");
        fill.set_param(Param::ENERGY, energy as f32);
        fill.set_param(Param::SPECULAR, 0.2);
        fill.set_rotation_degrees(view.get("view_fill_rotation").to());
        if !zee {
            view.set("_fill", &fill.to_variant());
        }
        root.add_child(&fill);
        fill.add_to_group(&group);
    }
    key.add_to_group(&group);
    if zee && !view.get("keep_world_lights_off").booleanize() {
        return;
    }
    if !zee && AW.own(view) & 128 != 0 {
        view.call_deferred("_keep_world_lights_off_view", &[]);
        return;
    }
    let Ok(mut watch) = view.get("_world_lights").try_to::<Gd<GSSimViewLights>>() else {
        return;
    };
    if zee {
        watch.bind_mut().watch(root.upcast(), layer, group);
    } else {
        watch.call_deferred("watch", vslice![root, layer, group]);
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
        view.call("_drop_parts", vslice![*art]);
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
        view.call("_add_part", vslice![path, at]).try_to().ok()
    } else if imported {
        attach(view, load(view, &path, zee), at, zee)
    } else {
        let piece = prop::build(part, zee);
        if own & 1 != 0 {
            view.call("_add_built", vslice![piece, at]).try_to().ok()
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
    fn hand_structure(mut view: Obj, zee: bool) {
        build(&mut view, zee);
    }
    #[func]
    fn hand_light(mut view: Obj, zee: bool) {
        light(&mut view, zee);
    }
    #[func]
    fn arm_pose(mut arms: Obj, pose: StringName, zee: bool) {
        arm_pose(&mut arms, pose, zee, true)
    }
    #[func]
    fn arm_placement(pose: StringName) -> VarDictionary {
        placement(&pose)
    }
    #[func]
    fn arm_transform(arms: Obj, offset: Vector3, turn: Vector3) -> Transform3D {
        arm_transform(&arms, offset, turn)
    }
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
