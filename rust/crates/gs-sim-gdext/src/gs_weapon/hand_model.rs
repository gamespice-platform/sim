//! First-person model changes and the corresponding Zee watched model.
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
    ],
);
static ZEE: Stock = Stock::new(
    "zee_view_model.gd",
    &["equip", "_clear_models", "_end_sequence", "_dress"],
);
static WORLD: Stock = Stock::new("zee_world_model.gd", &["equip", "_clear_models", "_rest"]);
static PROVIDER: Stock = Stock::new(
    "zee_art_provider.gd",
    &["sprint_view", "sprint_bob", "instantiate"],
);
const RESULT: &str = "res://addons/gs_core/core/gs_result.gd";
const AW_POSE: &str = "res://addons/fc_weapons/view/aw_weapon_pose.gd";
const ZEE_POSE: &str = "res://addons/zee_weapons/view/zee_weapon_pose.gd";
const AW_HIP: &str = "res://addons/fc_weapons/view/aw_hip_hold.gd";
const ZEE_HIP: &str = "res://addons/zee_weapons/view/zee_hip_hold.gd";
const AW_TABLE: &str = "res://addons/fc_weapons/art/aw_weapon_art_table.gd";
const ZEE_CACHE: &str = "res://addons/zee_weapons/art/zee_model_cache.gd";
const ZEE_DRESS: &str = "res://addons/zee_weapons/view/zee_attachment_dress.gd";
const ZEE_LATE: &str = "res://addons/zee_weapons/view/zee_late_model.gd";
const AW_PARTS: &str = "res://addons/fc_weapons/view/aw_reload_parts.gd";
const ZEE_PARTS: &str = "res://addons/zee_weapons/view/zee_reload_parts.gd";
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
            .call("fail", &vslice!["io", message, art.get("model_path")])
            .try_to()
            .ok();
    }
    result
        .call("fail", &vslice!["invalid", "No art to equip."])
        .try_to()
        .ok()
}

fn clear(view: &mut Obj, zee: bool) {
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
        view.call("_forget_last_shot", &[]);
        if !view.get("_build_key").to::<GString>().is_empty() && !view.get("_weapon").is_nil() {
            view.call("_stow", &[]);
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

fn constant(path: &str, name: &str) -> Variant {
    let mut script = script(path);
    while let Some(base) = script {
        if let Some(value) = base.get_script_constant_map().get(name) {
            return value;
        }
        script = base.get_base_script();
    }
    Variant::nil()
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
    tunables.set("reload_keys", &view.call("_default_reload_keys", &[]));
    let mut provider = if zee {
        view.get("art_provider").try_to::<Obj>().ok()?
    } else {
        script(AW_TABLE)?.upcast()
    };
    let authored = zee && (!PROVIDER.extends(&provider) || PROVIDER.own(&provider) & 1 != 0);
    let (off, rotation) = if authored {
        let values = provider
            .call("sprint_view", &vslice![stance])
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
    let bob = provider
        .call("sprint_bob", &vslice![stance])
        .to::<Vector2>();
    tunables.set("sprint_bob", &bob.x.to_variant());
    tunables.set("sprint_bob_roll", &bob.y.to_variant());
    if !zee {
        tunables.set(
            "sprint_pump",
            &provider.call("sprint_pump", &vslice![stance]),
        );
        if let Some(mut ready) = script("res://addons/fc_weapons/view/aw_ready_hold.gd") {
            ready.call("apply", &vslice![tunables, stance]);
        }
    }
    view.set("_reload_fraction", &0.0f64.to_variant());
    let held = art.clone().call("view_transform", &[]).to::<Transform3D>();
    holder.set_transform(held);
    pose.set("pivot", &held.origin.to_variant());
    pose.set("aim_shift", &Vector3::ZERO.to_variant());
    view.set("_aim_fraction", &0.0f64.to_variant());
    aim.set_transform(Transform3D::IDENTITY);
    if !zee {
        view.set("_zoom_level", &0i64.to_variant());
    }
    if let Ok(mut arms) = view.get("_arms").try_to::<Obj>() {
        arms.call("set_pose", &vslice![stance]);
    }
    Some(())
}

fn bind_pin(view: &mut Obj, art: &Obj) {
    if let Ok(mut pin) = view.get("_pin").try_to::<Obj>() {
        let weapon = if art.get("pose").to::<StringName>() == "thrown" {
            view.get("_weapon")
        } else {
            Variant::nil()
        };
        pin.call("bind", &[weapon]);
    }
}

fn first(view: &mut Obj, art: Option<Obj>, reuse: bool, zee: bool) -> Option<Obj> {
    if !zee && AW.own(view) & 2 != 0 {
        return view.call("_equip_head", &vslice![art, reuse]).try_to().ok();
    }
    view.call("_build_structure", &[]);
    let Some(art) = art else {
        view.call("clear", &[]);
        return failure(None, zee);
    };
    clear(view, zee);
    if zee {
        zee::end_sequence(view);
    } else {
        view.call("_end_sequence", &[]);
    }
    view.set("_source_art", &art.to_variant());
    let rules = view.get("ads_rules");
    let mut fit = script(if zee { ZEE_HIP } else { AW_HIP })?;
    let sized = if zee {
        let depth = view.clone().try_cast::<Node3D>().ok()?.get_position().z;
        fit.call("sized", &vslice![art, rules, depth])
    } else {
        let lens = view.call("fit_lens", &[]).to::<Vector2>();
        fit.call("sized", &vslice![art, rules, lens.y, lens.x])
    };
    view.set("_art", &sized);
    let art = sized.try_to::<Obj>().ok()?;
    if !zee {
        view.set("_worked", &art.get("cycle_node"));
        view.call("_set_view_tints", &vslice![art]);
    }
    pose(view, &art, zee)?;
    let path = art.get("model_path");
    if path.to::<GString>().is_empty() {
        view.set("_muzzle", &Vector3::ZERO.to_variant());
        view.call("_reach_for", &vslice![art]);
        view.emit_signal("model_ready", &[view.get("_id"), Variant::nil()]);
        return success(Variant::nil());
    }
    if !zee {
        let reused = if reuse && view.get("cache_equips").booleanize() {
            let key = view.call("_equip_key", &vslice![art]);
            view.call("_unstow", &[key]).booleanize()
        } else {
            false
        };
        view.set("_reused", &reused.to_variant());
        if reused {
            view.call("_show_own_scope", &[]);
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
        view.call("_drop_parts", &vslice![art]);
        bind_pin(view, &art);
    }
    let mut holder = view.get("_holder").to::<Model>();
    holder.add_child(&weapon);
    view.call("_set_on_top", &vslice![weapon]);
    success(weapon.to_variant())
}

fn zee_model(view: &Obj, path: &Variant) -> Option<Model> {
    let mut provider = view.get("art_provider").try_to::<Obj>().ok()?;
    if !PROVIDER.extends(&provider) || PROVIDER.own(&provider) & 4 != 0 {
        return provider.call("instantiate", &[path.clone()]).try_to().ok();
    }
    script(ZEE_CACHE)?
        .call("instantiate", &[path.clone()])
        .try_to()
        .ok()
}
fn ensure(weapon: &Model, art: &Obj) {
    if let Some(mut dress) = script(ZEE_DRESS) {
        dress.call("ensure_sockets", &vslice![weapon, art]);
    }
}
fn retry(view: &Obj, art: &Obj) {
    if let Some(mut late) = script(ZEE_LATE) {
        late.call("again", &vslice![view, art]);
    }
}

fn magazine(view: &mut Obj, art: &Obj, zee: bool) {
    let path = art.get("magazine_path");
    let part = art.get("magazine_part");
    if path.to::<GString>().is_empty() && part.to::<StringName>().is_empty() {
        return;
    }
    let at = art.clone().call("magazine_transform", &[]);
    let item = if !path.to::<GString>().is_empty() {
        view.call("_add_part", &[path, at])
    } else {
        let Some(mut parts) = script(if zee { ZEE_PARTS } else { AW_PARTS }) else {
            return;
        };
        let piece = parts.call("build", &[part]);
        view.call("_add_built", &[piece, at])
    };
    view.set("_magazine", &item);
    if zee && let Ok(mut node) = item.try_to::<Model>() {
        node.set_visible(view.call("_magazine_at_rest", &[]).booleanize());
    }
}

fn add_art(view: &mut Obj, art: &Obj, zee: bool, world: bool) {
    let Some(mut dress) = script(if zee {
        ZEE_DRESS
    } else {
        "res://addons/fc_weapons/view/aw_attachment_dress.gd"
    }) else {
        return;
    };
    let holder = view.get("_holder");
    let mut parts = view.get("_attachments").to::<Array<Gd<Node3D>>>();
    for part in dress
        .call("art_parts", &vslice![art, holder])
        .to::<Array<Gd<Node3D>>>()
        .iter_shared()
    {
        if !world {
            view.call("_set_on_top", &vslice![part]);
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
        view.call("_forget_mesh_walks", &[]);
        view.call("_show_own_scope", &[]);
    }
    let muzzle = if zee {
        zee::dress::measure(view, art)
    } else {
        aw_dress::measure(view, art)
    };
    view.set("_muzzle", &muzzle.to_variant());
    view.call("_build_belt", &vslice![art]);
}

fn complete(view: &mut Obj, art: &Obj, zee: bool) {
    if zee {
        model_stage(view, art, true);
        view.call("_fit_sight", &vslice![art]);
        magazine(view, art, true);
        add_art(view, art, true, false);
        view.call("_reach_for", &vslice![art]);
    } else if !view.get("_reused").booleanize() {
        let custom = AW.own(view) & 4 != 0;
        for stage in 0i64..10 {
            if custom {
                view.call("_equip_stage", &vslice![art, stage]);
                continue;
            }
            match stage {
                0 => model_stage(view, art, false),
                1 => {
                    view.call("_build_loaded_round", &vslice![art]);
                }
                2 => {
                    view.call("_fit_sight_line", &vslice![art]);
                }
                3 => {
                    view.call("_cut_sight", &vslice![art]);
                }
                4 => magazine(view, art, false),
                8 => {
                    view.call("_reach_for", &vslice![art]);
                }
                9 => {
                    view.call("_carve_magazine", &vslice![art]);
                }
                _ => {
                    view.call("_equip_stage", &vslice![art, stage]);
                }
            }
        }
        view.call("_note_built", &vslice![art]);
    }
    view.emit_signal("model_ready", &[view.get("_id"), view.get("_weapon")]);
}

fn stock(view: &mut Obj, art: Option<Obj>, zee: bool) -> Option<Obj> {
    if !zee {
        view.set("_late_art", &Variant::nil());
        view.call("_forget_mesh_walks", &[]);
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

pub(super) fn equip(view: &mut Obj, art: Option<Obj>, zee: bool) {
    let hooks = if zee { &ZEE } else { &AW };
    if !hooks.extends(view) || hooks.own(view) & 1 != 0 {
        view.call("equip", &vslice![art]);
        return;
    }
    stock(view, art, zee);
}

fn watched(view: &mut Obj, art: Option<Obj>) -> Option<Obj> {
    view.call("_build", &[]);
    zee::reset(view, true);
    view.call("_clear_models", &[]);
    view.set("_art", &art.to_variant());
    let Some(art) = art else {
        view.set("_id", &StringName::default().to_variant());
        return failure(None, true);
    };
    view.set("_id", &art.get("id"));
    let mut holder = view.get("_holder").to::<Model>();
    holder.set_transform(view.call("_rest", &[]).to());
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
    view.call("_apply_shadows", &[]);
    let at = view.call("_support_point_for", &vslice![art]);
    view.set("_support_local", &at);
    success(Variant::nil())
}

pub(super) fn zee_world(view: &mut Obj, art: Option<Obj>) {
    if WORLD.extends(view) && WORLD.own(view) & 1 == 0 {
        watched(view, art);
    } else {
        view.call("equip", &vslice![art]);
    }
}

pub(crate) fn late(view: &mut Model, art: Obj) {
    if !AW.extends(view) || AW.own(view) & 8 != 0 {
        view.call("_finish_late_art", &vslice![art]);
        return;
    }
    let next = script(AW_TABLE)
        .and_then(|mut table| table.call("get_art", &[art.get("id")]).try_to::<Obj>().ok())
        .filter(|next| next.get("model_path") != art.get("model_path"));
    if next.is_some() || view.get("_late_failed").booleanize() {
        equip(view.upcast_mut(), next.or(Some(art)), false);
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn view_equip(mut model: Obj, art: Option<Obj>, zee: bool) -> Option<Obj> {
        stock(&mut model, art, zee)
    }
    #[func]
    fn zee_world_equip(mut model: Obj, art: Option<Obj>) -> Option<Obj> {
        watched(&mut model, art)
    }
    #[func]
    fn aw_equip_head(mut model: Obj, art: Option<Obj>, reuse: bool) -> Option<Obj> {
        first(&mut model, art, reuse, false)
    }
}
