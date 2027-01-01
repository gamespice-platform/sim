//! Watched handover, carry changes, support grip, shot effects.
use super::{aw_sound, aw_view, rig_hooks::GSSimRigHooks};
use crate::aw_world_ticks as ticks;
use crate::stock::Stock;
use crate::world_hold::{gv, v3, xf};
use godot::builtin::Rid;
use godot::classes::{CollisionObject3D, Object, Script, Skeleton3D};
use godot::prelude::*;
use gs_sim_hold::{Reload, keys_from_rows, reachable, support_point};
type Obj = Gd<Object>;
type Gun = Gd<Node3D>;
static MODEL: Stock = Stock::new(
    "aw_world_model_carry.gd",
    &[
        "_tell_carry",
        "_person_carry",
        "carry_class",
        "_drop_carry_wall",
        "_rest_support",
        "_follow_person",
        "_support_world",
        "_reachable",
        "_send_support",
        "_shot_fx",
        "_carrier_body",
    ],
);
static POSE: Stock = Stock::new(
    "gs_humanoid_carry_pose.gd",
    &["set_class", "set_kick", "fired", "bashed"],
);
static FX: Stock = Stock::new("aw_shot_fx.gd", &["exclude_carrier", "_collect_bodies"]);
const SHOT: &str = "res://addons/fc_weapons/view/aw_shot_fx.gd";

pub(super) fn carry(model: &mut Gun, any: bool, owner: Option<Obj>) -> Option<Obj> {
    let owner = owner.or_else(|| ticks::person(model))?;
    let script = model.get_script()?;
    if !any && !script.get("person_carry").booleanize() {
        return None;
    }
    let carry = owner.get("carry").try_to::<Obj>().ok()?;
    if !script.get("person_cache").booleanize() || model.get("_carry_seen") != carry.to_variant() {
        let accepts = carry.has_method("fired") && carry.has_method("set_class");
        model.set("_carry_seen", &carry.to_variant());
        model.set("_carry_seen_ok", &accepts.to_variant());
    }
    model.get("_carry_seen_ok").booleanize().then_some(carry)
}

fn class(model: &mut Gun) -> Variant {
    let art = model.get("_art");
    if MODEL.own(model) & 4 != 0 {
        return model.call("carry_class", &[art]);
    }
    art.try_to::<Obj>()
        .ok()
        .map_or_else(Variant::nil, |art| aw_sound::carry_class(&art))
}

fn bind(carry: &mut Obj, kind: Variant) {
    #[cfg(feature = "figure")]
    if POSE.extends(carry)
        && POSE.own(carry) & 1 == 0
        && let Ok(mut pose) = carry
            .clone()
            .try_cast::<crate::carry_state::pose::GSSimCarryPose>()
    {
        let styles = carry.get("class_styles").to();
        pose.bind_mut().choose(kind, styles);
        return;
    }
    carry.call("set_class", &[kind]);
}

fn kick(carry: &mut Obj, kick: [f64; 3]) {
    #[cfg(feature = "figure")]
    if POSE.extends(carry)
        && POSE.own(carry) & 2 == 0
        && let Ok(mut pose) = carry
            .clone()
            .try_cast::<crate::carry_state::pose::GSSimCarryPose>()
    {
        pose.bind_mut().set_kick(kick[0], kick[1], kick[2]);
        return;
    }
    carry.call("set_kick", vslice![kick[0], kick[1], kick[2]]);
}

pub(super) fn fire(carry: &mut Obj, bash: bool) {
    #[cfg(feature = "figure")]
    if POSE.extends(carry)
        && POSE.own(carry) & (if bash { 8 } else { 4 }) == 0
        && let Ok(mut pose) = carry
            .clone()
            .try_cast::<crate::carry_state::pose::GSSimCarryPose>()
    {
        if bash {
            pose.bind_mut().bashed();
        } else {
            pose.bind_mut().fired();
        }
        return;
    }
    carry.call(if bash { "bashed" } else { "fired" }, &[]);
}

fn release_wall(model: &mut Gun) {
    if MODEL.own(model) & 8 != 0 {
        model.call("_drop_carry_wall", &[]);
        return;
    }
    GSSimRigHooks::aw_drop_carry_wall(model.clone());
}

pub(crate) fn tell(model: &mut Gun, owner: Option<Obj>) {
    if !MODEL.extends(model) || MODEL.own(model) & 1 != 0 {
        model.call("_tell_carry", &[owner.to_variant()]);
        return;
    }
    stock_tell(model, owner)
}

fn stock_tell(model: &mut Gun, owner: Option<Obj>) {
    let mut carry = if MODEL.own(model) & 2 != 0 {
        model
            .call("_person_carry", vslice![true, owner])
            .try_to()
            .ok()
    } else {
        carry(model, true, owner)
    };
    if let Some(pose) = carry.as_mut()
        && !model
            .get_script()
            .is_some_and(|script| script.get("person_carry").booleanize())
    {
        if model.get("_carry_for").to::<StringName>() != "off" {
            bind(pose, Variant::nil());
            model.set("_carry_for", &StringName::from("off").to_variant());
        }
        carry = None;
    }
    let id = model.get("_id");
    let changed = carry.is_none()
        || carry.to_variant() != model.get("_carry")
        || model.get("_carry_for") != id;
    if changed && !model.get("_awake_by").is_nil() {
        ticks::lost(model);
    }
    if changed {
        release_wall(model);
        model.set("_carry", &carry.to_variant());
    }
    let Some(mut carry) = carry else { return };
    if changed {
        model.set("_carry_for", &id);
        model.set("_told_reloading", &(-1i64).to_variant());
        model.set("_told_switching", &(-1i64).to_variant());
        bind(&mut carry, class(model));
        if carry.has_method("set_kick") {
            kick(
                &mut carry,
                aw_sound::kick(aw_view::model_definition(&model.clone().upcast())),
            );
        }
    }
    let cache = model
        .get_script()
        .is_some_and(|s| s.get("person_cache").booleanize());
    for (field, flag, prior) in [
        ("reloading", "_reloading", "_told_reloading"),
        ("switching", "_switching", "_told_switching"),
    ] {
        let active = model.get(flag).booleanize();
        let state = i64::from(active);
        if !cache || model.get(prior).to::<i64>() != state {
            model.set(prior, &state.to_variant());
            carry.set(field, &active.to_variant());
        }
    }
}

fn point(model: &mut Gun) -> Vector3 {
    let Ok(holder) = model.get("_holder").try_to::<Gun>() else {
        return Vector3::INF;
    };
    let reload = Reload {
        blend: model.get("_reload_blend").to(),
        period: model.get("_reload_period").to(),
        time: model.get("_reload_time").to(),
    };
    let keys = if reload.blend > 0.0 {
        keys_from_rows(
            model
                .get("_support_keys_native")
                .to::<PackedFloat64Array>()
                .as_slice(),
        )
    } else {
        Vec::new()
    };
    gv(support_point(
        &xf(holder.get_global_transform()),
        v3(model.get("_support_local").to()),
        reload,
        &keys,
    ))
}

fn limit(model: &mut Gun, point: Vector3, owner: &Obj) -> Vector3 {
    let reach = ticks::arm_reach(model, owner);
    if reach <= 0.0 || !point.is_finite() {
        return point;
    }
    let Ok(holder) = model.get("_holder").try_to::<Gun>() else {
        return point;
    };
    let Ok(sk) = model.get("_arm_skeleton").try_to::<Gd<Skeleton3D>>() else {
        return point;
    };
    let bones = model.get("_arm_bones").to::<PackedInt32Array>();
    let Some(shoulder) = bones.get(0) else {
        return point;
    };
    let shoulder = sk.get_global_transform() * sk.get_bone_global_pose(shoulder).origin;
    gv(reachable(
        v3(point),
        v3(holder.get_global_position()),
        v3(shoulder),
        reach,
    ))
}

fn send(owner: &mut Obj, point: Vector3) {
    #[cfg(feature = "figure")]
    crate::figure_direct::grip(owner, point, &"set_support_grip".into());
    #[cfg(not(feature = "figure"))]
    {
        owner.call("set_support_grip", vslice![point]);
    }
}

fn clear(model: &mut Gun) {
    if !model.get("_support_sent").booleanize() {
        return;
    }
    model.set("_support_sent", &false.to_variant());
    if let Some(mut owner) = ticks::person(model)
        && owner.has_method("set_support_grip")
    {
        send(&mut owner, Vector3::INF);
    }
}

pub(crate) fn rest(model: &mut Gun) {
    if !MODEL.extends(model) || MODEL.own(model) & 16 != 0 {
        model.call("_rest_support", &[]);
        return;
    }
    if !model.is_visible()
        || !model.get("_built").booleanize()
        || model.get("_holder").is_nil()
        || !model.is_inside_tree()
    {
        return;
    }
    if MODEL.own(model) & 32 != 0 {
        model.call("_follow_person", &[]);
        return;
    }
    follow(model)
}

fn follow(model: &mut Gun) {
    let Some(mut owner) = ticks::person(model) else {
        model.set("_carry", &Variant::nil());
        return;
    };
    tell(model, Some(owner.clone()));
    if model.get("_seq_slot").to::<i64>() >= 0 || !model.get("_person_grips").booleanize() {
        return;
    }
    if !model.get("_two_art").booleanize()
        || !model.is_visible()
        || !model
            .get("_weapon")
            .try_to::<Gun>()
            .is_ok_and(|weapon| weapon.is_visible())
    {
        if MODEL.own(model) & 256 != 0 {
            model.call("_send_support", vslice![false]);
        } else {
            clear(model);
        }
        return;
    }
    let mut grip = if MODEL.own(model) & 64 != 0 {
        model.call("_support_world", &[]).to()
    } else {
        point(model)
    };
    if MODEL.own(model) & 128 == 0 {
        grip = limit(model, grip, &owner);
    } else if ticks::arm_reach(model, &owner) > 0.0 {
        grip = model.call("_reachable", vslice![grip, owner]).to();
    }
    send(&mut owner, grip);
    model.set("_support_sent", &true.to_variant());
}

fn body(model: &Gun) -> Option<Gd<Node>> {
    let mut parent = model.get_parent();
    for _ in 0..8 {
        let node = parent?;
        if node.is_class("CollisionObject3D") {
            return Some(node);
        }
        parent = node.get_parent();
    }
    None
}

pub(crate) fn bodies(node: &Gd<Node>, depth: usize, exclude: &mut Array<Rid>) {
    if let Ok(body) = node.clone().try_cast::<CollisionObject3D>() {
        exclude.push(body.get_rid());
    }
    if depth >= 4 {
        return;
    }
    for child in node.get_children().iter_shared() {
        bodies(&child, depth + 1, exclude);
    }
}

fn take() -> Option<Gun> {
    let mut pool = super::aw_effects::pool()?;
    let shots = pool.get("_shots");
    while !shots.call("is_empty", &[]).booleanize() {
        let value = shots.call("pop_back", &[]);
        let Some(fx) = value.try_to::<Gun>().ok().filter(Gd::is_instance_valid) else {
            continue;
        };
        let mut parked = pool.get("_parked").to::<Gd<Node>>();
        parked.remove_child(&fx);
        let handed = (pool.get("handed").to::<i64>() + 1).to_variant();
        pool.set("handed", &handed);
        return Some(fx);
    }
    let missed = (pool.get("missed").to::<i64>() + 1).to_variant();
    pool.set("missed", &missed);
    None
}

pub(super) fn shot(model: &mut Gun) -> Option<Gun> {
    if !MODEL.extends(model) || MODEL.own(model) & 512 != 0 {
        return model.call("_shot_fx", &[]).try_to().ok();
    }
    make_shot(model)
}

fn make_shot(model: &mut Gun) -> Option<Gun> {
    let sounds = model.get("sounds");
    if let Some(mut fx) = model
        .get("_fx")
        .try_to::<Gun>()
        .ok()
        .filter(Gd::is_instance_valid)
    {
        fx.set("sounds", &sounds);
        return Some(fx);
    }
    let mut fx = take().or_else(|| {
        godot::tools::try_load::<Script>(SHOT)
            .ok()?
            .call("new", &[])
            .try_to()
            .ok()
    })?;
    model.set("_fx", &fx.to_variant());
    fx.set_name("ShotFx");
    fx.set("sounds", &sounds);
    model.add_child(&fx);
    let owner = if MODEL.own(model) & 1024 != 0 {
        model.call("_carrier_body", &[]).try_to().ok()
    } else {
        body(model)
    };
    if !FX.extends(&fx) || FX.own(&fx) != 0 {
        fx.call("exclude_carrier", &[owner.to_variant()]);
    } else {
        let mut exclude = fx.get("exclude").to::<Array<Rid>>();
        exclude.clear();
        if let Some(owner) = owner {
            bodies(&owner, 0, &mut exclude);
        }
    }
    Some(fx)
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    /// A parked effects node of the pool in the tree, out of its parent; null with none left.
    #[func]
    fn aw_take_shot() -> Option<Gun> {
        take()
    }
    #[func]
    fn aw_take_charge() -> Option<Gun> {
        super::charge::spare()
    }
    #[func]
    fn aw_person_carry(mut model: Gun, any: bool, owner: Option<Obj>) -> Option<Obj> {
        carry(&mut model, any, owner)
    }
    #[func]
    fn aw_tell_carry(mut model: Gun, owner: Option<Obj>) {
        stock_tell(&mut model, owner)
    }
    #[func]
    fn aw_follow(mut model: Gun) {
        follow(&mut model)
    }
    #[func]
    fn aw_rest_support(mut model: Gun) {
        if model.is_visible()
            && model.get("_built").booleanize()
            && !model.get("_holder").is_nil()
            && model.is_inside_tree()
        {
            follow(&mut model)
        }
    }
    #[func]
    fn aw_support_point(mut model: Gun) -> Vector3 {
        point(&mut model)
    }
    #[func]
    fn aw_limit(mut model: Gun, point: Vector3, owner: Obj) -> Vector3 {
        limit(&mut model, point, &owner)
    }
    #[func]
    fn aw_drop_carry_wall(mut model: Gun) {
        if model.get("_carry_wall").to::<f64>() > 0.0
            && let Ok(mut carry) = model.get("_carry").try_to::<Obj>()
        {
            carry.set("wall_pull", &0.0f64.to_variant());
        }
        model.set("_carry_wall", &0.0f64.to_variant());
    }
    #[func]
    fn aw_clear_support(mut model: Gun) {
        clear(&mut model)
    }
    #[func]
    fn aw_shot_fx(mut model: Gun) -> Option<Gun> {
        make_shot(&mut model)
    }
    #[func]
    fn aw_carrier_body(model: Gun) -> Option<Gd<Node>> {
        body(&model)
    }
    #[func]
    fn aw_carry_class(art: Option<Obj>) -> Variant {
        art.map_or_else(Variant::nil, |art| aw_sound::carry_class(&art))
    }
}
