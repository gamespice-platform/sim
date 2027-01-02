//! Staged first-person model preparation, retaining the four mesh jobs' frame budgets.
use super::{AW, GSSimRigHooks, Model, Obj, empty, first, script};
use crate::gs_weapon::{hand_cache, materials, prop};
use godot::prelude::*;
const CACHE: &str = "res://addons/fc_weapons/art/aw_model_cache.gd";
const PARTS: &str = "res://addons/fc_weapons/view/aw_reload_parts.gd";
const VIEW: &str = "res://addons/fc_weapons/view/aw_view_model.gd";

fn load(path: &Variant, reading: bool) -> bool {
    let Some(mut cache) = script(CACHE) else {
        return false;
    };
    cache
        .call(
            if reading { "reading" } else { "request" },
            std::slice::from_ref(path),
        )
        .booleanize()
}
fn queue(view: &mut Obj) -> bool {
    let Some(mut class) = script(VIEW) else {
        return false;
    };
    if class.get("_parts_warmed").booleanize() {
        return false;
    }
    let Some(mut parts) = script(PARTS) else {
        return false;
    };
    class.set("_parts_warmed", &true.to_variant());
    let mut names = varray![
        &StringName::from("kind_plain"),
        &StringName::from("kind_plain_view"),
        &StringName::from("kind_glow"),
        &StringName::from("kind_glow_view")
    ];
    for name in parts.call("part_names", &[]).to::<VarArray>().iter_shared() {
        names.push(&name);
    }
    view.set("_parts_left", &names.to_variant());
    true
}
fn part(view: &mut Obj, id: StringName) {
    let name = id.to_string();
    let held = view.get("_kinds_held");
    let node = match name.as_str() {
        "kind_plain" | "kind_glow" => {
            if let Some(mut parts) = script(PARTS) {
                let material = parts.call("material_kind", vslice![name == "kind_glow"]);
                held.call("append", &[material]);
            }
            return;
        }
        "kind_plain_view" | "kind_glow_view" => script(PARTS).and_then(|mut parts| {
            parts
                .call("sample", &[held.call("back", &[])])
                .try_to::<Model>()
                .ok()
        }),
        _ => prop::build(id, false),
    };
    if let Some(node) = node {
        materials::on_top(view, node.clone().upcast(), false);
        node.free();
    }
    if view.get("_parts_left").to::<VarArray>().is_empty() {
        held.call("clear", &[]);
    }
}
fn all(view: &mut Obj) {
    queue(view);
    let mut parts = view.get("_parts_left").to::<VarArray>();
    while !parts.is_empty() {
        part(view, parts.remove(0).to());
    }
}
fn head(view: &mut Obj, art: Option<Obj>) -> bool {
    if let Some(result) = first(view, art, false, false)
        && result.get("ok").booleanize()
        && !result.get("_value").is_nil()
    {
        view.set("_prewarm_stage", &0i64.to_variant());
        return true;
    }
    empty(view, false);
    all(view);
    false
}
pub(crate) fn begin(view: &mut Obj, art: Option<Obj>) -> bool {
    view.set("_prewarm_stage", &(-1i64).to_variant());
    view.set("_prewarm_art", &Variant::nil());
    view.get("_slices").call("reset", &[]);
    if !view.get("_parts_left").to::<VarArray>().is_empty() {
        all(view);
    }
    if let Some(art) = art.as_ref()
        && !art.get("model_path").to::<GString>().is_empty()
        && load(&art.get("model_path"), false)
    {
        view.set("_prewarm_art", &art.to_variant());
        view.set("_prewarm_stage", &(-2i64).to_variant());
        return true;
    }
    head(view, art)
}
pub(crate) fn step(view: &mut Obj) -> bool {
    let mut parts = view.get("_parts_left").to::<VarArray>();
    if !parts.is_empty() {
        if parts.at(0).to::<StringName>() == "rocket"
            && let Some(cls) = script(PARTS)
        {
            let path = cls.get("ROCKET_MODEL");
            if load(&path, false) && load(&path, true) {
                return true;
            }
        }
        part(view, parts.remove(0).to());
        return !parts.is_empty();
    }
    let stage = view.get("_prewarm_stage").to::<i64>();
    if stage == -2
        && let Ok(art) = view.get("_prewarm_art").try_to::<Obj>()
    {
        if load(&art.get("model_path"), true) {
            return true;
        }
        view.set("_prewarm_art", &Variant::nil());
        return head(view, Some(art));
    }
    let Ok(art) = view.get("_art").try_to::<Obj>() else {
        view.set("_prewarm_stage", &(-1i64).to_variant());
        return false;
    };
    if stage < 0 {
        view.set("_prewarm_stage", &(-1i64).to_variant());
        return false;
    }
    let job = match stage {
        2 => "fit",
        3 => "cut",
        6 => "reach",
        9 => "carve",
        _ => "",
    };
    if !job.is_empty() {
        if !view
            .get("_slices")
            .call(job, vslice![*view, art])
            .booleanize()
        {
            return true;
        }
    } else if AW.own(view) & 4 != 0 {
        view.call("_equip_stage", vslice![art, stage]);
    } else {
        super::stage_view(view, &art, stage);
    }
    if stage < 9 {
        view.set("_prewarm_stage", &(stage + 1).to_variant());
        return true;
    }
    view.set("_prewarm_stage", &(-1i64).to_variant());
    let model_ready_now = view.get("_id");
    let model_ready_value = view.get("_weapon");
    view.emit_signal("model_ready", &[model_ready_now, model_ready_value]);
    hand_cache::keep(view);
    empty(view, false);
    queue(view)
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn warm_begin(mut view: Obj, art: Option<Obj>) -> bool {
        begin(&mut view, art)
    }
    #[func]
    fn warm_step(mut view: Obj) -> bool {
        step(&mut view)
    }
    #[func]
    fn warm_model(mut view: Obj, art: Option<Obj>) {
        view.set("_prewarming", &true.to_variant());
        super::equip(&mut view, art, false);
        view.set("_prewarming", &false.to_variant());
        hand_cache::keep(&mut view);
        empty(&mut view, false);
        all(&mut view);
    }
    #[func]
    fn warm_stage(mut view: Obj, art: Obj, stage: i64) {
        super::stage_view(&mut view, &art, stage);
    }
}
