//! A cached weapon scene, its model-space box and the muzzle support along any forward vector.
use super::rig_hooks::GSSimRigHooks;
pub(super) mod merge;
mod small;
use godot::classes::{
    ClassDb, ConfigFile, DisplayServer, FileAccess, MeshInstance3D, PackedScene, ProjectSettings,
    ResourceLoader, Script,
};
use godot::global::Error;
use godot::prelude::*;
type Model = Gd<Node3D>;
const AW: &str = "res://addons/fc_weapons/art/aw_model_cache.gd";
const ZEE: &str = "res://addons/zee_weapons/art/zee_model_cache.gd";
const ASSETS: &str = "res://addons/fc_weapons/assets/";
pub(crate) fn class(zee: bool) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(if zee { ZEE } else { AW }).ok()
}
pub(crate) fn imported(path: &str, zee: bool) -> bool {
    if zee
        && !path.to_ascii_lowercase().ends_with(".glb")
        && !path.to_ascii_lowercase().ends_with(".gltf")
    {
        return true;
    }
    let marker = format!("{path}.import");
    if !FileAccess::file_exists(&marker) {
        return true;
    }
    let mut config = ConfigFile::new_gd();
    if config.load(&marker) != Error::OK {
        return true;
    }
    let out = config
        .get_value_ex("remap", "path")
        .default(&"".to_variant())
        .done()
        .stringify();
    !zee && out.is_empty() || FileAccess::file_exists(&out)
}
pub(crate) fn locate(cache: &Gd<Script>, path: &str, zee: bool) -> String {
    let root = cache.get("_asset_root").stringify().to_string();
    let mut real = path.to_owned();
    if root != "res://" && path.starts_with("res://assets/") {
        real = format!("{}{}", root, &path[6..]);
    }
    if zee
        || !real.starts_with(ASSETS)
        || ResourceLoader::singleton().exists(&real) && imported(&real, false)
    {
        return real;
    }
    for root in cache
        .get("_fallback_roots")
        .to::<PackedStringArray>()
        .as_slice()
    {
        let other = format!("{root}/{}", &real[ASSETS.len()..]);
        if ResourceLoader::singleton().exists(&other) && imported(&other, false) {
            return other;
        }
    }
    real
}
/// External weapon packs and unimported project glTF scenes are packed in
/// memory. All descendants must be owned by the root before packing.
fn pack_file(path: &str) -> Option<Gd<PackedScene>> {
    let db = ClassDb::singleton();
    if !db.class_exists("GLTFDocument") || !db.class_exists("GLTFState") {
        return None;
    }
    let mut document = db.instantiate("GLTFDocument").try_to::<Gd<Object>>().ok()?;
    let state = db.instantiate("GLTFState").try_to::<Gd<Object>>().ok()?;
    if document
        .call("append_from_file", vslice![path, state])
        .to::<i64>()
        != 0
    {
        return None;
    }
    let root = document
        .call("generate_scene", vslice![state])
        .try_to::<Gd<Node>>()
        .ok()?;
    let mut pending = vec![root.clone()];
    while let Some(node) = pending.pop() {
        for mut child in node.get_children().iter_shared() {
            child.set_owner(&root);
            pending.push(child);
        }
    }
    let mut packed = PackedScene::new_gd();
    let ok = packed.pack(&root) == Error::OK;
    root.free();
    ok.then_some(packed)
}

pub(crate) fn scene(cache: &mut Gd<Script>, path: &GString, zee: bool) -> Option<Gd<PackedScene>> {
    let mut scenes = cache.get("_scenes").to::<VarDictionary>();
    if let Some(hit) = scenes.get(path) {
        return hit.try_to().ok();
    }
    if path.is_empty() {
        return None;
    }
    let mut reading = if !zee {
        cache.get("_reading").to::<VarDictionary>()
    } else {
        VarDictionary::new()
    };
    let pending = reading.remove(path);
    let mut loader = ResourceLoader::singleton();
    let mut scene = pending
        .and_then(|real| crate::threaded_load::get(&mut loader, &real.stringify()))
        .and_then(|res| res.try_cast::<PackedScene>().ok());
    if scene.is_none() {
        let real = locate(cache, &path.to_string(), zee);
        let missing = !loader.exists(&real);
        let unimported = zee && real.starts_with("res://.deps/") || !imported(&real, zee);
        let file = real.to_ascii_lowercase();
        let external = missing
            && !real.starts_with("res://")
            && (file.ends_with(".glb") || file.ends_with(".gltf"));
        if zee && (external || unimported && !missing) && FileAccess::file_exists(&real) {
            let absolute = ProjectSettings::singleton().globalize_path(&real);
            scene = pack_file(&absolute.to_string());
        } else if !missing && !unimported {
            scene = loader
                .load(&real)
                .and_then(|res| res.try_cast::<PackedScene>().ok());
        }
        if scene.is_none() {
            let pending = zee
                && ProjectSettings::singleton()
                    .get_setting("gs_cloud/late_groups/pending")
                    .booleanize();
            let mut complained = cache.get("_complained").to::<VarDictionary>();
            if !pending && !complained.contains_key(path) {
                complained.set(path, true);
                godot_warn!("could not load a weapon model at {path} (resolved to {real})");
            }
            return None;
        }
    }
    let scene = scene?;
    scenes.set(path, &scene);
    if !zee {
        if cache.get("shrink_textures_headless").booleanize()
            && DisplayServer::singleton().get_name() == "headless"
        {
            small::shrink(&scene, path);
        } else if let Ok(mut tiers) =
            godot::tools::try_load::<Script>("res://addons/fc_weapons/art/aw_texture_tiers.gd")
            && !tiers.call("module", &[]).is_nil()
            && let Some(node) = scene.instantiate()
        {
            tiers.call("follow", vslice![node]);
            node.free();
        }
    }
    Some(scene)
}
pub(crate) fn instance(path: &Variant, zee: bool) -> Option<Model> {
    let mut cache = class(zee)?;
    let path = path.stringify();
    let scene = scene(&mut cache, &path, zee)?;
    let mut child = scene.instantiate()?;
    let Ok(model) = child.clone().try_cast::<Node3D>() else {
        child.queue_free();
        godot_warn!("a weapon model at {path} is not a Node3D and was discarded");
        return None;
    };
    if zee {
        let mut lifted = cache.get("_lifted").to::<VarDictionary>();
        if !lifted.contains_key(&path) {
            lifted.set(&path, true);
            super::finish::lift::lift(&model.clone().upcast());
        }
    } else {
        super::optic::restyle(&model);
    }
    Some(model)
}
fn boxes(root: &Model, vertices: bool) -> Vec<(Transform3D, Gd<godot::classes::Mesh>)> {
    let mut stack = vec![(root.clone().upcast::<Node>(), Transform3D::IDENTITY)];
    let mut parts = Vec::new();
    while let Some((node, mut xf)) = stack.pop() {
        if let Ok(part) = node.clone().try_cast::<Node3D>() {
            xf = xf * part.get_transform();
        }
        if vertices && node.get_name().to_string().starts_with("front_")
            || vertices && node.get_name().to_string().starts_with("rear_")
        {
            continue;
        }
        stack.extend(node.get_children().iter_shared().map(|n| (n, xf)));
        let Ok(mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        if vertices && !mesh.is_visible() {
            continue;
        }
        if let Some(mesh) = mesh.get_mesh() {
            parts.push((xf, mesh));
        }
    }
    parts
}
pub(crate) fn bounds(path: &Variant, zee: bool) -> Aabb {
    let Some(cache) = class(zee) else {
        return Aabb::default();
    };
    let mut saved = cache.get("_bounds").to::<VarDictionary>();
    if let Some(found) = saved.get(path) {
        return found.to();
    }
    let Some(mut model) = instance(path, zee) else {
        return Aabb::default();
    };
    let bounds = boxes(&model, false)
        .into_iter()
        .map(|(xf, mesh)| xf * mesh.get_aabb())
        .reduce(|a, b| a.merge(b))
        .unwrap_or_default();
    model.queue_free();
    saved.set(path, bounds);
    bounds
}
pub(super) fn distance(path: &Variant, forward: Vector3, zee: bool) -> f64 {
    let box_ = bounds(path, zee);
    if box_.size.length_squared() <= 0.0 {
        return 0.0;
    }
    f64::from(
        super::zee::dress::ends(box_, forward.normalized_or_zero())
            .1
            .max(0.0),
    )
}
fn bore(path: &Variant, forward: Vector3) -> Vector3 {
    let Some(cache) = class(false) else {
        return Vector3::ZERO;
    };
    let depth = cache.get("muzzle_face_depth").to::<f64>() as f32;
    let axis = forward.normalized_or_zero();
    if depth <= 0.0 || axis == Vector3::ZERO {
        return Vector3::ZERO;
    }
    let key = GString::from(format!("{}|{axis}|{depth}", path.stringify()).as_str());
    let mut bores = cache.get("_bores").to::<VarDictionary>();
    if let Some(hit) = bores.get(&key) {
        return hit.to();
    }
    let Some(mut node) = instance(path, false) else {
        return Vector3::ZERO;
    };
    let point = if let Some(mark) = node
        .find_child_ex("muzzle_bore")
        .owned(false)
        .done()
        .and_then(|part| part.try_cast::<Node3D>().ok())
    {
        super::aw_dress::relative(&mark, &node).origin
    } else {
        let mut points = Vec::new();
        for (xf, mesh) in boxes(&node, true) {
            for i in 0..mesh.get_surface_count() {
                let arrays = mesh.surface_get_arrays(i);
                let Some(vertices) = arrays
                    .get(0)
                    .and_then(|v| v.try_to::<PackedVector3Array>().ok())
                else {
                    continue;
                };
                points.extend(vertices.as_slice().iter().map(|&point| xf * point));
            }
        }
        let far = points
            .iter()
            .map(|p| p.dot(axis))
            .fold(f32::NEG_INFINITY, f32::max);
        points
            .into_iter()
            .filter(|p| p.dot(axis) >= far - depth)
            .map(|p| Aabb::new(p, Vector3::ZERO))
            .reduce(|a, b| a.merge(b))
            .map_or(Vector3::ZERO, |a| a.center())
    };
    node.queue_free();
    let result = point - axis * point.dot(axis);
    bores.set(&key, result);
    result
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn model_instance(path: GString, zee: bool) -> Option<Model> {
        instance(&path.to_variant(), zee)
    }
    #[func]
    fn model_bounds(path: GString, zee: bool) -> Aabb {
        bounds(&path.to_variant(), zee)
    }
    #[func]
    fn model_distance(path: GString, forward: Vector3, zee: bool) -> f64 {
        distance(&path.to_variant(), forward, zee)
    }
    #[func]
    fn model_bore(path: GString, forward: Vector3) -> Vector3 {
        bore(&path.to_variant(), forward)
    }
}
