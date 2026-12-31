//! `GSSimMapVolumes`: a tick of a map's trigger volumes and soundscapes (`GSMapVolumes`), and `GSSimTouchDoors`: a tick
//! of its touch doors (`GSMapTouchDoors`). Each gathers the bodies, finds who touches what and calls the script only
//! for who enters or leaves a volume, an output that fires, a soundscape that changed or a door that is touched: what
//! happens then is the map's rule. [`world`] is the whole tick of a map (`GSMapWorld.step`).

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_volumes::brushes::{
    COLUMN_SLACK, Plane as Side, boxed, side, touches_body, touches_swept,
};
use gs_sim_volumes::scapes::{Scape, nearest};
use gs_sim_volumes::{Bounds, VolumeSet};

use crate::map_movers::{GSSimMapMovers, Now};
use crate::map_touch::{Carried, Rules, flag, key, text};
use crate::stock::Stock;

static WORLD: Stock = Stock::new("gs_map_world.gd", &["step"]);
static VOLUMES: Stock = Stock::new(
    "gs_map_volumes.gd",
    &["step", "_native_ready", "_bind_movers"],
);
static SCAPE: Stock = Stock::new("gs_map_soundscape.gd", &[]);
static MOVER: Stock = Stock::new("gs_map_mover_node.gd", &[]);

/// Update the typed arrays in place. They are also visible to custom map entities.
fn select(owner: &Gd<Object>, io: &Gd<Object>, field: &str, class: &Stock) -> Option<AnyArray> {
    let entities = io.get("entities").try_to::<AnyArray>().ok()?;
    let list = owner.get(field);
    list.call("clear", &[]);
    for entity in entities.iter_shared() {
        if let Ok(node) = entity.try_to::<Gd<Object>>()
            && class.extends(&node)
        {
            list.call("append", &[entity]);
        }
    }
    list.try_to().ok()
}

fn bind_movers(owner: &mut Gd<Object>, io: &Gd<Object>) {
    if VOLUMES.own(owner) & 4 != 0 || !VOLUMES.extends(owner) {
        owner.call("_bind_movers", &[]);
        return;
    }
    owner.set("_movers_checked", &true.to_variant());
    let (Some(nodes), Ok(mut movers), Ok(entity), Ok(mover)) = (
        select(owner, io, "_mover_nodes", &MOVER),
        owner.get("_mover_push").try_to::<Gd<GSSimMapMovers>>(),
        io.get("GSMapEntity").try_to::<Gd<Script>>(),
        io.get("GSMapMoverNode").try_to::<Gd<Script>>(),
    ) else {
        return;
    };
    movers
        .bind_mut()
        .set_movers(nodes.to_variant(), entity, mover);
}

fn v3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn float(v: &Variant) -> Option<f64> {
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
}

/// Whether the dictionary or array `name` of `o` holds anything.
fn holds(o: &Gd<Object>, name: &str) -> bool {
    let v = o.get(name);
    if let Ok(d) = v.try_to::<AnyDictionary>() {
        return !d.is_empty();
    }
    v.try_to::<AnyArray>().is_ok_and(|a| !a.is_empty())
}

/// `GSMapEntity.state_rev`: it moves when an entity's parent, state or place may have changed.
fn state_rev(entity: &Gd<Script>) -> i64 {
    entity.get("state_rev").try_to().unwrap_or(0)
}

/// Changes of any entity's parent; a gs-map without that count (API 71) counts them in `state_rev`.
fn parents_rev(entity: &Gd<Script>) -> i64 {
    entity
        .get("parents_rev")
        .try_to()
        .unwrap_or_else(|_| state_rev(entity))
}

/// The keys of a body's record, made once.
struct Keys {
    position: Variant,
    height: Variant,
    radius: Variant,
    kind: Variant,
    id: Variant,
    body: Variant,
}

impl Default for Keys {
    fn default() -> Self {
        let key = |k: &str| GString::from(k).to_variant();
        Self {
            position: key("position"),
            height: key("height"),
            radius: key("radius"),
            kind: key("kind"),
            id: key("id"),
            body: key("body"),
        }
    }
}

impl Keys {
    fn feet(&self, info: &AnyDictionary) -> Vector3 {
        info.get(&self.position)
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default()
    }

    fn number(info: &AnyDictionary, key: &Variant, or: f64) -> f64 {
        info.get(key).and_then(|v| float(&v)).unwrap_or(or)
    }

    fn is_player(&self, info: &AnyDictionary) -> bool {
        info.get(&self.kind)
            .is_none_or(|v| v.to_string() == "player")
    }
}

fn records(bodies: &Variant) -> Vec<AnyDictionary> {
    let Ok(list) = bodies.try_to::<AnyArray>() else {
        return Vec::new();
    };
    list.iter_shared()
        .filter_map(|v| v.try_to::<AnyDictionary>().ok())
        .collect()
}

/// How far a body whose record has no radius reaches to each side.
const RADIUS: f64 = 0.4;

/// One volume node.
struct Volume {
    node: Gd<Object>,
    rules: Rules,
    brushes: Vec<Vec<Side>>,
    /// Its box covers every brush; without one every body gets the exact test.
    boxed: bool,
    /// It hangs from a mover, or its parent changed: the rules say where it is now.
    hung: bool,
    /// Somebody is inside.
    holds: bool,
}

impl Volume {
    fn read(node: Gd<Object>, set: &mut VolumeSet) -> Self {
        let mut node = node;
        let cull: Aabb = node.call("cull_box", &[]).try_to().unwrap_or_default();
        set.add(Bounds::from_position_size(v3(cull.position), v3(cull.size)));
        let mut brushes = Vec::new();
        if let Ok(volume) = node.get("volume").try_to::<Gd<Object>>()
            && let Ok(list) = volume.get("_brushes").try_to::<AnyArray>()
        {
            for planes in list.iter_shared() {
                let planes = planes.try_to::<AnyArray>().ok();
                let sides = planes
                    .iter()
                    .flat_map(|p| p.iter_shared())
                    .filter_map(|p| p.try_to::<Plane>().ok())
                    .map(|p| [p.normal.x, p.normal.y, p.normal.z, p.d]);
                brushes.push(boxed(sides.collect()));
            }
        }
        Self {
            rules: Rules::read(&node),
            boxed: node.get("_culls").try_to::<i64>().unwrap_or(0) == 1,
            holds: holds(&node, "inside"),
            // The first step of each finds what it hangs from.
            hung: true,
            brushes,
            node,
        }
    }

    fn touched(
        &self,
        feet: Vector3,
        height: f64,
        radius: f64,
        carried: Option<&Transform3D>,
    ) -> bool {
        let Some(inv) = carried else {
            return touches_body(&self.brushes, v3(feet), height, radius);
        };
        let from = *inv * (feet - Vector3::new(0.0, COLUMN_SLACK as f32, 0.0));
        let span = inv.basis * Vector3::new(0.0, (height + COLUMN_SLACK) as f32, 0.0);
        let r = side(radius);
        let sides = [Vector3::RIGHT, Vector3::BACK].map(|way| v3(inv.basis * way * r));
        touches_swept(&self.brushes, v3(from), v3(span), &sides)
    }
}

/// What a map's volumes hold.
#[derive(Default)]
struct Volumes {
    keys: Keys,
    set: VolumeSet,
    volumes: Vec<Volume>,
    feet: PackedVector3Array,
    heights: PackedFloat32Array,
    radii: PackedFloat32Array,
    /// `GSMapEntity.parents_rev` the volumes' parents were read at.
    volumes_rev: i64,
    /// `GSMapEntity.state_rev` the soundscapes were read at.
    scapes_rev: Option<i64>,
    scapes: Vec<Gd<Object>>,
    /// The soundscapes that could cover anybody, and who was put inside each.
    live: Vec<Scape>,
    live_of: Vec<(usize, AnyDictionary)>,
    /// Whether an OnPlay of a soundscape is linked to anything, and the `state_rev` it was found at.
    wired: (Option<i64>, bool),
    /// The map's env_fire entities and the entity count they were gathered at.
    fires: Vec<Gd<Object>>,
    fires_seen: Option<usize>,
    /// The script `GSMapEntity`.
    entity: Option<Gd<Script>>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapVolumes {
    /// Taken out while `step` runs: what an output does may come back in.
    #[init(val = Some(Box::default()))]
    all: Option<Box<Volumes>>,
}

/// The script file `name` among the bases of `o`'s script.
fn base_named(o: &Gd<Object>, name: &str) -> Option<Gd<Script>> {
    let mut at = o.get_script();
    while let Some(s) = at {
        if s.get_path().to_string().rsplit('/').next() == Some(name) {
            return Some(s);
        }
        at = s.get_base_script();
    }
    None
}

static EFFECT: Stock = Stock::new("gs_map_effect.gd", &[]);

/// Where a body is hurt from: its middle, at its feet as they are now.
fn middle(keys: &Keys, info: &AnyDictionary) -> Vector3 {
    keys.feet(info) + Vector3::new(0.0, 0.9, 0.0)
}

impl Volumes {
    /// `io.damage(body, amount, kind, attacker)` of one body: the map's rule, run for a hit only.
    fn damage(io: &mut Gd<Object>, body: Variant, amount: f64, kind: &Variant, by: &Variant) {
        io.call(
            "damage",
            &[body, amount.to_variant(), kind.clone(), by.clone()],
        );
    }

    /// Burns the bodies standing in an env_fire, every `fire_period` seconds.
    fn fires(&mut self, owner: &Gd<Object>, io: &mut Gd<Object>, list: &[AnyDictionary]) {
        let period = float(&owner.get("fire_period")).unwrap_or(0.5);
        let rate = float(&io.get("rate")).unwrap_or(0.0);
        let ticks = (period * rate).round() as i64;
        let now: i64 = io.get("now").try_to().unwrap_or(0);
        if now % ticks.max(1) != 0 {
            return;
        }
        let Ok(entities) = io.get("entities").try_to::<AnyArray>() else {
            return;
        };
        if self.fires_seen != Some(entities.len()) {
            self.fires_seen = Some(entities.len());
            self.fires = entities
                .iter_shared()
                .filter_map(|e| e.try_to::<Gd<Object>>().ok())
                .filter(|e| {
                    EFFECT.extends(e)
                        && text(e, "classname").to_string().to_lowercase() == "env_fire"
                })
                .collect();
        }
        let radius = float(&owner.get("fire_radius_units")).unwrap_or(64.0);
        let unit = float(&io.get("unit_scale")).unwrap_or(1.0);
        let io_arg = io.to_variant();
        let burn = GString::from("burn").to_variant();
        let number = |e: &Gd<Object>, name: &str, or: f64| {
            let said = key(e, name);
            if said.is_empty() { or } else { said.to_float() }
        };
        for e in &mut self.fires {
            if !flag(e, "alive") || !flag(e, "enabled") {
                continue;
            }
            let scale = number(e, "damagescale", 1.0);
            if scale <= 0.0 {
                continue;
            }
            let at: Vector3 = e
                .call("origin", std::slice::from_ref(&io_arg))
                .try_to()
                .unwrap_or_default();
            let r = number(e, "firesize", radius).max(1.0) * unit;
            let by = e.to_variant();
            for info in list {
                if f64::from(middle(&self.keys, info).distance_to(at)) <= r {
                    let body = info.get(&self.keys.body).unwrap_or_default();
                    Self::damage(io, body, 10.0 * period * scale, &burn, &by);
                }
            }
        }
    }

    /// The queued explosions against the bodies; what they queue in turn waits for the next step.
    fn blasts(&self, io: &mut Gd<Object>, list: &[AnyDictionary]) {
        let Ok(queue) = io.get("area_damage").try_to::<AnyArray>() else {
            return;
        };
        if queue.is_empty() {
            return;
        }
        io.set("area_damage", &VarArray::new().to_variant());
        for blast in queue
            .iter_shared()
            .filter_map(|b| b.try_to::<AnyDictionary>().ok())
        {
            let key = |k: &str| {
                blast
                    .get(&GString::from(k).to_variant())
                    .unwrap_or_default()
            };
            let origin: Vector3 = key("origin").try_to().unwrap_or_default();
            let radius = float(&key("radius")).unwrap_or(0.0);
            let amount = float(&key("amount")).unwrap_or(0.0);
            let kind = GString::from(&key("kind").to_string()).to_variant();
            let by = key("source");
            for info in list {
                let d = f64::from(middle(&self.keys, info).distance_to(origin));
                if d <= radius {
                    let body = info.get(&self.keys.body).unwrap_or_default();
                    let dealt = amount * (1.0 - 0.5 * d / radius.max(0.001));
                    Self::damage(io, body, dealt, &kind, &by);
                }
            }
        }
    }

    /// The bodies as columns, for the volumes and for the movers.
    fn gather(&mut self, list: &[AnyDictionary]) {
        let k = &self.keys;
        self.feet = list.iter().map(|i| k.feet(i)).collect();
        self.heights = list
            .iter()
            .map(|i| Keys::number(i, &k.height, 1.8) as f32)
            .collect();
        self.radii = list
            .iter()
            .map(|i| Keys::number(i, &k.radius, RADIUS) as f32)
            .collect();
    }

    /// Every volume for the bodies `list`, in map order.
    fn touch(&mut self, io: &mut Gd<Object>, list: &[AnyDictionary]) {
        let now = Now::read(io.clone());
        let feet: Vec<[f32; 3]> = self.feet.as_slice().iter().map(|v| v3(*v)).collect();
        let near = self
            .set
            .touched_bodies(&feet, self.heights.as_slice(), self.radii.as_slice());
        let everybody: Vec<i32> = (0..list.len() as i32).collect();
        let mut at = 0;
        for i in 0..self.volumes.len() {
            let rev = self.entity.as_ref().map_or(0, parents_rev);
            if rev != self.volumes_rev {
                self.volumes_rev = rev;
                for v in &mut self.volumes {
                    v.hung = v.hung || v.rules.moved_house();
                }
            }
            let mut columns: &[i32] = &[];
            if near.get(at) == Some(&(i as i32)) {
                let end = at + 2 + near[at + 1] as usize;
                columns = &near[at + 2..end];
                at = end;
            }
            let v = &mut self.volumes[i];
            let mut carried: Option<Carried> = None;
            if v.hung {
                if !v.rules.active() {
                    if v.holds {
                        v.holds = v.rules.step(&mut v.node, io, list, &[], None);
                    }
                    continue;
                }
                carried = v.rules.follow(&mut v.node, &now);
                v.hung = carried.is_some();
            }
            if v.hung || !v.boxed {
                columns = &everybody;
            }
            // The positions as they are now: a volume before this one may have moved a body.
            let who: Vec<i32> = columns
                .iter()
                .copied()
                .filter(|&k| {
                    let info = &list[k as usize];
                    let height = Keys::number(info, &self.keys.height, 1.8);
                    let radius = f64::from(self.radii.as_slice()[k as usize]);
                    let inv = carried.as_ref().map(|c| &c.inv);
                    v.touched(self.keys.feet(info), height, radius, inv)
                })
                .collect();
            if who.is_empty() && !v.holds {
                continue;
            }
            v.holds = v.rules.step(&mut v.node, io, list, &who, carried.as_ref());
        }
    }

    /// Whether an OnPlay of a soundscape is linked: map logic runs on it even with no listener.
    fn scapes_wired(&mut self) -> bool {
        let rev = self.entity.as_ref().map(state_rev);
        if self.wired.0 != rev || rev.is_none() {
            let output = "output".to_variant();
            let plays = |link: Variant| {
                link.try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|link| link.get(&output))
                    .is_some_and(|name| name.to_string() == "onplay")
            };
            let wired = self.scapes.iter().any(|s| {
                s.get("links")
                    .try_to::<AnyArray>()
                    .is_ok_and(|links| links.iter_shared().any(plays))
            });
            self.wired = (rev, wired);
        }
        self.wired.1
    }

    /// The soundscape each player of `list` hears; the owner's `_hear` runs for one that changed.
    fn hear(&mut self, owner: &mut Gd<Object>, list: &[AnyDictionary]) {
        if self.scapes.is_empty() {
            return;
        }
        let rev = self.entity.as_ref().map(state_rev);
        if rev != self.scapes_rev || rev.is_none() {
            self.scapes_rev = rev;
            self.read_scapes(&owner.get("io"));
        }
        let Ok(heard) = owner.get("_heard").try_to::<AnyDictionary>() else {
            return;
        };
        for (info, feet) in list.iter().zip(self.feet.as_slice()) {
            if !self.keys.is_player(info) {
                continue;
            }
            let id = info.get(&self.keys.id).unwrap_or_default();
            let best = nearest(v3(*feet), &self.live, |j| {
                self.live_of[j].1.contains_key(&id)
            });
            let best = best.map(|j| self.scapes[self.live_of[j].0].clone());
            let before = heard.get(&id).and_then(|v| v.object_id_unchecked());
            if best.as_ref().map(Gd::instance_id) == before {
                continue;
            }
            owner.call("_hear", &[info.to_variant(), best.to_variant()]);
        }
    }

    fn read_scapes(&mut self, io: &Variant) {
        self.live.clear();
        self.live_of.clear();
        let unit = io
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|o| float(&o.get("unit_scale")))
            .unwrap_or(1.0);
        for (j, s) in self.scapes.iter_mut().enumerate() {
            let listeners: AnyDictionary = s
                .get("listeners")
                .try_to()
                .unwrap_or_else(|_| VarDictionary::new().upcast_any_dictionary());
            let (triggerable, heard) = (flag(s, "triggerable"), flag(s, "_heard"));
            if !flag(s, "alive")
                || !flag(s, "enabled")
                || (triggerable && !heard && listeners.is_empty())
            {
                continue;
            }
            let radius = float(&s.get("radius")).unwrap_or(0.0);
            let at: Vector3 = s
                .call("origin", std::slice::from_ref(io))
                .try_to()
                .unwrap_or_default();
            self.live.push(Scape {
                at: v3(at),
                reach: if radius < 0.0 {
                    f64::INFINITY
                } else {
                    radius * unit
                },
                triggerable,
                heard,
            });
            self.live_of.push((j, listeners));
        }
    }
}

#[godot_api]
impl GSSimMapVolumes {
    /// Takes the volume nodes of [param nodes], in map order; again when a node is added.
    #[func]
    fn set_nodes(&mut self, nodes: AnyArray) {
        crate::calls::hit("GSSimMapVolumes.set_nodes");
        let Some(all) = &mut self.all else {
            return;
        };
        all.set.clear();
        all.volumes = nodes
            .iter_shared()
            .filter_map(|n| n.try_to::<Gd<Object>>().ok())
            .map(|n| Volume::read(n, &mut all.set))
            .collect();
    }

    /// Takes the map's soundscapes, in map order.
    #[func]
    fn set_scapes(&mut self, scapes: AnyArray) {
        crate::calls::hit("GSSimMapVolumes.set_scapes");
        let Some(all) = &mut self.all else {
            return;
        };
        all.scapes_rev = None;
        all.wired.0 = None;
        all.scapes = scapes
            .iter_shared()
            .filter_map(|s| s.try_to::<Gd<Object>>().ok())
            .collect();
    }

    /// One tick of [param owner], a GSMapVolumes, for [param bodies], each as its box ([code]radius[/code], 0.4 m
    /// without one): every volume in map order, the fires and the queued explosions, what each player hears, the
    /// movers' push, then what all of it fired. A step from inside a step does nothing.
    #[func(gd_self)]
    fn step(mut this: Gd<Self>, owner: Gd<Object>, bodies: Variant) {
        crate::calls::hit("GSSimMapVolumes.step");
        let mut owner = owner;
        let Ok(mut io) = owner.get("io").try_to::<Gd<Object>>() else {
            return;
        };
        let count = owner.get("nodes").try_to::<AnyArray>();
        let count = count.map_or(0, |n| n.len() as i64);
        if owner.get("_given").try_to::<i64>().ok() != Some(count) {
            if VOLUMES.own(&owner) & 2 != 0 || !VOLUMES.extends(&owner) {
                owner.call("_native_ready", &[]);
            } else if let Ok(nodes) = owner.get("nodes").try_to::<AnyArray>()
                && let Some(scapes) = select(&owner, &io, "_scapes", &SCAPE)
            {
                owner.set("_given", &count.to_variant());
                let mut native = this.bind_mut();
                native.set_nodes(nodes);
                native.set_scapes(scapes);
            }
        }
        let Some(mut all) = this.bind_mut().all.take() else {
            return;
        };
        if all.entity.is_none() {
            let entities = io.get("entities").try_to::<AnyArray>().ok();
            all.entity = entities
                .and_then(|list| list.get(0))
                .and_then(|e| e.try_to::<Gd<Object>>().ok())
                .and_then(|e| base_named(&e, "gs_map_entity.gd"));
        }
        let list = records(&bodies);
        all.gather(&list);
        all.touch(&mut io, &list);
        all.fires(&owner, &mut io, &list);
        all.blasts(&mut io, &list);
        // A host that plays no ambience has neither, and the soundscapes are not looked at.
        let told = io.get("event_fn").try_to::<Callable>();
        if told.is_ok_and(|f| f.is_valid()) || all.scapes_wired() {
            all.hear(&mut owner, &list);
        }
        if !flag(&owner, "_movers_checked") {
            bind_movers(&mut owner, &io);
        }
        let columns = (all.feet.clone(), all.heights.clone(), all.radii.clone());
        this.bind_mut().all = Some(all);
        if holds(&owner, "_mover_nodes")
            && let Ok(movers) = owner.get("_mover_push").try_to::<Gd<GSSimMapMovers>>()
        {
            let (feet, heights, radii) = columns;
            GSSimMapMovers::push(movers, io.clone(), bodies, feet, heights, radii);
        }
        crate::map_io::settle(&mut io);
    }

    /// The volumes' part of [method step], for a gs-map from before it: the owner's body columns are written too.
    /// [param entity] is the script [code]GSMapEntity[/code].
    #[func]
    fn touch(&mut self, owner: Gd<Object>, bodies: Variant, entity: Gd<Script>) {
        crate::calls::hit("GSSimMapVolumes.touch");
        let mut owner = owner;
        let Ok(mut io) = owner.get("io").try_to::<Gd<Object>>() else {
            return;
        };
        let Some(all) = &mut self.all else {
            return;
        };
        all.entity = Some(entity);
        let list = records(&bodies);
        all.gather(&list);
        owner.set("_feet", &all.feet.to_variant());
        owner.set("_heights", &all.heights.to_variant());
        owner.set("_radii", &all.radii.to_variant());
        all.touch(&mut io, &list);
    }

    /// Whether body [param info] touches a brush of volume [param node] where the node was last carried: a tick's
    /// test for one body and one volume, for a check.
    #[func]
    fn touches(node: Gd<Object>, info: AnyDictionary) -> bool {
        crate::calls::hit("GSSimMapVolumes.touches");
        let keys = Keys::default();
        let carried = node.get("_inv").try_to::<Transform3D>().ok();
        let carried = carried.filter(|t| *t != Transform3D::IDENTITY);
        Volume::read(node, &mut VolumeSet::default()).touched(
            keys.feet(&info),
            Keys::number(&info, &keys.height, 1.8),
            Keys::number(&info, &keys.radius, RADIUS),
            carried.as_ref(),
        )
    }

    /// The area damage's part of [method step], for a gs-map from before it.
    #[func]
    fn hurt(&mut self, owner: Gd<Object>, bodies: Variant, _effect: Gd<Script>) {
        crate::calls::hit("GSSimMapVolumes.hurt");
        let Ok(mut io) = owner.get("io").try_to::<Gd<Object>>() else {
            return;
        };
        if let Some(all) = &mut self.all {
            let list = records(&bodies);
            all.fires(&owner, &mut io, &list);
            all.blasts(&mut io, &list);
        }
    }

    /// The soundscapes' part of [method step], for a gs-map from before it.
    #[func]
    fn hear(&mut self, owner: Gd<Object>, bodies: Variant, entity: Gd<Script>) {
        crate::calls::hit("GSSimMapVolumes.hear");
        let mut owner = owner;
        if let Some(all) = &mut self.all {
            all.entity = Some(entity);
            all.hear(&mut owner, &records(&bodies));
        }
    }

    /// The whole tick of a GSMapWorld for [param bodies]: its touch doors, its logic, its volumes and, when a model
    /// went or came, its boxes.
    #[func(gd_self)]
    fn step_world(_this: Gd<Self>, world: Gd<Object>, bodies: Variant) {
        crate::calls::hit("GSSimMapVolumes.step_world");
        stock_world(&mut { world }, &bodies);
    }
}

/// One tick of `volumes`, a GSMapVolumes; a class with a step of its own is asked in script.
pub(crate) fn step(volumes: &mut Gd<Object>, bodies: &Variant) {
    if VOLUMES.own(volumes) & 1 != 0 || !VOLUMES.extends(volumes) {
        volumes.call("step", std::slice::from_ref(bodies));
    } else if let Ok(native) = volumes.get("_native").try_to::<Gd<GSSimMapVolumes>>() {
        GSSimMapVolumes::step(native, volumes.clone(), bodies.clone());
    }
}

/// One tick of `world`, a GSMapWorld; a class with a step of its own is asked in script.
pub(crate) fn world(world: &mut Gd<Object>, bodies: &Variant) {
    if WORLD.own(world) != 0 {
        world.call("step", std::slice::from_ref(bodies));
    } else {
        stock_world(world, bodies);
    }
}

fn stock_world(world: &mut Gd<Object>, bodies: &Variant) {
    let Ok(mut io) = world.get("io").try_to::<Gd<Object>>() else {
        return;
    };
    let whole = |name: &str| world.get(name).try_to::<i64>().unwrap_or(0);
    let (steps, interval) = (whole("_steps") + 1, whole("touch_interval_steps"));
    world.set("_steps", &steps.to_variant());
    if flag(world, "touch_doors")
        && flag(&io, "authoritative")
        && bodies.try_to::<AnyArray>().is_ok_and(|b| !b.is_empty())
        && let Ok(mut doors) = world.get("_touch_doors").try_to::<Gd<Object>>()
        && let Ok(mut native) = doors.get("_native").try_to::<Gd<GSSimTouchDoors>>()
    {
        if !flag(&doors, "_read") {
            doors.set("_read", &true.to_variant());
            native.bind_mut().read_doors(&io);
        }
        native
            .bind_mut()
            .step(io.clone(), bodies.clone(), steps, interval);
    }
    crate::map_io::advance(&mut io, 1);
    // Client: its clock is set by the state it is sent, and it runs no volumes.
    if flag(&io, "authoritative")
        && let Ok(mut volumes) = world.get("volumes").try_to::<Gd<Object>>()
    {
        step(&mut volumes, bodies);
    }
    if flag(world, "_boxes_dirty") {
        world.set("_boxes_dirty", &false.to_variant());
        world.call("_push_boxes", &[]);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTouchDoors {
    keys: Keys,
    /// Each door's index in the map and its box.
    doors: Vec<(i64, Aabb)>,
    /// The step a body, by its row in `rows`, last touched a door.
    touched: HashMap<(usize, i64), i64>,
    rows: VarDictionary,
}

impl GSSimTouchDoors {
    fn read_doors(&mut self, io: &Gd<Object>) {
        let Ok(entities) = io.get("entities").try_to::<AnyArray>() else {
            return;
        };
        for entity in entities
            .iter_shared()
            .filter_map(|item| item.try_to::<Gd<Object>>().ok())
        {
            if !MOVER.extends(&entity) {
                continue;
            }
            let Ok(record) = entity.get("mover").try_to::<Gd<Object>>() else {
                continue;
            };
            let half = entity
                .get("hit_half")
                .try_to::<Vector3>()
                .unwrap_or_default();
            if !flag(&record, "touch") || half == Vector3::ZERO {
                continue;
            }
            let frame = entity
                .get("hit_frame")
                .try_to::<Transform3D>()
                .unwrap_or_default();
            let bounds = frame * Aabb::new(-half, half * 2.0);
            self.add_door(crate::map_movers::whole(&entity, "index"), bounds.grow(0.1));
        }
    }
}

/// `AABB.intersects`: a shared face is no overlap.
fn overlap(a: &Aabb, b: &Aabb) -> bool {
    let (p, q) = (v3(a.position), v3(b.position));
    let (s, t) = (v3(a.size), v3(b.size));
    (0..3).all(|k| p[k] < q[k] + t[k] && p[k] + s[k] > q[k])
}

#[godot_api]
impl GSSimTouchDoors {
    /// Adds the door that is entity [param index] of the map, touched in [param reach].
    #[func]
    fn add_door(&mut self, index: i64, reach: Aabb) {
        crate::calls::hit("GSSimTouchDoors.add_door");
        self.doors.push((index, reach));
    }

    /// Calls [code]io.touch(door, body)[/code] for each body of [param bodies] overlapping a door, once per
    /// [param interval] steps of [param now].
    #[func]
    fn step(&mut self, io: Gd<Object>, bodies: Variant, now: i64, interval: i64) {
        crate::calls::hit("GSSimTouchDoors.step");
        let mut io = io;
        for info in records(&bodies) {
            let feet = self.keys.feet(&info);
            let height = Keys::number(&info, &self.keys.height, 1.8) as f32;
            let radius = Keys::number(&info, &self.keys.radius, 0.35);
            let (r, d) = (radius as f32, (radius * 2.0) as f32);
            let reach = Aabb::new(feet - Vector3::new(r, 0.0, r), Vector3::new(d, height, d));
            for (n, (index, door)) in self.doors.iter().enumerate() {
                if !overlap(door, &reach) {
                    continue;
                }
                let id = info.get(&self.keys.id).unwrap_or_default();
                let next = self.rows.len() as i64;
                let row = self.rows.get(&id).and_then(|v| v.try_to().ok());
                let row: i64 = row.unwrap_or_else(|| {
                    self.rows.set(&id, &next.to_variant());
                    next
                });
                let last = self.touched.get(&(n, row)).copied().unwrap_or(-interval);
                if now - last < interval {
                    continue;
                }
                self.touched.insert((n, row), now);
                let body = info.get(&self.keys.body).unwrap_or_default();
                crate::map_orders::touch(&mut io, *index, body);
            }
        }
    }
}
