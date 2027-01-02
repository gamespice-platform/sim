//! First-person model changes and the corresponding Zee watched model.
pub(crate) mod warm;
use super::{aw_build, aw_dress, rig_hooks::GSSimRigHooks, zee};
use crate::stock::Stock;
use godot::classes::{ProjectSettings, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
static AW: Stock = Stock::new(
    "aw_view_model.gd",
    &[
        "equip",
        "_equip_head",
        "_equip_stage",
        "_finish_late_art",
        "_clear_models",
        "_end_sequence",
        "_dress",
        "clear",
    ],
);
static ZEE: Stock = Stock::new(
    "zee_view_model.gd",
    &["equip", "_clear_models", "_end_sequence", "_dress", "clear"],
);
static WORLD: Stock = Stock::new(
    "zee_world_model.gd",
    &[
        "equip",
        "_clear_models",
        "_rest",
        "_build",
        "_support_point_for",
    ],
);
static SCALE: Stock = Stock::new("zee_art_provider.gd", &["pose_world_factor"]);
static PROVIDER: Stock = Stock::new(
    "zee_art_provider.gd",
    &["sprint_view", "sprint_bob", "instantiate"],
);
const RESULT: &str = "res://addons/gs_core/core/gs_result.gd";
pub(super) const AW_POSE: &str = "res://addons/fc_weapons/view/aw_weapon_pose.gd";
pub(super) const ZEE_POSE: &str = "res://addons/zee_weapons/view/zee_weapon_pose.gd";
const AW_TABLE: &str = "res://addons/fc_weapons/art/aw_weapon_art_table.gd";
const ZEE_LATE: &str = "res://addons/zee_weapons/view/zee_late_model.gd";
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}

fn success(value: Variant) -> Option<Obj> {
    script(RESULT)?.call("success", &[value]).try_to().ok()
}
fn failure(art: Option<&Obj>, zee: bool) -> Option<Obj> {
    let mut result = script(RESULT)?;
    if let Some(art) = art {
        let id = art.get("id").to::<StringName>();
        let message = if zee {
            format!("No model for {id}.")
        } else {
            format!("No model loads for {id}.")
        };
        return result
            .call("fail", vslice!["io", message, art.get("model_path")])
            .try_to()
            .ok();
    }
    result
        .call("fail", vslice!["invalid", "No art to equip."])
        .try_to()
        .ok()
}

fn empty(view: &mut Obj, zee: bool) {
    clear(view, zee);
    view.set("_art", &Variant::nil());
    view.set("_id", &StringName::default().to_variant());
    view.set("_muzzle", &Vector3::ZERO.to_variant());
}

pub(crate) fn clear(view: &mut Obj, zee: bool) {
    let custom = if zee {
        ZEE.own(view) & 2 != 0
    } else {
        AW.own(view) & 16 != 0
    };
    if custom {
        view.call("_clear_models", &[]);
        return;
    }
    if !zee {
        super::reload::forget(view);
        if !view.get("_build_key").to::<GString>().is_empty() && !view.get("_weapon").is_nil() {
            super::hand_cache::stow(view);
        }
        view.set("_build_key", &GString::new().to_variant());
        view.set("_worn_key", &GString::new().to_variant());
        view.set("_scope_glass", &Variant::nil());
    }
    for key in ["_weapon", "_magazine", "_sight", "_belt"] {
        if key != "_belt"
            && let Some(mut node) = view
                .get(key)
                .try_to::<Gd<Node>>()
                .ok()
                .filter(Gd::is_instance_valid)
        {
            node.queue_free();
        }
        view.set(key, &Variant::nil());
    }
    let mut parts = view.get("_attachments").to::<Array<Gd<Node3D>>>();
    for mut part in parts.iter_shared() {
        if part.is_instance_valid() {
            part.queue_free();
        }
    }
    parts.clear();
    view.set("_sight_line", &VarDictionary::new().to_variant());
    view.set("_dressed", &VarDictionary::new().to_variant());
    view.set("_fitting", &Variant::nil());
}

pub(crate) fn constant(path: &str, name: &str) -> Variant {
    let mut script = script(path);
    while let Some(base) = script {
        if let Some(value) = base.get_script_constant_map().get(name) {
            return value;
        }
        script = base.get_base_script();
    }
    Variant::nil()
}

fn sprint_bob(stance: &StringName) -> Vector2 {
    match stance.to_string().as_str() {
        "pistol" => Vector2::new(2.2, 3.0),
        "melee" | "thrown" => Vector2::new(1.8, 2.0),
        "heavy" => Vector2::new(2.6, 5.0),
        _ => Vector2::new(2.6, 4.0),
    }
}
fn pump(stance: &StringName) -> Vector3 {
    if *stance == "melee" || *stance == "thrown" {
        Vector3::new(0.0, 0.03, 0.06)
    } else {
        Vector3::ZERO
    }
}
fn ready(tunables: &mut Obj, stance: &StringName) {
    let blade = *stance == "melee";
    tunables.set(
        "ready_offset",
        &if blade {
            Vector3::new(0.01, 0.02, -0.03)
        } else {
            Vector3::ZERO
        }
        .to_variant(),
    );
    tunables.set(
        "ready_rotation",
        &if blade {
            Vector3::new(-16.0, -9.0, 8.0)
        } else {
            Vector3::ZERO
        }
        .to_variant(),
    );
    tunables.set(
        "ready_breath",
        &if blade { 3.0f64 } else { 1.0 }.to_variant(),
    );
}
fn pose(view: &mut Obj, art: &Obj, zee: bool) -> Option<()> {
    let mut pose = view.get("_pose").try_to::<Obj>().ok()?;
    let mut tunables = pose.get("tunables").try_to::<Obj>().ok()?;
    let mut holder = view.get("_holder").try_to::<Model>().ok()?;
    let mut aim = view.get("_aim_node").try_to::<Model>().ok()?;
    let id = art.get("id");
    let stance = art.get("pose").to::<StringName>();
    view.set("_id", &id);
    pose.set("weight", &art.get("weight"));
    pose.set("rules", &view.get("feel_rules"));
    pose.set("feel", &view.get("feel").to::<f64>().max(0.0).to_variant());
    let draw = art.get("draw_keys");
    let own = !draw.call("is_empty", &[]).booleanize();
    let default = if zee { ZEE_POSE } else { AW_POSE };
    tunables.set(
        "draw_keys",
        &if own {
            draw.clone()
        } else {
            constant(default, "DRAW_KEYS")
        },
    );
    if !zee {
        tunables.set(
            "holster_keys",
            &if own {
                draw
            } else {
                constant(default, "HOLSTER_KEYS")
            },
        );
    }
    tunables.set("reload_keys", &super::reload::keys(view, zee));
    let provider = if zee {
        Some(view.get("art_provider").try_to::<Obj>().ok()?)
    } else {
        None
    };
    let authored = provider.as_ref().map_or(0, |provider| {
        if PROVIDER.extends(provider) {
            PROVIDER.own(provider)
        } else {
            u32::MAX
        }
    });
    let (off, rotation) = if authored & 1 != 0 {
        let mut provider = provider.clone()?;
        let values = provider
            .call("sprint_view", vslice![stance])
            .to::<VarArray>();
        (values.at(0).to(), values.at(1).to())
    } else if zee {
        zee::sprint(&stance.to_string())
    } else {
        super::sprint_carry(&stance.to_string())
    };
    for (field, fallback) in [("sprint_offset", off), ("sprint_rotation", rotation)] {
        let custom = art.get(field).to::<Vector3>();
        tunables.set(
            field,
            &if custom.is_finite() { custom } else { fallback }.to_variant(),
        );
    }
    let bob: Vector2 = if authored & 2 != 0 {
        provider?.call("sprint_bob", vslice![stance]).to()
    } else {
        sprint_bob(&stance)
    };
    tunables.set("sprint_bob", &bob.x.to_variant());
    tunables.set("sprint_bob_roll", &bob.y.to_variant());
    if !zee {
        tunables.set("sprint_pump", &pump(&stance).to_variant());
        ready(&mut tunables, &stance);
    }
    view.set("_reload_fraction", &0.0f64.to_variant());
    let held = super::appearance::transform(art, "view", zee);
    holder.set_transform(held);
    pose.set("pivot", &held.origin.to_variant());
    pose.set("aim_shift", &Vector3::ZERO.to_variant());
    view.set("_aim_fraction", &0.0f64.to_variant());
    aim.set_transform(Transform3D::IDENTITY);
    if !zee {
        view.set("_zoom_level", &0i64.to_variant());
    }
    if let Ok(mut arms) = view.get("_arms").try_to::<Obj>() {
        super::hand_setup::arm_pose(&mut arms, stance, zee, false);
    }
    Some(())
}

#[cfg(feature = "present")]
static PIN: Stock = Stock::new("aw_grenade_pin.gd", &["bind", "reset"]);
#[cfg(feature = "present")]
fn pin_parts(pin: &Obj, weapon: Option<Model>, stock: bool) -> bool {
    if !stock && (!PIN.extends(pin) || PIN.own(pin) != 0) {
        return false;
    }
    let Ok(mut native) = pin
        .get("_native")
        .try_to::<Gd<crate::grenade_pin::GSSimGrenadePin>>()
    else {
        return false;
    };
    let reset = weapon.is_some() && PIN.own(pin) & 2 != 0;
    native.bind_mut().bind_model(weapon);
    if reset {
        pin.clone().call("reset", &[]);
    }
    true
}
fn bind_pin(view: &mut Obj, art: &Obj) {
    if let Ok(mut pin) = view.get("_pin").try_to::<Obj>() {
        let weapon = if art.get("pose").to::<StringName>() == "thrown" {
            view.get("_weapon")
        } else {
            Variant::nil()
        };
        #[cfg(feature = "present")]
        if pin_parts(&pin, weapon.try_to().ok(), false) {
            return;
        }
        pin.call("bind", &[weapon]);
    }
}

fn first(view: &mut Obj, art: Option<Obj>, reuse: bool, zee: bool) -> Option<Obj> {
    if !zee && AW.own(view) & 2 != 0 {
        return view.call("_equip_head", vslice![art, reuse]).try_to().ok();
    }
    super::hand_setup::structure(view, zee);
    let Some(art) = art else {
        let custom = if zee {
            ZEE.own(view) & 16 != 0
        } else {
            AW.own(view) & 128 != 0
        };
        if custom {
            view.call("clear", &[]);
        } else {
            empty(view, zee);
        }
        return failure(None, zee);
    };
    clear(view, zee);
    if zee {
        zee::end_sequence(view);
    } else {
        super::reload::end(view);
    }
    view.set("_source_art", &art.to_variant());
    let rules = view.get("ads_rules").try_to::<Obj>().ok();
    let lens = if zee {
        Vector2::new(
            90.0,
            view.clone().try_cast::<Node3D>().ok()?.get_position().z,
        )
    } else {
        super::hand_setup::lens(view)
    };
    let art = super::hip::sized(&art, rules, lens.y, lens.x, zee)?;
    view.set("_art", &art.to_variant());
    if !zee {
        view.set("_worked", &art.get("cycle_node"));
        super::materials::tints(view, &art);
    }
    pose(view, &art, zee)?;
    let path = art.get("model_path");
    if path.to::<GString>().is_empty() {
        view.set("_muzzle", &Vector3::ZERO.to_variant());
        super::reach::reach(view, &art, zee);
        let model_ready = view.get("_id");
        view.emit_signal("model_ready", &[model_ready, Variant::nil()]);
        return success(Variant::nil());
    }
    if !zee {
        let reused = if reuse && view.get("cache_equips").booleanize() {
            let key = super::hand_cache::key(view, &art);
            super::hand_cache::unstow(view, key)
        } else {
            false
        };
        view.set("_reused", &reused.to_variant());
        if reused {
            super::mount::show(view, false);
            bind_pin(view, &art);
            return success(view.get("_weapon"));
        }
    }
    let weapon = if zee {
        zee_model(view, &path)
    } else {
        aw_build::cache(&path)
    };
    let Some(mut weapon) = weapon else {
        if zee {
            retry(view, &art);
        }
        return failure(Some(&art), zee);
    };
    view.set("_weapon", &weapon.to_variant());
    weapon.set_name("Weapon");
    if zee {
        ensure(&weapon, &art);
    } else {
        super::hand_setup::drop_parts(view, &art);
        bind_pin(view, &art);
    }
    let mut holder = view.get("_holder").to::<Model>();
    holder.add_child(&weapon);
    super::materials::on_top(view, weapon.clone().upcast(), zee);
    success(weapon.to_variant())
}

pub(super) fn zee_model(view: &Obj, path: &Variant) -> Option<Model> {
    let mut provider = view.get("art_provider").try_to::<Obj>().ok()?;
    if !PROVIDER.extends(&provider) || PROVIDER.own(&provider) & 4 != 0 {
        return provider
            .call("instantiate", std::slice::from_ref(path))
            .try_to()
            .ok();
    }
    super::model_cache::instance(path, true)
}
fn ensure(weapon: &Model, art: &Obj) {
    super::mount::sockets(weapon, art);
}
fn retry(view: &Obj, art: &Obj) {
    if let Some(mut late) = script(ZEE_LATE) {
        late.call("again", vslice![*view, *art]);
    }
}

fn add_art(view: &mut Obj, art: &Obj, zee: bool, world: bool) {
    let Ok(mut holder) = view.get("_holder").try_to::<Model>() else {
        return;
    };
    let mut parts = view.get("_attachments").to::<Array<Gd<Node3D>>>();
    for part in super::mount::parts(art, &mut holder, zee).iter_shared() {
        if !world {
            super::materials::on_top(view, part.clone().upcast(), zee);
        }
        parts.push(&part);
    }
}

fn model_stage(view: &mut Obj, art: &Obj, zee: bool) {
    if zee && ZEE.own(view) & 8 != 0 || !zee && AW.own(view) & 64 != 0 {
        view.call("_dress", &[]);
    } else if zee {
        let state = zee::dress::dress(
            view.get("_weapon").try_to().ok(),
            view.get("_fitting").try_to().ok(),
            art.get("model_forward").to(),
            view.get("_dressed").to(),
        );
        view.set("_dressed", &state.to_variant());
    } else {
        let state = aw_dress::apply(
            view.get("_weapon").try_to().ok(),
            view.get("_fitting").try_to().ok(),
            art.get("model_forward").to(),
            view.get("_dressed").to(),
        );
        view.set("_dressed", &state.to_variant());
        view.set("_worn_key", &GString::new().to_variant());
        super::hand_setup::forget(view);
        super::mount::show(view, false);
    }
    let muzzle = if zee {
        zee::dress::measure(view, art)
    } else {
        aw_dress::measure(view, art)
    };
    view.set("_muzzle", &muzzle.to_variant());
    super::belt::build(view, art, zee);
}

fn stage_view(view: &mut Obj, art: &Obj, stage: i64) {
    match stage {
        0 => model_stage(view, art, false),
        1 => {
            super::reload::loaded(view, art);
        }
        2 => {
            super::sight_fit::line(view, art, false);
        }
        3 => {
            super::sight_fit::cut(view, art, false);
        }
        4 => super::hand_setup::magazine(view, art, false),
        5 => super::mount::first(view, art),
        6 => {
            if let Ok(holder) = view.get("_holder").try_to::<Model>() {
                let weapon = view.get("_weapon").try_to::<Model>().ok();
                super::reach::measure(art, weapon.as_ref(), &holder, false);
            }
        }
        7 => {
            if let Ok(weapon) = view.get("_weapon").try_to::<Gd<Node>>() {
                super::glove::surfaces(weapon, false);
            }
        }
        8 => {
            super::reach::reach(view, art, false);
        }
        9 => {
            super::carve::held(view, art);
        }
        _ => {}
    }
}
fn complete(view: &mut Obj, art: &Obj, zee: bool) {
    if zee {
        model_stage(view, art, true);
        super::sight_fit::sight(view, art, true);
        super::hand_setup::magazine(view, art, true);
        add_art(view, art, true, false);
        super::reach::reach(view, art, zee);
    } else if !view.get("_reused").booleanize() {
        let custom = AW.own(view) & 4 != 0;
        for stage in 0i64..10 {
            if custom {
                view.call("_equip_stage", vslice![*art, stage]);
                continue;
            }
            stage_view(view, art, stage);
        }
        super::hand_cache::note(view, art);
    }
    let model_ready_now = view.get("_id");
    let model_ready_value = view.get("_weapon");
    view.emit_signal("model_ready", &[model_ready_now, model_ready_value]);
}

fn stock(view: &mut Obj, art: Option<Obj>, zee: bool) -> Option<Obj> {
    if !zee {
        view.set("_late_art", &Variant::nil());
        super::hand_setup::forget(view);
    }
    let head = first(view, art.clone(), true, zee)?;
    let ok = head.get("ok").booleanize();
    if !zee
        && art.is_some()
        && ProjectSettings::singleton()
            .get_setting("gs_cloud/late_groups/pending")
            .booleanize()
    {
        view.set("_late_art", &art.to_variant());
        view.set("_late_failed", &(!ok).to_variant());
    }
    if !ok || head.get("_value").is_nil() {
        return Some(head);
    }
    complete(view, &view.get("_art").to(), zee);
    success(Variant::nil())
}

pub(crate) fn equip(view: &mut Obj, art: Option<Obj>, zee: bool) {
    let hooks = if zee { &ZEE } else { &AW };
    if !hooks.extends(view) || hooks.own(view) & 1 != 0 {
        view.call("equip", vslice![art]);
        return;
    }
    stock(view, art, zee);
}

fn world_build(view: &mut Obj) {
    if view.get("_built").booleanize() {
        return;
    }
    let Ok(mut model) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    let mut holder = Node3D::new_alloc();
    holder.set_name("Holder");
    model.add_child(&holder);
    view.set("_holder", &holder.to_variant());
    view.set("_built", &true.to_variant());
}
fn world_clear(view: &mut Obj) {
    if let Ok(mut watched) = view.get("_watched_mag").try_to::<Obj>() {
        static MAG: Stock = Stock::new("zee_watched_magazine.gd", &["hide"]);
        if MAG.own(&watched) != 0 {
            watched.call("hide", &[]);
        } else if let Ok(mut mag) = watched.get("_mag").try_to::<Model>() {
            mag.set_visible(false);
        }
    }
    if let Ok(mut weapon) = view.get("_weapon").try_to::<Model>() {
        weapon.queue_free();
    }
    let mut parts = view.get("_attachments").to::<Array<Model>>();
    for mut node in parts.iter_shared() {
        if node.is_instance_valid() {
            node.queue_free();
        }
    }
    parts.clear();
    view.set("_weapon", &Variant::nil());
    view.set("_dressed", &VarDictionary::new().to_variant());
    view.set("_fitting", &Variant::nil());
    view.set("_fit_code", &(-1i64).to_variant());
    view.set("_kick", &0.0f64.to_variant());
    view.set("_action", &1.0f64.to_variant());
}
fn factor(stance: &StringName) -> f64 {
    match stance.to_string().as_str() {
        "pistol" | "melee" | "thrown" => 1.0,
        "heavy" => 0.62,
        _ => 0.92,
    }
}
pub(super) fn world_rest(view: &Obj) -> Transform3D {
    let Ok(art) = view.get("_art").try_to::<Obj>() else {
        return Transform3D::IDENTITY;
    };
    let rest = super::appearance::transform(&art, "world", true);
    let pose = art.get("pose").to::<StringName>();
    let mut size = factor(&pose);
    if let Ok(mut provider) = view.get("art_provider").try_to::<Obj>()
        && (!SCALE.extends(&provider) || SCALE.own(&provider) != 0)
    {
        size = provider.call("pose_world_factor", vslice![pose]).to();
    }
    Transform3D::new(crate::weapon_fx::aim::scaled(rest.basis, size), rest.origin)
}
fn world_support(view: &Obj, art: &Obj) -> Vector3 {
    let at = art.get("support_grip").to::<Vector3>();
    if at.is_finite() {
        return at;
    }
    let (Ok(weapon), Ok(holder)) = (
        view.get("_weapon").try_to::<Model>(),
        view.get("_holder").try_to::<Model>(),
    ) else {
        return Vector3::INF;
    };
    let box_ = zee::dress::bounds(&weapon, &holder);
    if box_.size == Vector3::ZERO {
        return Vector3::INF;
    }
    let forward = art
        .get("model_forward")
        .to::<Vector3>()
        .normalized_or_zero();
    let (near, far) = zee::dress::ends(box_, forward);
    let centre = box_.center();
    let along = art.get("fore_along").to::<f64>() as f32;
    let mut point =
        centre - forward * centre.dot(forward) + forward * (near + (far - near) * along);
    point.y = box_.position.y + box_.size.y * art.get("fore_up").to::<f64>() as f32;
    point
}
fn watched(view: &mut Obj, art: Option<Obj>) -> Option<Obj> {
    let own = WORLD.own(view);
    if own & 8 != 0 {
        view.call("_build", &[]);
    } else {
        world_build(view);
    }
    if zee::world(view, 64) {
        zee::reset(view, true);
    } else {
        view.call("_reset_slot", &[]);
    }
    if own & 2 != 0 {
        view.call("_clear_models", &[]);
    } else {
        world_clear(view);
    }
    view.set("_art", &art.to_variant());
    let Some(art) = art else {
        view.set("_id", &StringName::default().to_variant());
        return failure(None, true);
    };
    view.set("_id", &art.get("id"));
    let mut holder = view.get("_holder").to::<Model>();
    holder.set_transform(if own & 4 != 0 {
        view.call("_rest", &[]).to()
    } else {
        world_rest(view)
    });
    view.set("_support_local", &Vector3::INF.to_variant());
    let path = art.get("model_path");
    if path.to::<GString>().is_empty() {
        return success(Variant::nil());
    }
    let Some(mut weapon) = zee_model(view, &path) else {
        retry(view, &art);
        return failure(Some(&art), true);
    };
    view.set("_weapon", &weapon.to_variant());
    weapon.set_name("Weapon");
    ensure(&weapon, &art);
    holder.add_child(&weapon);
    add_art(view, &art, true, true);
    zee::dress::shadows(view);
    let at = if own & 16 != 0 {
        view.call("_support_point_for", vslice![art])
    } else {
        world_support(view, &art).to_variant()
    };
    view.set("_support_local", &at);
    success(Variant::nil())
}

pub(crate) fn zee_world(view: &mut Obj, art: Option<Obj>) {
    if WORLD.extends(view) && WORLD.own(view) & 1 == 0 {
        watched(view, art);
    } else {
        view.call("equip", vslice![art]);
    }
}

pub(crate) fn late(view: &mut Model, art: Obj) {
    if !AW.extends(view) || AW.own(view) & 8 != 0 {
        view.call("_finish_late_art", vslice![art]);
        return;
    }
    let next = script(AW_TABLE)
        .and_then(|mut table| table.call("get_art", &[art.get("id")]).try_to::<Obj>().ok())
        .filter(|next| next.get("model_path") != art.get("model_path"));
    if next.is_some() || view.get("_late_failed").booleanize() {
        equip(&mut view.clone().upcast(), next.or(Some(art)), false);
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    #[cfg(feature = "present")]
    fn pin_parts(pin: Obj, weapon: Option<Model>) {
        pin_parts(&pin, weapon, true);
    }
    #[func]
    fn sprint_bob(stance: StringName) -> Vector2 {
        sprint_bob(&stance)
    }
    #[func]
    fn sprint_pump(stance: StringName) -> Vector3 {
        pump(&stance)
    }
    #[func]
    fn ready_hold(mut tunables: Obj, stance: StringName) {
        ready(&mut tunables, &stance)
    }
    #[func]
    fn view_equip(mut model: Obj, art: Option<Obj>, zee: bool) -> Option<Obj> {
        stock(&mut model, art, zee)
    }
    #[func]
    fn zee_world_build(mut view: Obj) {
        world_build(&mut view)
    }
    #[func]
    fn zee_world_clear(mut view: Obj) {
        world_clear(&mut view)
    }
    #[func]
    fn zee_world_rest(view: Obj) -> Transform3D {
        world_rest(&view)
    }
    #[func]
    fn zee_world_support(view: Obj, art: Obj) -> Vector3 {
        world_support(&view, &art)
    }
    #[func]
    fn zee_world_factor(pose: StringName) -> f64 {
        factor(&pose)
    }
    #[func]
    fn zee_world_equip(mut model: Obj, art: Option<Obj>) -> Option<Obj> {
        watched(&mut model, art)
    }
    #[func]
    fn clear_hand(mut view: Obj, zee: bool) {
        empty(&mut view, zee)
    }

    #[func]
    fn aw_equip_head(mut model: Obj, art: Option<Obj>, reuse: bool) -> Option<Obj> {
        let _entered = crate::stock::entered(&model, "_equip_head");
        first(&mut model, art, reuse, false)
    }
}
