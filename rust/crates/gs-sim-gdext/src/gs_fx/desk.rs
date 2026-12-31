//! `GSSimFxDesk`: everything `GSFxManager` does with an effect once it is asked for. It finds the definition, applies
//! quality, distance, budget and instance limits, places or reuses the node, keeps the decal ring and the pools, takes
//! effects away when their time is up, and runs shake and screen flashes. The manager keeps its exports, its signals
//! and its public functions; settings are read from it by name when they are needed, so a menu change applies at once.
//!
//! Nothing here is borrowed while a signal is emitted or a node enters or leaves the tree: a handler may spawn again.

use std::collections::{HashMap, VecDeque};

use godot::classes::{
    AnimatableBody3D, AnimationPlayer, AudioStreamPlayer2D, AudioStreamPlayer3D, CharacterBody3D,
    CpuParticles2D, CpuParticles3D, GpuParticles2D, GpuParticles3D, Node2D, Node3D, PackedScene,
    PhysicalBone3D, PhysicsRayQueryParameters3D, ResourceLoader, RigidBody3D, Time,
};
use godot::prelude::*;

use super::decal_idle::DecalIdle;
use super::shake::GSSimFxShake;
use crate::any_dict::{array, element};
use crate::names::{held, names, read};
use crate::stock::Stock;

names!(Keys {
    catalogue,
    config,
    viewer_position,
    viewer_forward,
    decal_surface_mask,
    decal_reach,
    defs,
    id,
    scene_path,
    kind,
    lifetime_ms,
    cost,
    priority,
    min_quality,
    max_distance,
    max_concurrent,
    pooled,
    shake_trauma,
    flash_peak,
    flash_colour,
    flash_decay_ms,
    quality,
    frame_budget,
    max_decals,
    penetration_decals,
    max_instances,
    pool_per_scene,
    decal_pool,
    decal_pool_max_idle,
    decal_prefill,
    shake_scale,
    allow_flashes,
    flash_cap,
    flashes_per_second,
    distance_scale,
    cull_behind,
    spawned,
    flashed,
    find,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static CATALOGUE: Stock = Stock::new("gs_fx_catalogue.gd", &["find"]);

const DECAL: i64 = 1;
const SCREEN: i64 = 2;
const SHAKE: i64 = 3;

/// One effect on screen.
struct Live {
    serial: u64,
    id: StringName,
    node: Gd<Node>,
    expires: i64,
    decal: bool,
    /// Empty when the node is not pooled.
    scene: GString,
}

/// What this frame spent, so a more important effect can take it back.
struct Spent {
    serial: u64,
    cost: i64,
    priority: i64,
}

struct Def {
    id: StringName,
    scene: GString,
    kind: i64,
    lifetime_ms: i64,
    cost: i64,
    priority: i64,
    min_quality: i64,
    max_distance: f64,
    max_concurrent: i64,
    pooled: bool,
}

impl Def {
    fn of(def: &Gd<Resource>) -> Self {
        KEYS.with(|k| Self {
            id: read(def, &k.id),
            scene: read(def, &k.scene_path),
            kind: read(def, &k.kind),
            lifetime_ms: read(def, &k.lifetime_ms),
            cost: read(def, &k.cost),
            priority: read(def, &k.priority),
            min_quality: read(def, &k.min_quality),
            max_distance: read(def, &k.max_distance),
            max_concurrent: read(def, &k.max_concurrent),
            pooled: read(def, &k.pooled),
        })
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxDesk {
    /// The manager's own shake.
    #[var]
    shake: Option<Gd<GSSimFxShake>>,
    #[var]
    #[init(val = Color::from_rgba(0.0, 0.0, 0.0, 0.0))]
    flash_colour: Color,
    #[var(no_set)]
    decals_reused: i64,
    owner: Option<Gd<Node>>,
    world: Option<Gd<Node>>,
    serial: u64,
    live: Vec<Live>,
    this_frame: Vec<Spent>,
    decals: VecDeque<u64>,
    concurrent: HashMap<StringName, i64>,
    budget_left: i64,
    flash_times: Vec<i64>,
    #[init(val = 250)]
    flash_decay_ms: i64,
    scenes: HashMap<GString, Gd<PackedScene>>,
    pool: Vec<(GString, Gd<Node>)>,
    poolable: HashMap<GString, bool>,
    idle: DecalIdle,
    index: HashMap<StringName, Gd<Resource>>,
    indexed: Option<(InstanceId, usize)>,
    _base: Base<RefCounted>,
}

fn now() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}

fn any_up(normal: Vector3) -> Vector3 {
    if normal.dot(Vector3::UP).abs() > 0.99 {
        Vector3::RIGHT
    } else {
        Vector3::UP
    }
}

fn facing(normal: Vector3, at: Vector3) -> Transform3D {
    Transform3D::new(Basis::looking_at_ex(-normal).up(any_up(normal)).done(), at)
}

fn has_script(node: &Gd<Node>) -> bool {
    !node.get("script").is_nil()
        || (0..node.get_child_count()).any(|i| node.get_child(i).is_some_and(|c| has_script(&c)))
}

/// A reused node starts over: what plays by itself in a fresh one plays again.
fn rewind(node: &Gd<Node>) {
    let n = || node.clone();
    if let Ok(mut p) = n().try_cast::<GpuParticles3D>() {
        p.restart();
    } else if let Ok(mut p) = n().try_cast::<CpuParticles3D>() {
        p.restart();
    } else if let Ok(mut p) = n().try_cast::<GpuParticles2D>() {
        p.restart();
    } else if let Ok(mut p) = n().try_cast::<CpuParticles2D>() {
        p.restart();
    } else if let Ok(mut p) = n().try_cast::<AnimationPlayer>() {
        let auto = p.get_autoplay();
        if !auto.is_empty() {
            p.stop();
            p.play_ex().name(&auto).done();
        }
    } else if let Ok(mut p) = n().try_cast::<AudioStreamPlayer3D>() {
        if p.is_autoplay_enabled() {
            p.play();
        }
    } else if let Ok(mut p) = n().try_cast::<AudioStreamPlayer2D>()
        && p.is_autoplay_enabled()
    {
        p.play();
    }
    for i in 0..node.get_child_count() {
        if let Some(child) = node.get_child(i) {
            rewind(&child);
        }
    }
}

fn setting<T: FromGodot + Default>(
    config: &Gd<Resource>,
    key: impl FnOnce(&Keys) -> &StringName,
) -> T {
    KEYS.with(|k| read(config, key(k)))
}

impl GSSimFxDesk {
    fn holder(&self) -> Option<Gd<Node>> {
        self.owner
            .as_ref()
            .filter(|o| o.is_instance_valid())
            .cloned()
    }

    fn ground(&self) -> Option<Gd<Node>> {
        self.world
            .as_ref()
            .filter(|w| w.is_instance_valid())
            .cloned()
    }

    fn config(&self) -> Option<Gd<Resource>> {
        KEYS.with(|k| held(&self.holder()?, &k.config))
    }

    fn at_live(&self, serial: u64) -> Option<usize> {
        self.live.iter().position(|e| e.serial == serial)
    }

    /// Takes an effect off every list; its node is the caller's.
    fn forget(&mut self, index: usize) -> Live {
        let entry = self.live.remove(index);
        self.this_frame.retain(|s| s.serial != entry.serial);
        self.decals.retain(|s| *s != entry.serial);
        let count = self.concurrent.entry(entry.id.clone()).or_insert(1);
        *count = (*count - 1).max(0);
        entry
    }

    fn can_pool(&mut self, scene: &GString, node: &Gd<Node>) -> bool {
        if let Some(known) = self.poolable.get(scene) {
            return *known;
        }
        let plain = !has_script(node);
        self.poolable.insert(scene.clone(), plain);
        plain
    }

    /// Takes a node back into a pool. True when it was kept; it is still in the tree then.
    fn keeps(&mut self, entry: &Live, config: &Gd<Resource>) -> bool {
        let cap: i64 = setting(config, |k| &k.pool_per_scene);
        let scene = &entry.scene;
        let node = &entry.node;
        if cap <= 0
            || scene.is_empty()
            || node.is_queued_for_deletion()
            || node.get_parent().is_none()
            || node.get_parent() != self.ground()
        {
            return false;
        }
        if entry.decal {
            return setting(config, |k| &k.decal_pool)
                && self.can_pool(scene, node)
                && self
                    .idle
                    .keep(node, scene, setting(config, |k| &k.decal_pool_max_idle));
        }
        if !self.can_pool(scene, node)
            || self.pool.iter().filter(|(s, _)| s == scene).count() as i64 >= cap
        {
            return false;
        }
        self.pool.push((scene.clone(), node.clone()));
        true
    }

    fn retire(this: &mut Gd<Self>, index: usize) {
        let entry = this.bind_mut().forget(index);
        if !entry.node.is_instance_valid() {
            return;
        }
        let config = this.bind().config();
        let kept = config.is_some_and(|c| this.bind_mut().keeps(&entry, &c));
        let mut node = entry.node;
        if !kept {
            node.queue_free();
        } else if let Some(mut parent) = node.get_parent() {
            parent.remove_child(&node);
        }
    }

    fn retire_oldest(this: &mut Gd<Self>) -> bool {
        let oldest = {
            let desk = this.bind();
            if desk.live.is_empty() {
                return false;
            }
            desk.live.iter().position(|e| !e.decal).unwrap_or(0)
        };
        Self::retire(this, oldest);
        true
    }

    fn trim_decals(this: &mut Gd<Self>, most: i64) {
        loop {
            let oldest = {
                let desk = this.bind();
                match desk.decals.front() {
                    Some(serial) if desk.decals.len() as i64 > most => desk.at_live(*serial),
                    _ => return,
                }
            };
            match oldest {
                Some(index) => Self::retire(this, index),
                None => {
                    this.bind_mut().decals.pop_front();
                }
            }
        }
    }

    /// Takes back this frame's less important effects, lowest first and the newest of a tie first; all or nothing.
    fn make_room(this: &mut Gd<Self>, cost: i64, priority: i64) -> bool {
        let lower = {
            let desk = this.bind();
            let mut lower: Vec<(i64, usize, u64, i64)> = desk
                .this_frame
                .iter()
                .enumerate()
                .filter(|(_, s)| s.priority < priority)
                .map(|(i, s)| (s.priority, i, s.serial, s.cost))
                .collect();
            if desk.budget_left + lower.iter().map(|l| l.3).sum::<i64>() < cost {
                return false;
            }
            lower.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
            lower
        };
        for (_, _, serial, freed) in lower {
            if cost <= this.bind().budget_left {
                break;
            }
            let index = this.bind().at_live(serial);
            if let Some(index) = index {
                Self::retire(this, index);
            }
            this.bind_mut().budget_left += freed;
        }
        cost <= this.bind().budget_left
    }

    pub(crate) fn def(this: &mut Gd<Self>, id: &StringName) -> Option<Gd<Resource>> {
        let owner = this.bind().holder()?;
        let mut book: Gd<Resource> = KEYS.with(|k| held(&owner, &k.catalogue))?;
        if CATALOGUE.own(&book) != 0 {
            let found = KEYS.with(|k| book.call(&k.find, &[id.to_variant()]));
            return found.try_to::<Option<Gd<Resource>>>().ok().flatten();
        }
        let defs: VarArray = KEYS.with(|k| {
            array(
                book.get(&k.defs)
                    .try_to::<AnyArray>()
                    .unwrap_or_else(|_| crate::any_dict::no_array()),
            )
        });
        let stamp = (book.instance_id(), defs.len());
        let mut desk = this.bind_mut();
        if desk.indexed != Some(stamp) {
            desk.index.clear();
            for def in defs.iter_shared() {
                if let Ok(def) = def.try_to::<Gd<Resource>>() {
                    let name = KEYS.with(|k| read(&def, &k.id));
                    desk.index.insert(name, def);
                }
            }
            desk.indexed = Some(stamp);
        }
        desk.index.get(id).cloned()
    }

    fn tell(this: &Gd<Self>, id: &StringName, node: Option<&Gd<Node>>, why: &str) {
        let Some(mut owner) = this.bind().holder() else {
            return;
        };
        let node = node.map_or(Variant::nil(), ToGodot::to_variant);
        let args = [id.to_variant(), node, StringName::from(why).to_variant()];
        let signal = KEYS.with(|k| k.spawned.clone());
        owner.emit_signal(&signal, &args);
    }

    fn may_spawn(
        this: &mut Gd<Self>,
        def: &Def,
        config: &Gd<Resource>,
        at: Vector3,
    ) -> Result<(), &'static str> {
        if setting::<i64>(config, |k| &k.quality) < def.min_quality {
            return Err("quality");
        }
        if def.max_distance > 0.0 {
            let owner = this.bind().holder().ok_or("missing")?;
            let (eye, forward): (Vector3, Vector3) = KEYS.with(|k| {
                (
                    read(&owner, &k.viewer_position),
                    read(&owner, &k.viewer_forward),
                )
            });
            let to = at - eye;
            let far = f64::from(to.length());
            if far > def.max_distance * setting::<f64>(config, |k| &k.distance_scale) {
                return Err("distance");
            }
            if setting(config, |k| &k.cull_behind)
                && far > 1.0
                && forward.dot(to.normalized_or_zero()) < -0.2
            {
                return Err("behind");
            }
        }
        if def.max_concurrent > 0
            && this.bind().concurrent.get(&def.id).copied().unwrap_or(0) >= def.max_concurrent
        {
            return Err("concurrent");
        }
        // The budget before the instance cap: a request the budget refuses must not have retired anything.
        let short = def.cost > this.bind().budget_left;
        if short
            && setting::<i64>(config, |k| &k.frame_budget) > 0
            && !Self::make_room(this, def.cost, def.priority)
        {
            return Err("budget");
        }
        // The oldest goes, not the new one: an effect is worth seeing at the moment it happens.
        let most: i64 = setting(config, |k| &k.max_instances);
        let full = most > 0 && this.bind().live.len() as i64 >= most;
        if full && !Self::retire_oldest(this) {
            return Err("instances");
        }
        Ok(())
    }

    /// Before the node enters the tree, so nothing in it ever sees the origin.
    fn place(&self, node: &Gd<Node>, at: Transform3D) {
        if let Ok(mut node) = node.clone().try_cast::<Node3D>() {
            let parent = self.ground().and_then(|w| w.try_cast::<Node3D>().ok());
            node.set_transform(match parent {
                Some(p) if p.is_inside_tree() => p.get_global_transform().affine_inverse() * at,
                _ => at,
            });
        } else if let Ok(mut node) = node.clone().try_cast::<Node2D>() {
            let flat = Transform2D::from_angle_origin(
                at.basis.get_euler().y,
                Vector2::new(at.origin.x, at.origin.z),
            );
            let parent = self.ground().and_then(|w| w.try_cast::<Node2D>().ok());
            node.set_transform(match parent {
                Some(p) if p.is_inside_tree() => p.get_global_transform().affine_inverse() * flat,
                _ => flat,
            });
        }
    }

    fn packed(this: &mut Gd<Self>, scene: &GString) -> Option<Gd<PackedScene>> {
        if scene.is_empty() {
            return None;
        }
        if let Some(known) = this.bind().scenes.get(scene) {
            return Some(known.clone());
        }
        // Not an error: a client whose content is still arriving asks for scenes it does not have.
        let mut loader = ResourceLoader::singleton();
        if !loader.exists(scene) {
            return None;
        }
        let packed = loader.load(scene)?.try_cast::<PackedScene>().ok()?;
        this.bind_mut().scenes.insert(scene.clone(), packed.clone());
        Some(packed)
    }

    fn pools_decals(def: &Def, config: &Gd<Resource>) -> bool {
        def.pooled
            && def.kind == DECAL
            && setting(config, |k| &k.decal_pool)
            && setting::<i64>(config, |k| &k.pool_per_scene) > 0
    }

    /// With the ring full, the oldest live decal of the same scene moves instead of leaving the tree.
    fn move_oldest(&mut self, scene: &GString, most: i64) -> Option<Gd<Node>> {
        if !self.poolable.get(scene).copied().unwrap_or(true) || (self.decals.len() as i64) < most {
            return None;
        }
        let world = self.ground()?;
        let index = self.decals.iter().find_map(|serial| {
            let at = self.at_live(*serial)?;
            let entry = &self.live[at];
            (entry.scene == *scene
                && entry.node.is_instance_valid()
                && entry.node.get_parent().as_ref() == Some(&world)
                && !entry.node.is_queued_for_deletion())
            .then_some(at)
        })?;
        Some(self.forget(index).node)
    }

    fn take_pooled(&mut self, scene: &GString) -> Option<Gd<Node>> {
        while let Some(at) = self.pool.iter().rposition(|(s, _)| s == scene) {
            let (_, node) = self.pool.remove(at);
            if node.is_instance_valid() {
                return Some(node);
            }
        }
        None
    }

    fn instance(
        this: &mut Gd<Self>,
        def: &Def,
        config: &Gd<Resource>,
        at: Transform3D,
    ) -> Option<Gd<Node>> {
        let packed = Self::packed(this, &def.scene)?;
        let mut world = this.bind().ground()?;
        let mut again = false;
        let node = if Self::pools_decals(def, config) {
            let mut desk = this.bind_mut();
            let moved = desk.move_oldest(&def.scene, setting(config, |k| &k.max_decals));
            if let Some(mut node) = moved {
                desk.idle.reset(&mut node, &def.scene, &packed);
                desk.place(&node, at);
                desk.decals_reused += 1;
                return Some(node);
            }
            match desk.idle.take(&def.scene) {
                Some(mut node) => {
                    desk.idle.reset(&mut node, &def.scene, &packed);
                    desk.decals_reused += 1;
                    node
                }
                None => {
                    drop(desk);
                    packed.instantiate()?
                }
            }
        } else {
            let pooled = def.pooled && def.kind != DECAL;
            let kept = if pooled {
                this.bind_mut().take_pooled(&def.scene)
            } else {
                None
            };
            again = kept.is_some();
            match kept {
                Some(node) => node,
                None => packed.instantiate()?,
            }
        };
        this.bind().place(&node, at);
        world.add_child(&node);
        if again {
            rewind(&node);
        }
        Some(node)
    }

    fn put(
        this: &mut Gd<Self>,
        id: &StringName,
        at: Transform3D,
        scale_hint: f64,
    ) -> Option<Gd<Node>> {
        let Some(found) = Self::def(this, id) else {
            Self::tell(this, id, None, "unknown");
            return None;
        };
        let def = Def::of(&found);
        match def.kind {
            SHAKE => {
                let trauma: f64 = KEYS.with(|k| read(&found, &k.shake_trauma));
                let shake = this.bind().shake.clone();
                if let Some(mut shake) = shake {
                    shake.bind_mut().hit(trauma * scale_hint);
                }
                Self::tell(this, id, None, "ok");
                return None;
            }
            SCREEN => {
                Self::light_up(this, id, &found);
                return None;
            }
            _ => {}
        }
        let config = this.bind().config()?;
        if let Err(why) = Self::may_spawn(this, &def, &config, at.origin) {
            Self::tell(this, id, None, why);
            return None;
        }
        let Some(node) = Self::instance(this, &def, &config, at) else {
            Self::tell(this, id, None, "missing");
            return None;
        };
        let decal = def.kind == DECAL;
        {
            let mut desk = this.bind_mut();
            desk.budget_left -= def.cost;
            *desk.concurrent.entry(id.clone()).or_insert(0) += 1;
            desk.serial += 1;
            let serial = desk.serial;
            desk.this_frame.push(Spent {
                serial,
                cost: def.cost,
                priority: def.priority,
            });
            desk.live.push(Live {
                serial,
                id: id.clone(),
                node: node.clone(),
                expires: now() + def.lifetime_ms,
                decal,
                scene: if def.pooled {
                    def.scene
                } else {
                    GString::new()
                },
            });
            if decal {
                desk.decals.push_back(serial);
            }
        }
        if decal {
            Self::trim_decals(this, setting(&config, |k| &k.max_decals));
        }
        Self::tell(this, id, Some(&node), "ok");
        Some(node)
    }

    fn surface(&self, at: Transform3D) -> Option<VarDictionary> {
        let owner = self.holder()?;
        let world = owner.get_viewport()?.get_world_3d()?;
        if !at.origin.is_finite() {
            return None;
        }
        let (mask, reach): (i64, f64) = KEYS.with(|k| {
            (
                read(&owner, &k.decal_surface_mask),
                read(&owner, &k.decal_reach),
            )
        });
        let step = -at.basis.col_c().normalized_or_zero() * reach as f32;
        let mut ray = PhysicsRayQueryParameters3D::create(at.origin - step, at.origin + step)?;
        ray.set_collision_mask(mask as u32);
        ray.set_collide_with_areas(false);
        let found = world.get_direct_space_state()?.intersect_ray(&ray);
        let body: Gd<Object> = found.get("collider")?.try_to().ok()?;
        let person = body.clone().try_cast::<CharacterBody3D>().is_ok()
            || body.try_cast::<PhysicalBone3D>().is_ok();
        (!person).then_some(found)
    }

    /// An effect on the surface under `at`; `fit` turns and moves it onto the surface. A mark on a thing that moves goes
    /// with it.
    fn put_on(
        this: &mut Gd<Self>,
        id: &StringName,
        at: Transform3D,
        fit: bool,
    ) -> Option<Gd<Node>> {
        let owner = this.bind().holder()?;
        if KEYS.with(|k| read::<i64>(&owner, &k.decal_surface_mask)) == 0 {
            return Self::put(this, id, at, 1.0);
        }
        let found = this.bind().surface(at);
        let Some(hit) = found else {
            Self::tell(this, id, None, "no_surface");
            return None;
        };
        let part = |key: &str| {
            hit.get(key)
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or_default()
        };
        let at = if fit {
            facing(part("normal"), part("position"))
        } else {
            at
        };
        let mut node = Self::put(this, id, at, 1.0)?;
        let body = hit
            .get("collider")
            .and_then(|v| v.try_to::<Gd<Node3D>>().ok());
        if let Some(body) = body {
            let moves = body.clone().try_cast::<RigidBody3D>().is_ok()
                || body.clone().try_cast::<AnimatableBody3D>().is_ok();
            if moves {
                node.reparent(&body);
            }
        }
        Some(node)
    }

    /// Marks at every row's points; each pair is a point's key and its normal's.
    fn marks(this: &mut Gd<Self>, rows: &VarArray, id: &StringName, sides: &[(&str, &str)]) -> i64 {
        let wanted = this
            .bind()
            .config()
            .is_some_and(|c| setting(&c, |k| &k.penetration_decals));
        if !wanted {
            return 0;
        }
        let mut placed = 0;
        for row in rows.iter_shared() {
            let row = element(&row);
            for (point, normal) in sides {
                let normal = row
                    .get(*normal)
                    .and_then(|v| v.try_to::<Vector3>().ok())
                    .unwrap_or_default();
                let Some(point) = row.get(*point).and_then(|v| v.try_to::<Vector3>().ok()) else {
                    continue;
                };
                if normal.length_squared() < 0.25 {
                    continue;
                }
                let normal = normal.normalized();
                if Self::put_on(this, id, facing(normal, point + normal * 0.05), true).is_some() {
                    placed += 1;
                }
            }
        }
        placed
    }

    fn light_up(this: &mut Gd<Self>, id: &StringName, def: &Gd<Resource>) -> bool {
        let (peak, colour, decay): (f64, Color, i64) = KEYS.with(|k| {
            (
                read(def, &k.flash_peak),
                read(def, &k.flash_colour),
                read(def, &k.flash_decay_ms),
            )
        });
        let Some(config) = this.bind().config() else {
            return false;
        };
        // No more than so many flashes in any one second; the published photosensitivity guidance is three.
        let now = now();
        let allowed = setting(&config, |k| &k.allow_flashes) && {
            let mut desk = this.bind_mut();
            desk.flash_times.retain(|t| now - t <= 1000);
            let most: i64 = setting(&config, |k| &k.flashes_per_second);
            most <= 0 || (desk.flash_times.len() as i64) < most
        };
        let peak = if allowed {
            peak.min(setting(&config, |k| &k.flash_cap))
        } else {
            0.0
        };
        if allowed {
            let mut desk = this.bind_mut();
            desk.flash_times.push(now);
            desk.flash_colour = Color {
                a: peak as f32,
                ..colour
            };
            desk.flash_decay_ms = decay;
        }
        let Some(mut owner) = this.bind().holder() else {
            return allowed;
        };
        let signal = KEYS.with(|k| k.flashed.clone());
        owner.emit_signal(
            &signal,
            &[
                id.to_variant(),
                colour.to_variant(),
                peak.to_variant(),
                allowed.to_variant(),
            ],
        );
        allowed
    }

    fn drop_pools(this: &mut Gd<Self>) {
        let (kept, idle) = {
            let mut desk = this.bind_mut();
            (std::mem::take(&mut desk.pool), desk.idle.drain())
        };
        for (_, mut node) in kept {
            if node.is_instance_valid() {
                node.queue_free();
            }
        }
        for node in idle {
            if node.is_instance_valid() {
                node.free();
            }
        }
    }
}

#[godot_api]
impl GSSimFxDesk {
    /// Whose settings and signals these are, and the node effects are added under.
    #[func]
    fn setup(&mut self, owner: Gd<Node>, world: Gd<Node>) {
        crate::calls::hit("GSSimFxDesk.setup");
        self.owner = Some(owner);
        self.world = Some(world);
        self.budget_left = self
            .config()
            .map_or(0, |c| setting(&c, |k| &k.frame_budget));
    }

    /// One frame: shake and flash fade, effects whose time is up leave, the decal ring is trimmed, the budget renews.
    #[func(gd_self)]
    pub(crate) fn advance(mut this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimFxDesk.advance");
        let Some(config) = this.bind().config() else {
            return;
        };
        let shake = this.bind().shake.clone();
        if let Some(mut shake) = shake {
            let mut shake = shake.bind_mut();
            shake.set_strength(setting(&config, |k| &k.shake_scale));
            shake.step(delta);
        }
        let time = now();
        let due: Vec<u64> = {
            let mut desk = this.bind_mut();
            if desk.flash_colour.a > 0.0 {
                let fade = delta * 1000.0 / (desk.flash_decay_ms as f64).max(1.0);
                desk.flash_colour.a = (f64::from(desk.flash_colour.a) - fade).max(0.0) as f32;
            }
            desk.live
                .iter()
                .filter(|e| time >= e.expires || !e.node.is_instance_valid())
                .map(|e| e.serial)
                .collect()
        };
        for serial in due.into_iter().rev() {
            let index = this.bind().at_live(serial);
            if let Some(index) = index {
                Self::retire(&mut this, index);
            }
        }
        // A lowered cap applies from the next frame, not only at the next decal.
        Self::trim_decals(&mut this, setting(&config, |k| &k.max_decals));
        let budget: i64 = setting(&config, |k| &k.frame_budget);
        let mut desk = this.bind_mut();
        desk.this_frame.clear();
        desk.budget_left = if budget > 0 { budget } else { 1 << 30 };
    }

    #[func(gd_self)]
    pub(crate) fn spawn(
        mut this: Gd<Self>,
        id: StringName,
        at: Transform3D,
        scale_hint: f64,
    ) -> Option<Gd<Node>> {
        crate::calls::hit("GSSimFxDesk.spawn");
        Self::put(&mut this, &id, at, scale_hint)
    }

    /// An effect at a 2D position on the XZ plane, turned by `rotation`.
    #[func(gd_self)]
    pub(crate) fn spawn_2d(
        mut this: Gd<Self>,
        id: StringName,
        at: Vector2,
        rotation: f64,
    ) -> Option<Gd<Node>> {
        crate::calls::hit("GSSimFxDesk.spawn_2d");
        let at = Transform3D::new(
            Basis::from_axis_angle(Vector3::UP, rotation as f32),
            Vector3::new(at.x, 0.0, at.y),
        );
        Self::put(&mut this, &id, at, 1.0)
    }

    #[func(gd_self)]
    pub(crate) fn spawn_on(
        mut this: Gd<Self>,
        id: StringName,
        at: Transform3D,
        fit: bool,
    ) -> Option<Gd<Node>> {
        crate::calls::hit("GSSimFxDesk.spawn_on");
        Self::put_on(&mut this, &id, at, fit)
    }

    /// The surface within reach of `at`, as the engine's hit; empty with none, or on a person.
    #[func]
    fn surface_at(&self, at: Transform3D) -> VarDictionary {
        crate::calls::hit("GSSimFxDesk.surface_at");
        self.surface(at).unwrap_or_default()
    }

    #[func(gd_self)]
    pub(crate) fn penetrations(mut this: Gd<Self>, rows: AnyArray, id: StringName) -> i64 {
        crate::calls::hit("GSSimFxDesk.penetrations");
        Self::marks(
            &mut this,
            &array(rows),
            &id,
            &[("entry", "entry_normal"), ("exit", "exit_normal")],
        )
    }

    #[func(gd_self)]
    pub(crate) fn ricochets(mut this: Gd<Self>, rows: AnyArray, id: StringName) -> i64 {
        crate::calls::hit("GSSimFxDesk.ricochets");
        Self::marks(&mut this, &array(rows), &id, &[("point", "normal")])
    }

    #[func(gd_self)]
    fn shake_at(mut this: Gd<Self>, id: StringName, position: Vector3, falloff: f64) {
        crate::calls::hit("GSSimFxDesk.shake_at");
        let Some(def) = Self::def(&mut this, &id) else {
            return;
        };
        let trauma: f64 = KEYS.with(|k| read(&def, &k.shake_trauma));
        let (owner, shake) = (this.bind().holder(), this.bind().shake.clone());
        let (Some(owner), Some(mut shake)) = (owner, shake) else {
            return;
        };
        if trauma > 0.0 {
            let eye: Vector3 = KEYS.with(|k| read(&owner, &k.viewer_position));
            shake
                .bind_mut()
                .hit_at(trauma, f64::from(eye.distance_to(position)), falloff);
        }
    }

    #[func(gd_self)]
    pub(crate) fn flash(mut this: Gd<Self>, id: StringName) -> bool {
        crate::calls::hit("GSSimFxDesk.flash");
        match Self::def(&mut this, &id) {
            Some(def) => Self::light_up(&mut this, &id, &def),
            None => false,
        }
    }

    /// Builds idle decals of an effect while loading. Below 0 takes the setting's count.
    #[func(gd_self)]
    fn prefill(mut this: Gd<Self>, id: StringName, count: i64) -> i64 {
        crate::calls::hit("GSSimFxDesk.prefill");
        let Some(def) = Self::def(&mut this, &id).map(|d| Def::of(&d)) else {
            return 0;
        };
        let Some(config) = this.bind().config() else {
            return 0;
        };
        if !Self::pools_decals(&def, &config) {
            return 0;
        }
        let Some(packed) = Self::packed(&mut this, &def.scene) else {
            return 0;
        };
        let known = this.bind().poolable.get(&def.scene).copied();
        let plain = known.unwrap_or_else(|| {
            let Some(probe) = packed.instantiate() else {
                return false;
            };
            let plain = this.bind_mut().can_pool(&def.scene, &probe);
            probe.free();
            plain
        });
        if !plain {
            return 0;
        }
        let want = if count < 0 {
            setting(&config, |k| &k.decal_prefill)
        } else {
            count
        };
        let mut desk = this.bind_mut();
        let want = want.min(setting(&config, |k| &k.max_decals)) - desk.idle.count(&def.scene);
        desk.idle.fill(
            &def.scene,
            &packed,
            want,
            setting(&config, |k| &k.decal_pool_max_idle),
        )
    }

    #[func(gd_self)]
    fn clear(mut this: Gd<Self>) {
        crate::calls::hit("GSSimFxDesk.clear");
        loop {
            let left = this.bind().live.len();
            if left == 0 {
                break;
            }
            Self::retire(&mut this, left - 1);
        }
        Self::drop_pools(&mut this);
        let shake = this.bind().shake.clone();
        if let Some(mut shake) = shake {
            shake.bind_mut().still();
        }
        let mut desk = this.bind_mut();
        desk.decals.clear();
        desk.concurrent.clear();
        desk.flash_colour.a = 0.0;
    }

    #[func(gd_self)]
    fn clear_pool(mut this: Gd<Self>) {
        crate::calls::hit("GSSimFxDesk.clear_pool");
        Self::drop_pools(&mut this);
    }

    #[func]
    fn pooled_count(&self) -> i64 {
        crate::calls::hit("GSSimFxDesk.pooled_count");
        self.pool.len() as i64 + self.idle.count(&GString::new())
    }

    #[func]
    fn decal_pool_idle(&self, scene: GString) -> i64 {
        crate::calls::hit("GSSimFxDesk.decal_pool_idle");
        self.idle.count(&scene)
    }

    #[func]
    fn live_count(&self) -> i64 {
        crate::calls::hit("GSSimFxDesk.live_count");
        self.live.len() as i64
    }

    #[func]
    fn decal_count(&self) -> i64 {
        crate::calls::hit("GSSimFxDesk.decal_count");
        self.decals.len() as i64
    }

    #[func]
    fn budget_left(&self) -> i64 {
        crate::calls::hit("GSSimFxDesk.budget_left");
        self.budget_left
    }
}
