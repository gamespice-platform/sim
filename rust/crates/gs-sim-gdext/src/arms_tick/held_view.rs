//! First-person grips shared by held-arm rigs and Zombie Zone's view model.
use super::{GSSimViewArms, build, pose, set_held};
use crate::stock::Stock;
use godot::classes::{Camera3D, Node3D, Script};
use godot::prelude::*;
type Rig = Gd<Node3D>;
type Obj = Gd<Object>;

pub(crate) fn grip(
    old: Option<Obj>,
    anchor: &Rig,
    point: Vector3,
    fore: Vector3,
    pose: &StringName,
) -> Option<Obj> {
    let kind = match pose.to_string().as_str() {
        "pistol" => "pistol",
        "heavy" => "launcher",
        "melee" => "knife",
        "thrown" => "grenade",
        "fists" => "fists",
        _ => "rifle",
    };
    let two = !matches!(kind, "knife" | "grenade" | "fists");
    let mut made = if let Some(old) = old.filter(|g| {
        g.get("anchor") == anchor.to_variant()
            && g.get("support").to::<Vector3>().is_finite() == two
    }) {
        old
    } else {
        let mut script =
            try_load::<Script>("res://addons/gs_player_char/core/gs_view_grip.gd").ok()?;
        let mut fresh = script.call("new", &[]).try_to::<Obj>().ok()?;
        fresh.set("anchor", &anchor.to_variant());
        fresh
    };
    let mut held = point;
    let mut support = fore;
    if kind == "pistol" {
        held.y -= 0.055;
        support.y = support.y.min(held.y - 0.05);
        support.z = support.z.max(point.z);
    }
    made.set("grip", &held.to_variant());
    if two {
        made.set("support", &support.to_variant());
    }
    made.set("kind", &StringName::from(kind).to_variant());
    Some(made)
}

fn depth(anchor: Option<Rig>) -> f64 {
    let Some(anchor) =
        anchor.filter(|node| node.get_name() == "HandsFrame" && node.is_inside_tree())
    else {
        return 1.;
    };
    let Some(animated) = anchor
        .get_parent()
        .and_then(|parent| parent.try_get_node_as::<Node3D>("Animated"))
    else {
        return 1.;
    };
    let scale = animated.get_global_basis().col_b().length()
        / anchor.get_global_basis().col_b().length().max(0.000001);
    if scale.is_finite() {
        f64::from(scale.max(1.))
    } else {
        1.
    }
}

fn hide(model: &mut Rig) {
    let visible = model.get("show_arms");
    if !visible.is_nil() && visible.booleanize() {
        model.set("show_arms", &false.to_variant());
    }
}

pub(crate) fn present(host: &mut Rig, wanted: bool, speed: f64, delta: f64) {
    static HELD: Stock = Stock::new("gs_held_view_arms.gd", &["present", "_view_arms_off"]);
    if !HELD.extends(host) || HELD.own(host) & 1 != 0 {
        host.call("present", vslice![wanted, speed, delta]);
        return;
    }
    let Ok(mut arms) = host.get("arms").try_to::<Rig>() else {
        return;
    };
    let Ok(camera) = host.get("camera").try_to::<Gd<Camera3D>>() else {
        return;
    };
    if !camera.is_instance_valid() {
        return;
    }
    let model = host
        .get("view_model")
        .try_to::<Rig>()
        .ok()
        .filter(Gd::is_instance_valid);
    if HELD.own(host) & 2 != 0 {
        host.call("_view_arms_off", &[]);
    } else if let Some(mut model) = model.clone() {
        hide(&mut model);
    }
    if !model.is_some_and(|m| m.is_visible_in_tree()) {
        host.set("_grip", &Variant::nil());
    }
    let grip = host.get("_grip").try_to::<Obj>().ok().filter(|_| wanted);
    let mut rotation = camera.get_global_rotation();
    rotation.z = 0.;
    host.set_global_position(camera.get_global_position());
    host.set_global_rotation(rotation);
    host.set_visible(grip.is_some());
    let scale = depth(grip.as_ref().and_then(|g| g.get("anchor").try_to().ok()));
    set_held(&mut arms, grip.to_variant());
    arms.set("draw_depth", &scale.to_variant());
    pose(&mut arms, speed, delta);
}

fn fit(model: &mut Obj, scale: f64) {
    let size = model.get("hands_scale");
    if !size.is_nil() && (size.to::<f64>() - 1.).abs() < 0.00001 && scale > 0. {
        model.set("hands_scale", &scale.to_variant());
    }
    let distance = model.get("hands_min_distance");
    if !distance.is_nil() && distance.to::<f64>() <= 0. {
        model.set(
            "hands_min_distance",
            &(0.36 * if scale > 0. { scale } else { 1. }).to_variant(),
        );
    }
}
pub(crate) fn size(rig: &Obj, model: &mut Obj, aim: f64, pose: &str) {
    if model.get("hands_scale").is_nil() {
        return;
    }
    let setback = if rig.get("real_hands").booleanize() {
        0.06
    } else {
        0.
    };
    let t = aim.clamp(0., 1.);
    let aimed = if pose == "pistol" { 0.28 } else { 0. };
    model.set("hands_scale", &rig.get("held_scale"));
    model.set(
        "hands_min_distance",
        &(0.36 + (aimed - 0.36) * t + setback).to_variant(),
    );
    if !model.get("hands_min_depth").is_nil() {
        model.set("hands_min_depth", &(0.28 - 0.18 * t + setback).to_variant());
    }
    if !model.get("hands_depth_comp").is_nil() {
        model.set("hands_depth_comp", &0f64.to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimViewArms {
    #[func]
    fn held_attach(
        &self,
        mut host: Rig,
        camera: Gd<Camera3D>,
        mut model: Option<Rig>,
        look: Option<Obj>,
        height: f64,
    ) {
        let Ok(mut class) =
            try_load::<Script>("res://addons/gs_player_char/nodes/gs_player_view_arms.gd")
        else {
            return;
        };
        let Ok(mut arms) = class.call("new", &[]).try_to::<Rig>() else {
            return;
        };
        host.set("camera", &camera.to_variant());
        host.set("view_model", &model.to_variant());
        host.set_as_top_level(true);
        host.set_visible(false);
        arms.set_name("ViewArms");
        arms.set("hide_until_fitted", &true.to_variant());
        host.set("arms", &arms.to_variant());
        host.add_child(&arms);
        build::build(&mut arms, look, height);
        if let Some(model) = model.as_mut() {
            if model.has_signal("hands_reached") {
                let callback = host
                    .get("_held_native")
                    .to::<Obj>()
                    .callable("held_reached")
                    .bindv(&varray![&host]);
                model.connect("hands_reached", &callback);
            }
            fit(&mut model.clone().upcast(), arms.get("held_scale").to());
            hide(model);
        }
    }
    #[func]
    fn held_reached(
        &self,
        anchor: Rig,
        point: Vector3,
        fore: Vector3,
        pose: StringName,
        mut host: Rig,
    ) {
        let old = host.get("_grip").try_to().ok();
        host.set(
            "_grip",
            &grip(old, &anchor, point, fore, &pose).to_variant(),
        );
    }
    #[func]
    fn held_grip(
        old: Option<Obj>,
        anchor: Rig,
        point: Vector3,
        fore: Vector3,
        pose: StringName,
    ) -> Option<Obj> {
        grip(old, &anchor, point, fore, &pose)
    }
    #[func]
    fn held_present(mut host: Rig, wanted: bool, speed: f64, delta: f64) {
        let _entered = crate::stock::entered(&host, "present");
        present(&mut host, wanted, speed, delta);
    }
    #[func]
    fn held_depth(anchor: Option<Rig>) -> f64 {
        depth(anchor)
    }
    #[func]
    fn held_fit(model: Option<Obj>, scale: f64) {
        if let Some(mut model) = model {
            fit(&mut model, scale);
        }
    }
    #[func]
    fn held_size(rig: Obj, model: Option<Obj>, aim: f64, pose: StringName) {
        if let Some(mut model) = model {
            size(&rig, &mut model, aim, &pose.to_string());
        }
    }
}
