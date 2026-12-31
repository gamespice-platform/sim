//! Watched equipment swaps and deferred builds. A change of art keeps the old model until the budget admits its replacement.
use super::{aw_dress, aw_hold, rig_hooks::GSSimRigHooks, watched, world_shot, zee::dress};
use crate::aw_world_ticks as ticks;
use crate::stock::Stock;
use godot::classes::{
    DisplayServer, Engine, Marker3D, MeshInstance3D, PackedScene, ProjectSettings, Script, Time,
};
use godot::prelude::*;
type Model = Gd<Node3D>;
type Obj = Gd<Object>;
const CACHE: &str = "res://addons/fc_weapons/art/aw_model_cache.gd";
const SPARES: &str = "res://addons/fc_weapons/art/aw_model_spares.gd";
const TABLE: &str = "res://addons/fc_weapons/art/aw_weapon_art_table.gd";
const STATE: &str = "res://addons/fc_weapons/view/aw_world_model_state.gd";
const DRESS: &str = "res://addons/fc_weapons/view/aw_attachment_dress.gd";
const HOUSING: &str = "res://addons/fc_weapons/view/aw_scope_housing.gd";
const OPTICS: &str = "res://addons/fc_weapons/view/aw_optic_materials.gd";
const RESULT: &str = "res://addons/gs_core/core/gs_result.gd";
static MODEL: Stock = Stock::new(
    "aw_world_model.gd",
    &[
        "equip",
        "_build_deferred",
        "_finish_late_mount",
        "_clear_models",
        "_build_noted",
        "_build_model",
        "_budget_left",
        "_defer_build",
        "_build",
        "_cache_motion",
        "_on_art_changed",
    ],
);
static ART: Stock = Stock::new(
    "aw_weapon_visual.gd",
    &["has_model", "world_transform", "orientation"],
);
static FIT: Stock = Stock::new(
    "aw_world_model_fit.gd",
    &[
        "_support_point_for",
        "_place_fore_end",
        "_apply_shadows",
        "_show_scope_housing",
    ],
);
static HOLD: Stock = Stock::new(
    "aw_world_model_carry.gd",
    &["_rest", "_support_changed", "_sprint_world"],
);
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
fn node(model: &Model, key: &str) -> Option<Model> {
    model.get(key).try_to().ok()
}
fn pending() -> bool {
    ProjectSettings::singleton()
        .get_setting("gs_cloud/late_groups/pending")
        .booleanize()
}
fn frame() -> i64 {
    Engine::singleton().get_process_frames() as i64
}

fn ready(model: &mut Model) -> bool {
    if MODEL.own(model) & 64 != 0 {
        return model.call("_budget_left", &[]).booleanize();
    }
    let Some(mut state) = script(STATE) else {
        return true;
    };
    let max = state.get("equip_budget_usec").to::<i64>();
    if max <= 0 {
        return true;
    }
    if state.get("_budget_frame").to::<i64>() != frame() {
        state.set("_budget_frame", &frame().to_variant());
        state.set("_budget_spent", &0i64.to_variant());
        return true;
    }
    state.get("_budget_spent").to::<i64>() < max
}

fn charge(start: u64) {
    if let Some(mut state) = script(STATE) {
        let spent = state.get("_budget_spent").to::<i64>()
            + Time::singleton().get_ticks_usec().saturating_sub(start) as i64;
        state.set("_budget_spent", &spent.to_variant());
    }
    if let Some(mut spares) = script(SPARES) {
        spares.set("built_frame", &frame().to_variant());
    }
}

pub(super) fn cache(path: &Variant) -> Option<Model> {
    let mut cache = script(CACHE)?;
    let scenes = cache.get("_scenes").to::<VarDictionary>();
    let Some(scene) = scenes
        .get(path)
        .and_then(|value| value.try_to::<Gd<PackedScene>>().ok())
    else {
        return cache.call("instantiate", &[path.clone()]).try_to().ok();
    };
    let mut child = scene.instantiate()?;
    let Ok(model) = child.clone().try_cast::<Node3D>() else {
        child.queue_free();
        return None;
    };
    let mut optics = script(OPTICS)?;
    optics.call("make_restyled", &vslice![model]).try_to().ok()
}

fn spare(path: &Variant, count: bool) -> Option<Model> {
    let mut pool = script(SPARES)?;
    if !pool.get("enabled").booleanize() {
        return None;
    }
    if !count {
        pool.get("_wanted").to::<VarDictionary>().set(path, true);
        pool.set("wanted", &true.to_variant());
    }
    let models = pool.get("_spares").to::<VarDictionary>().get(path)?;
    let list = models.to::<godot::builtin::AnyArray>();
    if count {
        return list
            .iter_shared()
            .find_map(|v| v.try_to::<Model>().ok().filter(Gd::is_instance_valid));
    }
    while !models.call("is_empty", &[]).booleanize() {
        if let Some(node) = models
            .call("pop_back", &[])
            .try_to::<Model>()
            .ok()
            .filter(Gd::is_instance_valid)
        {
            return Some(node);
        }
    }
    None
}

fn wait(model: &mut Model, path: &Variant) -> bool {
    spare(path, true).is_none() && !ready(model)
}

fn rest(model: &mut Model, art: &Obj) -> Transform3D {
    if HOLD.own(model) & 1 != 0 {
        return model.call("_rest", &[]).to();
    }
    let transform = if !ART.extends(art) || ART.own(art) & 6 != 0 {
        art.clone().call("world_transform", &[]).to::<Transform3D>()
    } else {
        let axis = crate::weapon_fx::aim::orientation(art.get("model_forward").to());
        let basis = axis * crate::weapon_fx::aim::degrees(art.get("world_rotation").to());
        Transform3D::new(
            basis.scaled(Vector3::ONE * art.get("world_scale").to::<f64>() as f32),
            art.get("world_offset").to(),
        )
    };
    let factor = match art.get("pose").stringify().to_string().as_str() {
        "pistol" | "melee" | "thrown" => 1.0,
        "heavy" => 0.62,
        _ => 0.7,
    };
    Transform3D::new(
        transform.basis.scaled(Vector3::ONE * factor),
        transform.origin,
    )
}

fn initial(model: &mut Model, art: &Obj) {
    if let Some(mut holder) = node(model, "_holder") {
        holder.set_transform(rest(model, art));
    }
    model.set("_support_local", &Vector3::INF.to_variant());
    model.set("_eject_local", &Vector3::INF.to_variant());
    model.set("_two_art", &false.to_variant());
}

pub(super) fn support_point(model: &mut Model, art: &Obj) -> Vector3 {
    if FIT.own(model) & 1 != 0 {
        return model.call("_support_point_for", &vslice![art]).to();
    }
    let weapon = node(model, "_weapon");
    if let Some(weapon) = weapon.as_ref()
        && let Some(mark) = dress::child(weapon, "fore_end")
        && !mark.has_meta("aw_fore_end")
    {
        return weapon.get_transform() * aw_dress::relative(&mark, weapon).origin;
    }
    for key in ["world_support_grip", "support_grip"] {
        let at = art.get(key).to::<Vector3>();
        if at.is_finite() {
            return at;
        }
    }
    let (Some(weapon), Some(holder)) = (weapon, node(model, "_holder")) else {
        return Vector3::INF;
    };
    let box_ = dress::bounds(&weapon, &holder);
    if box_.size == Vector3::ZERO {
        return Vector3::INF;
    }
    let axis = art
        .get("model_forward")
        .to::<Vector3>()
        .normalized_or_zero();
    let (near, far) = dress::ends(box_, axis);
    let centre = box_.position + box_.size * 0.5;
    let along = art.get("fore_along").to::<f64>() as f32;
    let mut point = centre - axis * centre.dot(axis) + axis * (near + (far - near) * along);
    point.y = box_.position.y + box_.size.y * art.get("fore_up").to::<f64>() as f32;
    point
}

pub(super) fn support(model: &mut Model, art: &Obj, point: Vector3) {
    model.set("_support_local", &point.to_variant());
    if FIT.own(model) & 2 != 0 {
        model.call("_place_fore_end", &[]);
    } else if point.is_finite()
        && let Some(mut weapon) = node(model, "_weapon")
    {
        let mut mark = dress::child(&weapon, "fore_end").unwrap_or_else(|| {
            let mut marker = Marker3D::new_alloc();
            marker.set_name("fore_end");
            marker.set_meta("aw_fore_end", &true.to_variant());
            weapon.add_child(&marker);
            marker.upcast()
        });
        if mark.has_meta("aw_fore_end") {
            mark.set_transform(Transform3D::new(
                Basis::IDENTITY,
                weapon.get_transform().affine_inverse() * point,
            ));
        }
    }
    if HOLD.own(model) & 2 != 0 {
        model.call("_support_changed", &[]);
        return;
    }
    let hands = art.get("hands").to::<i64>();
    let pose = art.get("pose").to::<StringName>();
    let two =
        point.is_finite() && (hands == 2 || hands == 0 && (pose == "rifle" || pose == "heavy"));
    model.set("_two_art", &two.to_variant());
    ticks::lost(model);
    if !model.get("_tick_wanted").booleanize() {
        aw_hold::rest(model);
    }
}

pub(super) fn shadows(model: &mut Model) {
    if FIT.own(model) & 4 != 0 {
        model.call("_apply_shadows", &[]);
        return;
    }
    let Some(holder) = node(model, "_holder") else {
        return;
    };
    let shadow = i64::from(model.get("cast_shadow").booleanize());
    for node in holder
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        mesh.set("cast_shadow", &shadow.to_variant());
    }
}

fn motion(model: &mut Model, art: &Obj) {
    if MODEL.own(model) & 512 != 0 {
        model.call("_cache_motion", &[]);
        return;
    }
    let rest = rest(model, art);
    model.set("_rest_native", &rest.to_variant());
    model.set(
        "_muzzle_native",
        &world_shot::local_muzzle(model, art).to_variant(),
    );
    let mut offset = art.get("sprint_world_offset").to::<Vector3>();
    let mut turn = art.get("sprint_world_rotation").to::<Vector3>();
    if HOLD.own(model) & 4 != 0 {
        let keys = model.call("_sprint_world", &[]).to::<Array<Vector3>>();
        offset = keys.at(0);
        turn = keys.at(1);
    } else {
        if !offset.is_finite() {
            offset = Vector3::ZERO;
        }
        if !turn.is_finite() {
            turn = match art.get("pose").stringify().to_string().as_str() {
                "pistol" => Vector3::new(30., 15., 0.),
                "melee" | "thrown" => Vector3::new(-15., 0., 0.),
                _ => Vector3::new(12., 20., 0.),
            };
        }
    }
    model.set("_sprint_offset_native", &offset.to_variant());
    model.set("_sprint_rotation_native", &turn.to_variant());
    let round = model.call("_carries_round", &[]);
    model.set("_round_native", &round);
}

fn clear(model: &mut Model) {
    if MODEL.own(model) & 8 != 0 {
        model.call("_clear_models", &[]);
        return;
    }
    watched::close(model);
    for key in ["_round", "_seated", "_weapon"] {
        if let Some(mut old) = node(model, key).filter(Gd::is_instance_valid) {
            old.queue_free();
        }
        model.set(key, &Variant::nil());
    }
    let mut attachments = model.get("_attachments").to::<Array<Gd<Node3D>>>();
    for mut old in attachments.iter_shared() {
        if old.is_instance_valid() {
            old.queue_free();
        }
    }
    attachments.clear();
    model.set("_mag", &Variant::nil());
    model.set("_mag_own", &false.to_variant());
    model.set("_dressed", &VarDictionary::new().to_variant());
    model.set("_fitting", &Variant::nil());
    model.set("_fit_code", &(-1i64).to_variant());
    model.set("_kick", &0.0f64.to_variant());
    model.set("_action", &1.0f64.to_variant());
}

fn build(model: &mut Model, art: &Obj) -> bool {
    if MODEL.own(model) & 32 != 0 {
        return model
            .call("_build_model", &vslice![art])
            .try_to::<Obj>()
            .is_ok_and(|res| res.get("ok").booleanize());
    }
    let start = Time::singleton().get_ticks_usec();
    let path = art.get("model_path");
    let spare = spare(&path, false);
    let used = spare.is_some();
    let Some(mut weapon) = spare.or_else(|| cache(&path)) else {
        charge(start);
        return false;
    };
    let Some(mut holder) = node(model, "_holder") else {
        return false;
    };
    model.set("_weapon", &weapon.to_variant());
    weapon.set_name("Weapon");
    holder.add_child(&weapon);
    let mut attachments = model.get("_attachments").to::<Array<Gd<Node3D>>>();
    if let Some(mut dress) = script(DRESS)
        && let Ok(parts) = dress
            .call("art_parts", &vslice![art, holder])
            .try_to::<Array<Gd<Node3D>>>()
    {
        for part in parts.iter_shared() {
            attachments.push(&part);
        }
    }
    let scope = art.get("world_scope");
    if !scope.to::<VarDictionary>().is_empty()
        && DisplayServer::singleton().get_name() != "headless"
        && let Some(mut housing) = script(HOUSING)
        && let Ok(mut node) = housing.call("build", &[scope]).try_to::<Model>()
    {
        node.set_transform(weapon.get_transform() * node.get_transform());
        holder.add_child(&node);
        attachments.push(&node);
    }
    model.call("_build_seated", &vslice![art]);
    shadows(model);
    model.call("_apply_matte", &vslice![art]);
    let point = support_point(model, art);
    model.set("_support_local", &point.to_variant());
    motion(model, art);
    support(model, art, point);
    if !used {
        charge(start);
    }
    true
}

fn build_noted(model: &mut Model, art: &Obj) -> bool {
    if MODEL.own(model) & 16 != 0 {
        return model
            .call("_build_noted", &vslice![art])
            .try_to::<Obj>()
            .is_ok_and(|res| res.get("ok").booleanize());
    }
    let built = build(model, art);
    model.set("_late_failed", &(!built).to_variant());
    ticks::run_stopped(model);
    built
}

fn defer(model: &mut Model) {
    if MODEL.own(model) & 128 != 0 {
        model.call("_defer_build", &[]);
        return;
    }
    model.set("_deferred", &true.to_variant());
    ticks::run_stopped(model);
}

fn assign(model: &mut Model, art: Option<&Obj>) {
    let changed = model.callable("_on_art_changed");
    if let Ok(mut old) = model.get("_art").try_to::<Obj>()
        && old.is_connected("changed", &changed)
    {
        old.disconnect("changed", &changed);
    }
    model.set("_art", &art.to_variant());
    if let Some(art) = art {
        art.clone().connect("changed", &changed);
    }
}

pub(super) fn equip(model: &mut Obj, art: Option<Obj>) {
    if !MODEL.extends(model) || MODEL.own(model) & 1 != 0 {
        model.call("equip", &vslice![art]);
        return;
    }
    if let Ok(mut gun) = model.clone().try_cast::<Node3D>() {
        stock(&mut gun, art);
    }
}

fn stock(model: &mut Model, art: Option<Obj>) -> bool {
    ticks::lost(model);
    if !model.get("_built").booleanize() {
        if MODEL.own(model) & 256 != 0 {
            model.call("_build", &[]);
        } else {
            let mut holder = Node3D::new_alloc();
            holder.set_name("Holder");
            model.set("_holder", &holder.to_variant());
            model.add_child(&holder);
            model.set("_built", &true.to_variant());
        }
    }
    let path = art
        .as_ref()
        .map_or_else(Variant::nil, |art| art.get("model_path"));
    let has = art.as_ref().is_some_and(|art| {
        if !ART.extends(art) || ART.own(art) & 1 != 0 {
            art.clone().call("has_model", &[]).booleanize()
        } else {
            !path.to::<GString>().is_empty()
        }
    });
    if let Some(art) = art.as_ref()
        && art.get("id") == model.get("_id")
        && !model.get("_weapon").is_nil()
        && has
        && wait(model, &path)
    {
        assign(model, Some(art));
        model.set("_late_wait", &pending().to_variant());
        model.set("_late_failed", &false.to_variant());
        model.set("_replace_kept", &true.to_variant());
        defer(model);
        return true;
    }
    model.set("_replace_kept", &false.to_variant());
    clear(model);
    model.set("_deferred", &false.to_variant());
    model.set("_late_wait", &false.to_variant());
    assign(model, art.as_ref());
    let Some(art) = art else {
        model.set("_id", &StringName::default().to_variant());
        return false;
    };
    let id = art.get("id");
    if id != model.get("_id") {
        model.set("_seated_in", &true.to_variant());
    }
    model.set("_id", &id);
    initial(model, &art);
    if !has {
        return true;
    }
    model.set("_late_wait", &pending().to_variant());
    model.set("_late_failed", &false.to_variant());
    if wait(model, &path) {
        defer(model);
        return true;
    }
    build_noted(model, &art)
}

pub(crate) fn deferred(model: &mut Model) {
    if !MODEL.extends(model) || MODEL.own(model) & 2 != 0 {
        model.call("_build_deferred", &[]);
        return;
    }
    if !ready(model) {
        return;
    }
    model.set("_deferred", &false.to_variant());
    let Ok(art) = model.get("_art").try_to::<Obj>() else {
        return;
    };
    if !model.get("_built").booleanize() {
        return;
    }
    let fit = model.get("_fitting").try_to::<Obj>().ok();
    if model.get("_replace_kept").booleanize() {
        model.set("_replace_kept", &false.to_variant());
        clear(model);
        initial(model, &art);
    }
    build_noted(model, &art);
    if fit.is_some() {
        aw_dress::set(model.upcast_mut(), fit, true);
    }
}

pub(crate) fn late(model: &mut Model) {
    if !MODEL.extends(model) || MODEL.own(model) & 4 != 0 {
        model.call("_finish_late_mount", &[]);
        return;
    }
    model.set("_late_wait", &false.to_variant());
    let Ok(art) = model.get("_art").try_to::<Obj>() else {
        return;
    };
    let id = art.get("id").to::<StringName>();
    let next = script(TABLE)
        .and_then(|mut table| table.call("get_art", &vslice![id]).try_to::<Obj>().ok())
        .filter(|row| row.get("model_path") != art.get("model_path"));
    if next.is_some() {
        equip(model.upcast_mut(), next);
    } else if model.get("_late_failed").booleanize() {
        model.set("_deferred", &true.to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_support_for(mut model: Model, art: Obj) -> Vector3 {
        support_point(&mut model, &art)
    }
    #[func]
    fn aw_support_changed(mut model: Model) {
        if let Ok(art) = model.get("_art").try_to::<Obj>() {
            let point = model.get("_support_local").to::<Vector3>();
            support(&mut model, &art, point);
        }
    }
    #[func]
    fn aw_shadows(mut model: Model) {
        shadows(&mut model)
    }
    #[func]
    fn aw_motion(mut model: Model) {
        if let Ok(art) = model.get("_art").try_to::<Obj>() {
            motion(&mut model, &art)
        }
    }
    #[func]
    fn aw_clear_models(mut model: Model) {
        clear(&mut model)
    }
    #[func]
    fn aw_deferred(mut model: Model) {
        deferred(&mut model)
    }
    #[func]
    fn aw_late(mut model: Model) {
        late(&mut model)
    }
    #[func]
    fn aw_equip(mut model: Model, art: Option<Obj>) -> Option<Obj> {
        let path = art
            .as_ref()
            .map_or_else(Variant::nil, |art| art.get("model_path"));
        let empty = art.is_none();
        let ok = stock(&mut model, art);
        let mut result = script(RESULT)?;
        if ok {
            result.call("success", &[Variant::nil()]).try_to().ok()
        } else if empty {
            result
                .call("fail", &vslice!["invalid", "No art to equip."])
                .try_to()
                .ok()
        } else {
            result
                .call(
                    "fail",
                    &vslice!["io", "No model loads for this weapon.", path],
                )
                .try_to()
                .ok()
        }
    }
}
