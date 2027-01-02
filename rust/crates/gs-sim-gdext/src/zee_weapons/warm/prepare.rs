//! The loader owns a scene until it is collected. A view is built on the spare
//! only after the outstanding requests for its model and magazine are complete.
use super::{AnyArray, Node, Node3D, Script, Time, VIEW_MODEL};
use crate::gs_weapon::{hand_model, measure::job::GSSimSightJob, model_cache, zee};
use godot::classes::{Camera3D, MeshInstance3D, ResourceLoader, resource_loader::ThreadLoadStatus};
use godot::prelude::*;

type Warm = Gd<Node>;
type Obj = Gd<Object>;
const FIT: &str = "res://addons/zee_weapons/view/zee_sight_fit.gd";
const PARTS: &str = "res://addons/zee_weapons/view/zee_reload_parts.gd";
const DRAW: &str = "res://addons/gs_core/camera/gs_render_warmup.gd";

fn paths(art: &Obj) -> impl Iterator<Item = GString> {
    ["model_path", "magazine_path"]
        .into_iter()
        .map(move |key| art.get(key).to::<GString>())
        .filter(|path| !path.is_empty())
}

pub(super) fn request(warm: &Warm, arts: &AnyArray) {
    let Some(cache) = model_cache::class(true) else {
        return;
    };
    let mut pending = warm.get("_pending").to::<VarDictionary>();
    let mut loader = ResourceLoader::singleton();
    for art in arts.iter_shared().filter_map(|a| a.try_to::<Obj>().ok()) {
        for path in paths(&art) {
            let real = GString::from(&model_cache::locate(&cache, &path.to_string(), true));
            if pending.contains_key(&real) || loader.has_cached(&real) || !loader.exists(&real) {
                continue;
            }
            let status = loader.call("load_threaded_request", vslice![real, "", true]);
            if status.to::<i64>() == 0 {
                pending.set(&real, true);
            }
        }
    }
}

pub(super) fn ready(warm: &Warm, art: &Obj) -> bool {
    let mut pending = warm.get("_pending").to::<VarDictionary>();
    if pending.is_empty() {
        return true;
    }
    let Some(cache) = model_cache::class(true) else {
        return true;
    };
    let mut loader = ResourceLoader::singleton();
    for path in paths(art) {
        let real = GString::from(&model_cache::locate(&cache, &path.to_string(), true));
        if !pending.contains_key(&real) {
            continue;
        }
        let status = crate::threaded_load::status(&mut loader, &real);
        if status == ThreadLoadStatus::IN_PROGRESS {
            return false;
        }
        pending.remove(&real);
        if status == ThreadLoadStatus::LOADED {
            let held = crate::threaded_load::get(&mut loader, &real);
            warm.get("_held").call("append", vslice![held]);
        }
    }
    true
}

pub(super) fn cache(art: &Obj) -> i64 {
    let Some(mut cache) = model_cache::class(true) else {
        return 0;
    };
    paths(art)
        .filter(|path| model_cache::scene(&mut cache, path, true).is_some())
        .count() as i64
}

fn collect(root: Gd<Node>, rows: &mut VarArray) {
    let mut stack = vec![root];
    let mut add = |resource: Variant| {
        if !resource.is_nil() && !rows.contains(&resource) {
            rows.push(&resource);
        }
    };
    while let Some(mut node) = stack.pop() {
        stack.extend(node.get_children().iter_shared());
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
            && let Some(shape) = mesh.get_mesh()
        {
            add(shape.to_variant());
            for i in 0..shape.get_surface_count() {
                add(mesh.get_active_material(i).to_variant());
            }
        }
        if node.is_class("GeometryInstance3D") {
            add(node.get("material_override"));
            add(node.get("material_overlay"));
        }
        if node.is_class("MultiMeshInstance3D")
            && let Ok(multi) = node.get("multimesh").try_to::<Obj>()
            && !multi.get("mesh").is_nil()
        {
            add(multi.to_variant());
        }
        if node.is_class("GPUParticles3D") {
            add(node.get("process_material"));
            for i in 0..node.get("draw_passes").to::<i64>() {
                add(node.call("get_draw_pass_mesh", vslice![i]));
            }
        } else if node.is_class("CPUParticles3D") {
            add(node.get("mesh"));
        }
    }
}

fn parts(spare: &mut Obj, rows: &mut VarArray, draw: bool) {
    let Ok(mut model) = godot::tools::try_load::<Script>(VIEW_MODEL) else {
        return;
    };
    if model.get("_parts_warmed").booleanize() {
        return;
    }
    model.set("_parts_warmed", &true.to_variant());
    let Ok(mut parts) = godot::tools::try_load::<Script>(PARTS) else {
        return;
    };
    let Ok(nodes) = parts.call("build_all", &[]).try_to::<AnyArray>() else {
        return;
    };
    for node in nodes
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Node3D>>().ok())
    {
        zee::top_for_warm(spare, node.clone().upcast());
        if draw {
            collect(node.clone().upcast(), rows);
        }
        node.free();
    }
}

fn draw(warm: &mut Warm, rows: VarArray, play: bool) {
    if rows.is_empty() {
        return;
    }
    super::tick::add(warm, "handed", rows.len() as i64);
    if !play {
        let Ok(mut gate) = warm.get("_gate").try_to::<Obj>() else {
            return;
        };
        static GATE: crate::stock::Stock =
            crate::stock::Stock::new("gs_load_gate.gd", &["warm_up"]);
        if GATE.extends(&gate) && GATE.own(&gate) == 0 {
            let mut items = gate.get("_warm_extra").to::<VarArray>();
            for item in rows.iter_shared() {
                if !items.contains(&item) {
                    items.push(&item);
                }
            }
        } else {
            gate.call("warm_up", vslice![rows]);
        }
        return;
    }
    let Ok(mut camera) = warm.get("_camera").try_to::<Gd<Camera3D>>() else {
        return;
    };
    let Ok(mut class) = godot::tools::try_load::<Script>(DRAW) else {
        return;
    };
    let Ok(mut stage) = class.call("new", &[]).try_to::<Gd<Node>>() else {
        return;
    };
    stage.set_name("WeaponViewPlayWarm");
    stage.set("follow_camera", &true.to_variant());
    stage.set("budget_msec", &warm.get("play_slice_msec"));
    stage.set("dear_decay", &1.0f64.to_variant());
    stage.call("add_items", vslice![rows]);
    camera.add_child(&stage);
    stage.call("start", &[]);
    warm.set("_play_warm", &stage.to_variant());
}

fn queue(warm: &Warm, art: &Obj, pair: VarArray) {
    let mut jobs = warm.get("_jobs").to::<VarArray>();
    let key = pair.at(0);
    for row in jobs.iter_shared() {
        let entry = row.to::<VarArray>();
        if entry.at(0) == key {
            entry.at(2).to::<VarArray>().push(&art.to_variant());
            return;
        }
    }
    jobs.push(&varray![&key, &pair.at(1), &varray![art]].to_variant());
}

pub(super) fn build(warm: &mut Warm, art: Obj) {
    let Ok(mut spare) = warm.get("_spare").try_to::<Obj>() else {
        return;
    };
    let Ok(mut fit) = godot::tools::try_load::<Script>(FIT) else {
        return;
    };
    let started = Time::singleton().get_ticks_msec();
    let play =
        !warm.get("_holding").booleanize() && warm.get("_camera").try_to::<Gd<Camera3D>>().is_ok();
    let collect_items = play || warm.get("_gate_warms").booleanize();
    let mut items = VarArray::new();
    let job = fit.get("sight_job");
    fit.set("defer_measure", &job);
    hand_model::equip(&mut spare, Some(art.clone()), true);
    if collect_items {
        collect(spare.clone().cast::<Node>(), &mut items);
    }
    hand_model::clear(&mut spare, true);
    parts(&mut spare, &mut items, collect_items);
    draw(warm, items, play);
    fit.set("defer_measure", &false.to_variant());
    let deferred = fit.get("deferred").to::<VarArray>();
    fit.set("deferred", &VarArray::new().to_variant());
    for pair in deferred.iter_shared() {
        queue(warm, &art, pair.to());
    }
    let took = (Time::singleton().get_ticks_msec() - started) as i64;
    super::tick::add(warm, "build_msec", took);
    if took > warm.get("_worst_msec").to::<i64>() {
        warm.set("_worst_msec", &took.to_variant());
        warm.set("_worst_id", &art.get("id"));
    }
}

pub(super) fn step(warm: &mut Warm, until: u64) {
    let mut jobs = warm.get("_jobs").to::<VarArray>();
    let row = jobs.at(0).to::<VarArray>();
    let job = row.at(1);
    let began = Time::singleton().get_ticks_usec();
    let budget = until.saturating_sub(began).max(1) as i64;
    let complete = if let Ok(mut native) = job.try_to::<Gd<GSSimSightJob>>() {
        native.bind_mut().step(budget)
    } else {
        job.call("step", vslice![budget]).booleanize()
    };
    let elapsed = (Time::singleton().get_ticks_usec() - began) as i64;
    let worst = warm.get("_worst_step_usec").to::<i64>().max(elapsed);
    warm.set("_worst_step_usec", &worst.to_variant());
    if !complete {
        return;
    }
    jobs.pop_front();
    if let Ok(fit) = godot::tools::try_load::<Script>(FIT) {
        let mut cache = fit.get("_measured").to::<VarDictionary>();
        if let Ok(job) = job.try_to::<Obj>() {
            cache.set(&row.at(0), &job.get("result"));
        }
    }
    super::tick::add(warm, "measured", 1);
    let mut redo = warm.get("_redo").to::<VarArray>();
    for art in row.at(2).to::<VarArray>().iter_shared() {
        redo.push(&art);
    }
}
