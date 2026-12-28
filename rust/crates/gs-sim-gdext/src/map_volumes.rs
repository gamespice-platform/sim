//! `GSSimMapVolumes`: a tick of a map's trigger volumes and soundscapes (`GSMapVolumes`), and `GSSimTouchDoors`: a tick
//! of its touch doors (`GSMapTouchDoors`). Each gathers the bodies, finds who touches what and calls the script only
//! for a volume somebody is in, a soundscape that changed or a door that is touched: what happens then is the map's rule.

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_volumes::brushes::{
    COLUMN_SLACK, Plane as Side, boxed, side, touches_body, touches_swept,
};
use gs_sim_volumes::scapes::{Scape, nearest};
use gs_sim_volumes::{Bounds, VolumeSet};

fn v3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn float(v: &Variant) -> Option<f64> {
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
}

fn flag(o: &Gd<Object>, name: &str) -> bool {
    o.get(name).try_to().unwrap_or(false)
}

fn text(o: &Gd<Object>, name: &str) -> GString {
    o.get(name).try_to().unwrap_or_default()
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
    entity: Option<Gd<Object>>,
    brushes: Vec<Vec<Side>>,
    /// Its box covers every brush; without one every body gets the exact test.
    boxed: bool,
    /// It hangs from a mover, or its parent changed: the node says where it is now.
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
            entity: node.get("entity").try_to().ok(),
            boxed: node.get("_culls").try_to::<i64>().unwrap_or(0) == 1,
            holds: holds(&node, "inside"),
            // The first step of each finds what it hangs from.
            hung: true,
            brushes,
            node,
        }
    }

    /// Whether its parent is not the one its chain was found for.
    fn moved_house(&self) -> bool {
        self.entity
            .as_ref()
            .is_some_and(|e| text(e, "parentname") != text(&self.node, "_parent_of"))
    }

    /// The way into the frame of what carries it, or `None` when nothing does.
    fn follow(&mut self, io: &Variant) -> Option<Transform3D> {
        self.node.call("_follow", std::slice::from_ref(io));
        self.hung = holds(&self.node, "_chain");
        self.hung
            .then(|| self.node.get("_inv").try_to().unwrap_or_default())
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

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapVolumes {
    keys: Keys,
    set: VolumeSet,
    volumes: Vec<Volume>,
    feet: PackedVector3Array,
    heights: PackedFloat32Array,
    radii: PackedFloat32Array,
    /// `GSMapEntity.parents_rev` the volumes' parents were read at.
    volumes_rev: i64,
    /// `GSMapEntity.state_rev` the soundscapes were read at.
    #[init(val = -1)]
    scapes_rev: i64,
    scapes: Vec<Gd<Object>>,
    /// The soundscapes that could cover anybody, and who was put inside each.
    live: Vec<Scape>,
    live_of: Vec<(usize, AnyDictionary)>,
    /// The map's env_fire entities and the entity count they were gathered at.
    fires: Vec<Gd<Object>>,
    #[init(val = -1)]
    fires_seen: i64,
}

/// Whether `o`'s script is `script` or extends it.
fn extends(o: &Gd<Object>, script: &Gd<Script>) -> bool {
    let mut at: Option<Gd<Script>> = o.get_script().and_then(|s| s.try_cast::<Script>().ok());
    while let Some(s) = at {
        if s == *script {
            return true;
        }
        at = s.get_base_script();
    }
    false
}

/// Where a body is hurt from: its middle, at its feet as they are now.
fn middle(keys: &Keys, info: &AnyDictionary) -> Vector3 {
    keys.feet(info) + Vector3::new(0.0, 0.9, 0.0)
}

impl GSSimMapVolumes {
    /// `io.damage(body, amount, kind, attacker)` of one body: the map's rule, run for a hit only.
    fn damage(io: &mut Gd<Object>, body: Variant, amount: f64, kind: &Variant, by: &Variant) {
        io.call(
            "damage",
            &[body, amount.to_variant(), kind.clone(), by.clone()],
        );
    }

    /// Burns the bodies standing in an env_fire, every `fire_period` seconds.
    fn fires(
        &mut self,
        owner: &Gd<Object>,
        io: &mut Gd<Object>,
        list: &[AnyDictionary],
        effect: &Gd<Script>,
    ) {
        let period = float(&owner.get("fire_period")).unwrap_or(0.5);
        let ticks: i64 = io
            .call("ticks_for", &[period.to_variant()])
            .try_to()
            .unwrap_or(1);
        let now: i64 = io.get("now").try_to().unwrap_or(0);
        if now % ticks.max(1) != 0 {
            return;
        }
        let Ok(entities) = io.get("entities").try_to::<AnyArray>() else {
            return;
        };
        if self.fires_seen != entities.len() as i64 {
            self.fires_seen = entities.len() as i64;
            self.fires = entities
                .iter_shared()
                .filter_map(|e| e.try_to::<Gd<Object>>().ok())
                .filter(|e| {
                    extends(e, effect)
                        && text(e, "classname").to_string().to_lowercase() == "env_fire"
                })
                .collect();
        }
        let radius = float(&owner.get("fire_radius_units")).unwrap_or(64.0);
        let unit = float(&io.get("unit_scale")).unwrap_or(1.0);
        let io_arg = io.to_variant();
        let burn = GString::from("burn").to_variant();
        let scale_key = GString::from("damagescale").to_variant();
        let size_key = GString::from("firesize").to_variant();
        for e in &mut self.fires {
            if !flag(e, "alive") || !flag(e, "enabled") {
                continue;
            }
            let args = [scale_key.clone(), 1.0f64.to_variant()];
            let scale = float(&e.call("key_float", &args)).unwrap_or(1.0);
            if scale <= 0.0 {
                continue;
            }
            let at: Vector3 = e
                .call("origin", std::slice::from_ref(&io_arg))
                .try_to()
                .unwrap_or_default();
            let args = [size_key.clone(), radius.to_variant()];
            let size = float(&e.call("key_float", &args)).unwrap_or(radius);
            let r = size.max(1.0) * unit;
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

    /// The bodies as columns, for this class and for the owner's movers.
    fn gather(&mut self, owner: &mut Gd<Object>, list: &[AnyDictionary]) {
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
        owner.set("_feet", &self.feet.to_variant());
        owner.set("_heights", &self.heights.to_variant());
        owner.set("_radii", &self.radii.to_variant());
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
        self.set.clear();
        self.volumes = nodes
            .iter_shared()
            .filter_map(|n| n.try_to::<Gd<Object>>().ok())
            .map(|n| Volume::read(n, &mut self.set))
            .collect();
    }

    /// Takes the map's soundscapes, in map order.
    #[func]
    fn set_scapes(&mut self, scapes: AnyArray) {
        crate::calls::hit("GSSimMapVolumes.set_scapes");
        self.scapes_rev = -1;
        self.scapes = scapes
            .iter_shared()
            .filter_map(|s| s.try_to::<Gd<Object>>().ok())
            .collect();
    }

    /// One tick of every volume for [param bodies], each as its box ([code]radius[/code], 0.4 m without one): the
    /// owner's body columns are written, then each node that somebody touches or is in runs [code]step[/code], in map
    /// order. [param entity] is the script [code]GSMapEntity[/code].
    #[func]
    fn touch(&mut self, owner: Gd<Object>, bodies: Variant, entity: Gd<Script>) {
        crate::calls::hit("GSSimMapVolumes.touch");
        let mut owner = owner;
        let list = records(&bodies);
        self.gather(&mut owner, &list);
        let io = owner.get("io");
        let feet: Vec<[f32; 3]> = self.feet.as_slice().iter().map(|v| v3(*v)).collect();
        let near = self
            .set
            .touched_bodies(&feet, self.heights.as_slice(), self.radii.as_slice());
        let everybody: Vec<i32> = (0..list.len() as i32).collect();
        let mut at = 0;
        for i in 0..self.volumes.len() {
            let rev = parents_rev(&entity);
            if rev != self.volumes_rev {
                self.volumes_rev = rev;
                for v in &mut self.volumes {
                    v.hung = v.hung || v.moved_house();
                }
            }
            let mut columns: &[i32] = &[];
            if near.get(at) == Some(&(i as i32)) {
                let end = at + 2 + near[at + 1] as usize;
                columns = &near[at + 2..end];
                at = end;
            }
            let v = &mut self.volumes[i];
            let mut carried = None;
            if v.hung {
                if !v.node.call("active", &[]).try_to().unwrap_or(false) {
                    if v.holds {
                        let nobody = PackedInt32Array::new().to_variant();
                        v.node.call("step", &[io.clone(), bodies.clone(), nobody]);
                        v.holds = holds(&v.node, "inside");
                    }
                    continue;
                }
                carried = v.follow(&io);
            }
            if v.hung || !v.boxed {
                columns = &everybody;
            }
            // The positions as they are now: a volume before this one may have moved a body.
            let who: PackedInt32Array = columns
                .iter()
                .copied()
                .filter(|&k| {
                    let info = &list[k as usize];
                    let height = Keys::number(info, &self.keys.height, 1.8);
                    let radius = f64::from(self.radii.as_slice()[k as usize]);
                    v.touched(self.keys.feet(info), height, radius, carried.as_ref())
                })
                .collect();
            if who.is_empty() && !v.holds {
                continue;
            }
            let args = [io.clone(), bodies.clone(), who.to_variant()];
            v.node.call("step", &args);
            v.holds = holds(&v.node, "inside");
        }
    }

    /// Whether body [param info] touches a brush of volume [param node] where the node was last carried: [method touch]'s
    /// test for one body and one volume, for a check. A tick calls [method touch].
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

    /// The area damage of a tick, after [method touch]: the env_fire entities of the owner's [code]io[/code] burn who
    /// stands in them, then the queued explosions land. [param effect] is the script [code]GSMapEffect[/code];
    /// [code]io.damage[/code] runs for each hit.
    #[func]
    fn hurt(&mut self, owner: Gd<Object>, bodies: Variant, effect: Gd<Script>) {
        crate::calls::hit("GSSimMapVolumes.hurt");
        let Ok(mut io) = owner.get("io").try_to::<Gd<Object>>() else {
            return;
        };
        let list = records(&bodies);
        self.fires(&owner, &mut io, &list, &effect);
        self.blasts(&mut io, &list);
    }

    /// The soundscape each player of [param bodies] hears, where [method touch] found them; the owner's
    /// [code]_hear(info, scape)[/code] runs for one that changed since its [code]_heard[/code].
    #[func]
    fn hear(&mut self, owner: Gd<Object>, bodies: Variant, entity: Gd<Script>) {
        crate::calls::hit("GSSimMapVolumes.hear");
        if self.scapes.is_empty() {
            return;
        }
        let rev = state_rev(&entity);
        let mut owner = owner;
        if rev != self.scapes_rev {
            self.scapes_rev = rev;
            self.read_scapes(&owner.get("io"));
        }
        let Ok(heard) = owner.get("_heard").try_to::<AnyDictionary>() else {
            return;
        };
        for (info, feet) in records(&bodies).iter().zip(self.feet.as_slice()) {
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
                io.call("touch", &[index.to_variant(), body]);
            }
        }
    }
}
