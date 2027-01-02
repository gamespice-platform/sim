//! `GSSimTextureTiers`: the materials that follow the `texture_quality` tier, the file each slot is drawn from, and the
//! threaded loads that bring it in, handed out on `process_frame` only while something loads. The script beside it
//! (`gs_fx_texture_tiers.gd`) follows the setting and downloads packs. A slot's own copy step is a `Callable` of the
//! game's and may read this object, so slots are always filled with it released.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::collections::{HashMap, HashSet, VecDeque};

use godot::classes::{
    BaseMaterial3D, Engine, MeshInstance3D, Node, ResourceLoader, SceneTree, Script, Texture2D,
    resource_loader::ThreadLoadStatus,
};
use godot::global::Error;
use godot::prelude::*;

const TIERS: [&str; 5] = ["low", "medium", "high", "very_high", "ultra"];
const SLOTS: [&str; 6] = [
    "albedo_texture",
    "normal_texture",
    "roughness_texture",
    "metallic_texture",
    "ao_texture",
    "emission_texture",
];
const META: &str = "gs_fx_tier_originals";
/// On a texture made at runtime from a tiered one: [the source texture, the Callable that made it].
const DERIVED: &str = "gs_fx_tier_derived";
/// Loads running at once. Each finished one is uploaded on the main thread, so this bounds the uploads of one frame.
const IN_FLIGHT: usize = 2;
const PROGRESS: &str = "res://addons/gs_core/loading/gs_load_progress.gd";
const STAGE: &str = "textures";

/// One slot waiting for a file, or about to be given it.
struct Slot {
    material: InstanceId,
    name: StringName,
    original: Gd<Texture2D>,
}

struct Put {
    material: Gd<BaseMaterial3D>,
    slot: StringName,
    texture: Gd<Texture2D>,
}

fn rank(tier: &str) -> i32 {
    TIERS
        .iter()
        .position(|&t| t == tier)
        .map_or(-1, |i| i as i32)
}

/// `tier` then every other tier, nearest first and the lower of two equals first.
fn nearest(tier: &str) -> Vec<&'static str> {
    let at = rank(tier).max(0);
    let mut out = Vec::with_capacity(TIERS.len());
    for step in 0..TIERS.len() as i32 {
        for index in [at - step, at + step] {
            if let Some(&name) = usize::try_from(index).ok().and_then(|i| TIERS.get(i))
                && !out.contains(&name)
            {
                out.push(name);
            }
        }
    }
    out
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn path_of(texture: &Gd<Texture2D>) -> String {
    texture.get_path().to_string()
}

fn made_by(texture: &Gd<Texture2D>) -> Option<VarArray> {
    if !texture.has_meta(DERIVED) {
        return None;
    }
    texture.get_meta(DERIVED).try_to().ok()
}

/// The file texture `texture` is, or was made from.
fn source_of(texture: Gd<Texture2D>) -> Option<Gd<Texture2D>> {
    match made_by(&texture) {
        Some(made) => made.get(0)?.try_to().ok(),
        None => Some(texture),
    }
}

fn drawn(material: &Gd<BaseMaterial3D>, slot: &StringName) -> Option<Gd<Texture2D>> {
    material.get(slot).try_to().ok()
}

/// The file `slot` draws now, or None when the game has since filled it with its own (painted, resized) texture.
fn ours(material: &Gd<BaseMaterial3D>, slot: &StringName, original: &str) -> Option<String> {
    let path = path_of(&source_of(drawn(material, slot)?)?);
    (file_name(&path) == file_name(original)).then_some(path)
}

/// Fills a slot, through its own copy step when what it draws was made at runtime. A step that returns null keeps the old copy.
fn put(job: Put) {
    let Put {
        mut material,
        slot,
        mut texture,
    } = job;
    if let Some(made) = drawn(&material, &slot).and_then(|current| made_by(&current)) {
        let Some(make) = made
            .get(1)
            .and_then(|step| step.try_to::<Callable>().ok())
            .filter(Callable::is_valid)
        else {
            return;
        };
        let Ok(mut copy) = make.call(vslice![texture]).try_to::<Gd<Texture2D>>() else {
            return;
        };
        if copy != texture {
            copy.set_meta(DERIVED, &varray![&texture, &make].to_variant());
        }
        texture = copy;
    }
    material.set(&slot, &texture.to_variant());
}

fn tree() -> Option<Gd<SceneTree>> {
    Engine::singleton().get_main_loop()?.try_cast().ok()
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimTextureTiers {
    /// The tier the textures under `assets/` are, unless `base_tiers` says otherwise for that folder.
    #[var]
    #[init(val = GString::from("high"))]
    base_tier: GString,
    /// Addon folder name -> the tier its `assets/` are.
    #[var]
    base_tiers: VarDictionary,
    #[var]
    #[init(val = GString::from("high"))]
    wanted: GString,
    mounts: HashMap<String, PackedStringArray>,
    materials: Vec<InstanceId>,
    seen: HashSet<InstanceId>,
    waiting: HashMap<String, Vec<Slot>>,
    queue: VecDeque<String>,
    loading: Vec<String>,
    done: i64,
    total: i64,
    progress: Option<Gd<Script>>,
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimTextureTiers {
    #[func]
    fn nearest(tier: GString) -> Array<GString> {
        nearest(&tier.to_string())
            .into_iter()
            .map(GString::from)
            .collect()
    }

    /// True while textures are still loading.
    #[func]
    fn busy(&self) -> bool {
        !self.waiting.is_empty()
    }

    #[func]
    fn base_of(&self, root: GString) -> GString {
        GString::from(&self.base_name(&root.to_string()))
    }

    #[func]
    fn path_for(&self, original: GString) -> GString {
        GString::from(&self.file_for(&original.to_string()))
    }

    #[func]
    fn has_mount(&self, tier: GString) -> bool {
        self.mounts.contains_key(&tier.to_string())
    }

    /// The downloaded packs holding `tier`; every material is looked at again.
    #[func(gd_self)]
    fn mount(mut this: Gd<Self>, tier: GString, mounts: PackedStringArray) {
        this.bind_mut().mounts.insert(tier.to_string(), mounts);
        Self::apply_all(this);
    }

    /// Puts `material` on the wanted tier and keeps it there. A duplicate of a registered material carries its
    /// originals, so the copy is registered too.
    #[func(gd_self)]
    fn register(mut this: Gd<Self>, material: Option<Gd<BaseMaterial3D>>) {
        let Some(material) = material else {
            return;
        };
        let jobs = this.bind_mut().adopt(material);
        jobs.into_iter().for_each(put);
        Self::start(&this);
    }

    /// Registers every mesh material under `root`.
    #[func(gd_self)]
    fn register_tree(mut this: Gd<Self>, root: Gd<Node>) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            stack.extend(node.get_children().iter_shared());
            let Ok(node) = node.try_cast::<MeshInstance3D>() else {
                continue;
            };
            let Some(mesh) = node.get_mesh() else {
                continue;
            };
            let surfaces = (0..mesh.get_surface_count()).map(|i| node.get_active_material(i));
            for material in std::iter::once(node.get_material_override())
                .chain(surfaces)
                .flatten()
            {
                if let Ok(material) = material.try_cast::<BaseMaterial3D>() {
                    let jobs = this.bind_mut().adopt(material);
                    jobs.into_iter().for_each(put);
                }
            }
        }
        Self::start(&this);
    }

    /// Looks at every material again: the tier or what is on hand changed.
    #[func(gd_self)]
    fn apply_all(mut this: Gd<Self>) {
        let jobs = this.bind_mut().look_again();
        jobs.into_iter().for_each(put);
        Self::start(&this);
    }

    /// Connected to `process_frame` only while something is loading: hands out finished textures, starts the next.
    #[func(gd_self)]
    fn poll(mut this: Gd<Self>) {
        crate::calls::hit("GSSimTextureTiers.poll");
        let jobs = this.bind_mut().turn();
        jobs.into_iter().for_each(put);
        Self::report(&mut this);
        if this.bind().waiting.is_empty() {
            Self::stop(&mut this);
        }
    }

    /// Forgets everything (tests).
    #[func(gd_self)]
    fn reset(mut this: Gd<Self>) {
        let unfinished = {
            let mut me = this.bind_mut();
            for path in std::mem::take(&mut me.loading) {
                crate::threaded_load::get(&mut ResourceLoader::singleton(), &path);
            }
            me.queue.clear();
            me.waiting.clear();
            me.base_tier = "high".into();
            me.base_tiers.clear();
            me.wanted = "high".into();
            me.mounts.clear();
            me.materials.clear();
            me.seen.clear();
            me.total > 0
        };
        if unfinished {
            Self::report(&mut this);
        }
        Self::stop(&mut this);
    }
}

impl GSSimTextureTiers {
    fn base_name(&self, root: &str) -> String {
        self.base_tiers
            .get(file_name(root))
            .map_or_else(|| self.base_tier.to_string(), |tier| tier.to_string())
    }

    /// The file `original` is drawn from at the wanted tier: the nearest tier on hand, else itself.
    fn file_for(&self, original: &str) -> String {
        let Some((root, rel)) = original.rsplit_once("/assets/") else {
            return original.to_owned();
        };
        let mut loader = ResourceLoader::singleton();
        // At or below the base tier a missing file means the texture is already that small: never draw a smaller one.
        let base = self.base_name(root);
        let wanted = self.wanted.to_string();
        let floor = if rank(&wanted) <= rank(&base) {
            rank(&wanted)
        } else {
            0
        };
        for tier in nearest(&wanted) {
            if rank(tier) < floor {
                continue;
            }
            for mount in self.mounts.get(tier).iter().flat_map(|m| m.as_slice()) {
                let mount = mount.to_string();
                let packed = format!("{}/{}/{rel}", mount.trim_end_matches('/'), file_name(root));
                if loader.exists(&packed) {
                    return packed;
                }
            }
            if tier == base {
                return original.to_owned();
            }
            let local = format!("{root}/tiers/{tier}/{rel}");
            if loader.exists(&local) {
                return local;
            }
        }
        original.to_owned()
    }

    fn adopt(&mut self, mut material: Gd<BaseMaterial3D>) -> Vec<Put> {
        let id = material.instance_id();
        if self.seen.contains(&id) {
            return Vec::new();
        }
        if !material.has_meta(META) {
            let mut originals = VarDictionary::new();
            for slot in SLOTS {
                let slot = StringName::from(slot);
                if let Some(texture) = drawn(&material, &slot).and_then(source_of)
                    && path_of(&texture).contains("/assets/")
                {
                    originals.set(&slot, &texture);
                }
            }
            if originals.is_empty() {
                return Vec::new();
            }
            material.set_meta(META, &originals.to_variant());
        }
        self.seen.insert(id);
        self.materials.push(id);
        let mut jobs = Vec::new();
        self.look(&material, &mut jobs);
        jobs
    }

    /// The slots of `material` whose file is on hand go to `jobs`; the others are asked for.
    fn look(&mut self, material: &Gd<BaseMaterial3D>, jobs: &mut Vec<Put>) {
        let Ok(originals) = material.get_meta(META).try_to::<VarDictionary>() else {
            return;
        };
        for (slot, original) in originals.iter_shared() {
            let slot: StringName = slot.to();
            let Ok(original) = original.try_to::<Gd<Texture2D>>() else {
                continue;
            };
            let from = path_of(&original);
            let Some(now) = ours(material, &slot, &from) else {
                continue;
            };
            let path = self.file_for(&from);
            if path == now {
                continue;
            }
            let ready = if path == from {
                Some(original.clone())
            } else if ResourceLoader::singleton().has_cached(&path) {
                let Ok(held) = godot::tools::try_load::<Texture2D>(&path) else {
                    continue;
                };
                Some(held)
            } else {
                None
            };
            if let Some(texture) = ready {
                jobs.push(Put {
                    material: material.clone(),
                    slot,
                    texture,
                });
            } else {
                self.want(path, material.instance_id(), slot, original);
            }
        }
    }

    fn want(
        &mut self,
        path: String,
        material: InstanceId,
        name: StringName,
        original: Gd<Texture2D>,
    ) {
        if !self.waiting.contains_key(&path) {
            self.queue.push_back(path.clone());
            self.total += 1;
        }
        self.waiting.entry(path).or_default().push(Slot {
            material,
            name,
            original,
        });
    }

    fn look_again(&mut self) -> Vec<Put> {
        // What was not started yet is for the old tier; a running load finishes and is dropped if unwanted.
        for path in std::mem::take(&mut self.queue) {
            self.waiting.remove(&path);
            self.total -= 1;
        }
        self.seen.clear();
        let mut jobs = Vec::new();
        for id in std::mem::take(&mut self.materials) {
            if let Ok(material) = Gd::<BaseMaterial3D>::try_from_instance_id(id) {
                self.materials.push(id);
                self.seen.insert(id);
                self.look(&material, &mut jobs);
            }
        }
        jobs
    }

    fn turn(&mut self) -> Vec<Put> {
        let mut loader = ResourceLoader::singleton();
        let mut jobs = Vec::new();
        for at in (0..self.loading.len()).rev() {
            let status = crate::threaded_load::status(&mut loader, &self.loading[at]);
            if status == ThreadLoadStatus::IN_PROGRESS {
                continue;
            }
            let path = self.loading.remove(at);
            let texture = (status == ThreadLoadStatus::LOADED)
                .then(|| crate::threaded_load::get(&mut loader, &path))
                .flatten()
                .and_then(|made| made.try_cast::<Texture2D>().ok());
            self.hand_out(&path, texture, &mut jobs);
        }
        while self.loading.len() < IN_FLIGHT {
            let Some(next) = self.queue.pop_front() else {
                break;
            };
            if crate::threaded_load::request(&mut loader, &next, "") == Error::OK {
                self.loading.push(next);
            } else {
                self.hand_out(&next, None, &mut jobs);
            }
        }
        jobs
    }

    fn hand_out(&mut self, path: &str, texture: Option<Gd<Texture2D>>, jobs: &mut Vec<Put>) {
        let slots = self.waiting.remove(path).unwrap_or_default();
        self.done += 1;
        let Some(texture) = texture else {
            return;
        };
        for slot in slots {
            let Ok(material) = Gd::<BaseMaterial3D>::try_from_instance_id(slot.material) else {
                continue;
            };
            // The tier may have changed since this was asked for.
            let from = path_of(&slot.original);
            if self.file_for(&from) == path && ours(&material, &slot.name, &from).is_some() {
                jobs.push(Put {
                    material,
                    slot: slot.name,
                    texture: texture.clone(),
                });
            }
        }
    }

    fn start(this: &Gd<Self>) {
        if this.bind().waiting.is_empty() {
            return;
        }
        let poll = Callable::from_object_method(this, "poll");
        if let Some(mut tree) = tree()
            && !tree.is_connected("process_frame", &poll)
        {
            tree.connect("process_frame", &poll);
        }
    }

    fn stop(this: &mut Gd<Self>) {
        {
            let mut me = this.bind_mut();
            me.done = 0;
            me.total = 0;
        }
        let poll = Callable::from_object_method(this, "poll");
        if let Some(mut tree) = tree()
            && tree.is_connected("process_frame", &poll)
        {
            tree.disconnect("process_frame", &poll);
        }
    }

    /// The shared busy bar's progress feed, used when the project has it.
    fn report(this: &mut Gd<Self>) {
        let held = this.bind().progress.clone();
        let mut progress = if let Some(held) = held {
            held
        } else {
            if !ResourceLoader::singleton().exists(PROGRESS) {
                return;
            }
            let Ok(mut made) = godot::tools::try_load::<Script>(PROGRESS) else {
                return;
            };
            made.call("set_label", vslice![STAGE, "Loading textures"]);
            this.bind_mut().progress = Some(made.clone());
            made
        };
        let (done, total) = {
            let me = this.bind();
            (me.done, if me.waiting.is_empty() { 0 } else { me.total })
        };
        progress.call("report", vslice![STAGE, done, total]);
    }
}
