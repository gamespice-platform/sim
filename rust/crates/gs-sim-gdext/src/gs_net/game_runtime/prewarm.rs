//! Poll pending scene loads and find material dependencies without instancing the scene.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::classes::{
    INode, Material, Mesh, Node, PackedScene, Resource, ResourceLoader, Time,
    resource_loader::ThreadLoadStatus,
};
use godot::global::Error;
use godot::prelude::*;
use std::collections::HashSet;
type Obj = Gd<Object>;
static HOST: Stock = Stock::new("gs_game_scene_prewarm.gd", &["_request", "_finish"]);
fn warn(host: &Obj, message: &str, fields: VarDictionary) {
    if let Ok(mut log) = host.get("_log_script").try_to::<Obj>() {
        log.call("warn", vslice!["game.client.prewarm", message, fields]);
    }
}
fn material(mut item: Gd<Material>, warm: &mut Array<Gd<Resource>>) {
    loop {
        let resource = item.clone().upcast::<Resource>();
        if warm.contains(&resource) {
            return;
        }
        warm.push(&resource);
        let Some(next) = item.get_next_pass() else {
            return;
        };
        item = next;
    }
}
fn collect(scene: Gd<PackedScene>, warm: &mut Array<Gd<Resource>>, paths: &mut PackedStringArray) {
    let mut stack = vec![scene];
    let mut walked = HashSet::new();
    while let Some(scene) = stack.pop() {
        if !walked.insert(scene.instance_id()) {
            continue;
        }
        let Some(state) = scene.get_state() else {
            continue;
        };
        for n in 0..state.get_node_count() {
            if let Some(sub) = state.get_node_instance(n) {
                stack.push(sub);
            }
            for p in 0..state.get_node_property_count(n) {
                let value = state.get_node_property_value(n, p);
                if let Ok(scene) = value.try_to::<Gd<PackedScene>>() {
                    stack.push(scene);
                } else if let Ok(mesh) = value.try_to::<Gd<Mesh>>() {
                    let resource = mesh.clone().upcast::<Resource>();
                    if !warm.contains(&resource) {
                        warm.push(&resource);
                    }
                    for surface in 0..mesh.get_surface_count() {
                        if let Some(mat) = mesh.surface_get_material(surface) {
                            material(mat, warm);
                        }
                    }
                } else if let Ok(mat) = value.try_to::<Gd<Material>>() {
                    material(mat, warm);
                } else if let Ok(path) = value.try_to::<GString>() {
                    let text = path.to_string();
                    if text.starts_with("res://")
                        && text.rsplit_once('.').is_some_and(|(_, ext)| {
                            matches!(
                                ext.to_ascii_lowercase().as_str(),
                                "glb" | "gltf" | "tscn" | "scn" | "fbx" | "blend" | "obj"
                            )
                        })
                        && !paths.as_slice().contains(&path)
                    {
                        paths.push(&path);
                    }
                }
            }
        }
    }
}
fn request(host: &mut Obj, path: GString) {
    let mut pending = host.get("_pending").to::<PackedStringArray>();
    if host.get("kept").to::<VarDictionary>().contains_key(&path)
        || pending.as_slice().contains(&path)
    {
        return;
    }
    let mut loader = ResourceLoader::singleton();
    if !loader.exists(&path) {
        return;
    }
    if loader
        .load_threaded_request_ex(&path)
        .type_hint("PackedScene")
        .done()
        == Error::OK
    {
        pending.push(&path);
        host.set("_pending", &pending.to_variant());
    } else {
        warn(host, "threaded load refused", vdict! {"path"=>&path});
    }
}
fn turn(host: &mut Obj) {
    let mut loader = ResourceLoader::singleton();
    let running = host.get("_running").booleanize();
    let mut pending = host.get("_pending").to::<PackedStringArray>();
    let mut kept = host.get("kept").to::<VarDictionary>();
    let mut warm = host.get("_warm").to::<Array<Gd<Resource>>>();
    let mut loaded = host.get("_loaded").to::<Array<Gd<PackedScene>>>();
    let mut found = PackedStringArray::new();
    for index in (0..pending.len()).rev() {
        let path = pending[index].clone();
        let status = loader.load_threaded_get_status(&path);
        if status == ThreadLoadStatus::IN_PROGRESS {
            continue;
        }
        pending.remove(index);
        if status != ThreadLoadStatus::LOADED {
            warn(host, "scene failed to load", vdict! {"path"=>&path});
            continue;
        }
        let Some(scene) = loader
            .load_threaded_get(&path)
            .and_then(|v| v.try_cast::<PackedScene>().ok())
        else {
            warn(host, "scene failed to load", vdict! {"path"=>&path});
            continue;
        };
        kept.set(&path, &scene);
        loaded.push(&scene);
        if running {
            collect(scene, &mut warm, &mut found);
        }
    }
    host.set("_pending", &pending.to_variant());
    for path in found.as_slice() {
        if HOST.own(host) & 1 == 0 {
            request(host, path.clone());
        } else {
            host.call("_request", vslice![*path]);
        }
    }
    if running {
        let pending = host.get("_pending").to::<PackedStringArray>();
        if !pending.is_empty() {
            let fallback = host.get("timeout_sec");
            let wait = host
                .get_script()
                .map(|script| {
                    script
                        .upcast::<Object>()
                        .call("wait_sec_for", std::slice::from_ref(&fallback))
                })
                .and_then(|v| v.try_to::<f64>().ok())
                .unwrap_or_else(|| fallback.to::<f64>());
            let elapsed =
                Time::singleton().get_ticks_msec() as i64 - host.get("_began").to::<i64>();
            if wait <= 0. || elapsed as f64 / 1000. < wait {
                return;
            }
            warn(
                host,
                "prewarm load wait ran out; the rest load on first use",
                vdict! {"left"=>&pending,"sec"=>wait},
            );
        }
    }
    host.call("_finish", &[]);
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameScenePrewarm {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimGameScenePrewarm {
    fn process(&mut self, _delta: f64) {
        turn(&mut self.to_gd().upcast());
    }
}
#[godot_api]
impl GSSimGameScenePrewarm {
    #[func(gd_self)]
    fn _request(this: Gd<Self>, path: GString) {
        request(&mut this.upcast(), path);
    }
    #[func]
    fn collect_scene(
        scene: Gd<PackedScene>,
        mut into: Array<Gd<Resource>>,
        #[opt(default=&PackedStringArray::new())] mut paths: PackedStringArray,
    ) -> PackedStringArray {
        // A packed array argument is a copy here, so the model paths are handed back.
        collect(scene, &mut into, &mut paths);
        paths
    }
}
