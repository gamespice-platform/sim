//! What `GSSimAudioSteps.steps_run` plays: `GSAudioFootsteps`' `_step`, `_land`, `_gear_step` and splashes over the
//! rows a tick is due. Read only when a row is due, so a quiet tick costs nothing here.

use crate::audio_desk::GSSimAudioDesk;
use crate::audio_snow_steps::{SnowNow, SnowSteps};
use crate::stock::Stock;
use godot::obj::InstanceId;
use godot::prelude::*;
use std::collections::HashMap;

/// `steps_tick`'s mark for a landing.
pub(crate) const LANDING: f64 = -2.0;

/// What a game's own footsteps class may play itself; it is handed the due step instead of the stock sound.
static PLAY: Stock = Stock::new(
    "gs_audio_footsteps.gd",
    &["_step", "_land", "_gear_step", "_on_splash"],
);

/// What the steps keep from tick to tick.
#[derive(Default)]
pub(crate) struct StepMemory {
    snow: SnowSteps,
    /// Running steps each body has taken: its gear rattles on two in five.
    beat: HashMap<InstanceId, u32>,
}

pub(crate) struct StepPlay {
    pub memory: StepMemory,
    owner: Gd<Node>,
    desk: Option<Gd<GSSimAudioDesk>>,
    manager: Option<Gd<Node>>,
    /// Bit `i` when the owner's class overrides the `i`th of [`PLAY`].
    hooks: u32,
}

/// What every row of one tick shares, read once.
struct Tick {
    bodies: VarDictionary,
    gear: Option<AnyDictionary>,
    default_gear: StringName,
    gear_of: Option<Callable>,
    gear_distance: f64,
    local: Option<InstanceId>,
    boxes: Vec<(gs_sim_audio::Vec3, gs_sim_audio::Vec3)>,
    reach: f64,
    snow: SnowNow,
}

fn v3(v: Vector3) -> gs_sim_audio::Vec3 {
    gs_sim_audio::Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn float(v: Option<Variant>, or: f64) -> f64 {
    v.map_or(or, |v| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
            .unwrap_or(or)
    })
}

/// A sound or surface name given as either string kind.
fn name(v: &Variant) -> StringName {
    v.try_to::<StringName>()
        .or_else(|_| v.try_to::<GString>().map(|s| StringName::from(&s)))
        .unwrap_or_default()
}

impl StepPlay {
    pub fn new(owner: Gd<Node>, desk: Option<Gd<GSSimAudioDesk>>) -> Self {
        let manager = owner.get("manager").try_to::<Gd<Node>>().ok();
        Self {
            memory: StepMemory::default(),
            hooks: PLAY.own(&owner),
            owner,
            desk,
            manager: manager.filter(|m| m.is_instance_valid()),
        }
    }

    pub fn water(&self) -> (Array<Aabb>, f64) {
        (
            self.owner.get("water").try_to().unwrap_or_default(),
            float(Some(self.owner.get("water_reach")), 0.0),
        )
    }

    pub fn ear_and_ground(&self) -> (Vector3, f64, i64) {
        let ear = self.manager.as_ref().map(|m| m.get("listener_position"));
        (
            ear.and_then(|v| v.try_to().ok()).unwrap_or_default(),
            float(Some(self.owner.get("ground_probe")), 0.0),
            self.owner.get("ground_mask").try_to_relaxed().unwrap_or(0),
        )
    }

    fn sound(&mut self, id: &StringName, at: Vector3, loudness: f64) {
        if let Some(desk) = &self.desk {
            desk.bind().play_at(id, at, loudness, 1.0);
        } else if let Some(manager) = &mut self.manager {
            let args = [id.to_variant(), at.to_variant(), loudness.to_variant()];
            manager.call("play_at", &args);
        }
    }

    pub(crate) fn bodies(&self) -> VarDictionary {
        self.owner.get("_bodies").try_to().unwrap_or_default()
    }

    /// `rows` is `splash_tick`'s `[key, position, ...]`.
    pub fn splashes(&mut self, rows: &VarArray) {
        if rows.is_empty() {
            return;
        }
        if self.hooks & 8 != 0 {
            for i in (0..rows.len()).step_by(2) {
                self.owner.call("_on_splash", &[rows.at(i), rows.at(i + 1)]);
            }
            return;
        }
        if self.manager.is_none() {
            return;
        }
        let bodies = self.bodies();
        let splash = StringName::from("splash");
        for i in (0..rows.len()).step_by(2) {
            let Some(opts) = opts_of(&bodies, &rows.at(i)) else {
                continue;
            };
            let at = rows.at(i + 1).try_to().unwrap_or_default();
            self.sound(&splash, at, float(opts.get("loudness"), 1.0));
        }
    }

    /// `rows` is `steps_tick`'s answer, three to a row when the ground is `named`. A dropped body is erased from the
    /// owner's own tables.
    pub fn steps(&mut self, rows: &VarArray, named: bool, walk_loudness: f64) {
        if rows.is_empty() {
            return;
        }
        let tick = self.tick();
        for i in (0..rows.len()).step_by(if named { 3 } else { 2 }) {
            let key = rows.at(i);
            let raw = float(rows.get(i + 1), 0.0);
            #[allow(clippy::float_cmp)]
            let landing = raw == LANDING;
            if raw < 0.0 && !landing {
                self.forget(&tick.bodies, &key);
                continue;
            }
            let (Some(opts), Ok(body)) = (opts_of(&tick.bodies, &key), key.try_to::<Gd<Node3D>>())
            else {
                continue;
            };
            let base = if landing { 1.0 } else { raw };
            if self.own_step(&tick.bodies, &key, base, landing) {
                continue;
            }
            let fast = base >= (walk_loudness + 1.0) * 0.5;
            let loudness = base * float(opts.get("loudness"), 1.0);
            let ground = if named {
                Some(name(&rows.at(i + 2)))
            } else {
                None
            };
            self.step(&tick, &key, &body, &opts, ground, fast, landing, loudness);
        }
    }

    /// Hands a due step to the owner's own `_land` or `_step`; false when the class has neither.
    fn own_step(
        &mut self,
        bodies: &VarDictionary,
        key: &Variant,
        base: f64,
        landing: bool,
    ) -> bool {
        if self.hooks & 3 == 0 || (self.hooks & 1 == 0 && !landing) {
            return false;
        }
        let state = bodies.get(key).unwrap_or_default();
        if landing && self.hooks & 2 != 0 {
            self.owner.call("_land", &[key.clone(), state]);
            return true;
        }
        if self.hooks & 1 == 0 {
            return false;
        }
        self.owner.set("_landing", &landing.to_variant());
        self.owner
            .call("_step", &[key.clone(), state, base.to_variant()]);
        self.owner.set("_landing", &false.to_variant());
        true
    }

    /// One step played now by the stock rules, whatever the owner overrides: what an override of `_step` adds to.
    pub(crate) fn stock_step(&mut self, body: &Gd<Node3D>, loudness: f64, landed: bool, walk: f64) {
        self.hooks &= !3;
        let mark = if landed { LANDING } else { loudness };
        self.steps(&varray![body, mark], false, walk);
    }

    /// Takes a dropped body out of the owner's own tables.
    pub(crate) fn forget(&self, bodies: &VarDictionary, key: &Variant) {
        bodies.clone().remove(key);
        self.owner
            .get("_gear")
            .call("erase", std::slice::from_ref(key));
        if let Ok(mut keys) = self.owner.get("_native_keys").try_to::<VarArray>() {
            keys.erase(key);
        }
    }

    /// The footstep node's `local_body`.
    pub(crate) fn local(&self) -> Option<InstanceId> {
        self.owner
            .get("local_body")
            .try_to::<Gd<Object>>()
            .ok()
            .map(|b| b.instance_id())
    }

    fn tick(&self) -> Tick {
        let o = &self.owner;
        let (water, reach) = self.water();
        Tick {
            bodies: self.bodies(),
            gear: o.get("_gear").try_to().ok(),
            default_gear: name(&o.get("default_gear")),
            gear_of: o
                .get("gear_of")
                .try_to::<Callable>()
                .ok()
                .filter(Callable::is_valid),
            gear_distance: float(Some(o.get("gear_distance")), 0.0),
            local: o
                .get("local_body")
                .try_to::<Gd<Object>>()
                .ok()
                .map(|b| b.instance_id()),
            boxes: water
                .iter_shared()
                .map(|b| (v3(b.position), v3(b.position + b.size)))
                .collect(),
            reach,
            snow: SnowNow {
                depth: float(Some(o.get("snow_depth")), 0.0),
                footprints: o.get("footprints").try_to_relaxed().unwrap_or(true),
                mask: o.get("ground_mask").try_to_relaxed().unwrap_or(0),
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        t: &Tick,
        key: &Variant,
        body: &Gd<Node3D>,
        opts: &VarDictionary,
        ground: Option<StringName>,
        fast: bool,
        landing: bool,
        loudness: f64,
    ) {
        let at = body.get_global_position();
        if gs_sim_audio::in_water(v3(at), &t.boxes, t.reach) {
            self.stepped(key, &StringName::from("water"), loudness);
            if self.manager.is_some() {
                let id = if fast || landing {
                    "footstep_water_run"
                } else {
                    "footstep_water"
                };
                self.sound(&StringName::from(id), at, loudness);
                self.gear(t, key, body, opts, (fast, landing, loudness));
            }
            return;
        }
        let mut surface = opts.get("surface").map(|v| name(&v)).unwrap_or_default();
        if surface.is_empty() {
            surface = match ground {
                Some(s) => s,
                None => name(&self.owner.call("surface_under", std::slice::from_ref(key))),
            };
        }
        let surface = self
            .memory
            .snow
            .surface(&mut self.owner, t.snow, body, at, surface);
        if surface != "snow" && self.memory.snow.puddle(body, at, t.snow.mask) {
            self.stepped(key, &StringName::from("water"), loudness);
            if self.manager.is_some() {
                let id = if fast || landing {
                    "footstep_water_run"
                } else {
                    "footstep_water"
                };
                self.sound(&StringName::from(id), at, loudness);
                self.gear(t, key, body, opts, (fast, landing, loudness));
            }
            return;
        }
        self.stepped(key, &surface, loudness);
        if self.manager.is_none() {
            return;
        }
        let slot = if landing { 2 } else { usize::from(fast) };
        if let Some(id) = self.id("_ids", "_load_ids", &surface, slot) {
            self.sound(&id, at, loudness);
        }
        self.gear(t, key, body, opts, (fast, landing, loudness));
    }

    fn stepped(&mut self, key: &Variant, surface: &StringName, loudness: f64) {
        let args = [key.clone(), surface.to_variant(), loudness.to_variant()];
        self.owner.emit_signal("stepped", &args);
    }

    /// Sound `slot` of `of`, from the owner's own table; `fill` is asked the first time a name is met.
    fn id(&mut self, table: &str, fill: &str, of: &StringName, slot: usize) -> Option<StringName> {
        let key = of.to_variant();
        let kept = self.owner.get(table).try_to::<AnyDictionary>().ok();
        let ids = if let Some(ids) = kept.and_then(|d| d.get(&key)) {
            ids
        } else {
            static LOAD: crate::stock::Stock =
                crate::stock::Stock::new("gs_audio_footsteps.gd", &["_load_ids", "_load_gear_ids"]);
            if LOAD.own(&self.owner) != 0 {
                self.owner.call(fill, std::slice::from_ref(&key))
            } else {
                let manager = self.manager.as_ref()?;
                let ids = crate::audio_passes::stock::steps(
                    &manager.clone().upcast(),
                    of,
                    table == "_gear_ids",
                );
                self.owner.get(table).call("set", vslice![key, ids]);
                ids.to_variant()
            }
        };
        let ids = ids.try_to::<AnyArray>().ok()?;
        ids.get(slot).map(|v| name(&v))
    }

    fn gear(
        &mut self,
        t: &Tick,
        key: &Variant,
        body: &Gd<Node3D>,
        opts: &VarDictionary,
        (fast, landing, loudness): (bool, bool, f64),
    ) {
        if self.hooks & 4 != 0 {
            self.owner.call(
                "_gear_step",
                &[key.clone(), opts.to_variant(), loudness.to_variant()],
            );
            return;
        }
        // Kit settles on a walk; it rattles on a landing and on some running steps.
        if !landing {
            if !fast {
                return;
            }
            let beat = self.memory.beat.entry(body.instance_id()).or_insert(0);
            *beat = beat.wrapping_add(1);
            if !matches!(*beat % 5, 0 | 2) {
                return;
            }
        }
        let own = t.local == Some(body.instance_id());
        let at = body.get_global_position();
        if !own && t.gear_distance > 0.0 {
            let ear: Vector3 = self
                .manager
                .as_ref()
                .and_then(|m| m.get("listener_position").try_to().ok())
                .unwrap_or_default();
            if f64::from(ear.distance_squared_to(at)) > t.gear_distance * t.gear_distance {
                return;
            }
        }
        let mut kind = match &t.gear_of {
            Some(of) => name(&of.call(std::slice::from_ref(key))),
            None => StringName::default(),
        };
        if kind.is_empty() {
            let set = t.gear.as_ref().and_then(|g| g.get(key));
            let carried = set.or_else(|| opts.get("gear"));
            kind = carried.map_or_else(|| t.default_gear.clone(), |v| name(&v));
        }
        if kind.is_empty() || kind == "none" {
            return;
        }
        if let Some(id) = self.id("_gear_ids", "_load_gear_ids", &kind, usize::from(own)) {
            self.sound(&id, at, loudness);
        }
    }
}

/// The tracked body's options, none when it is no longer tracked.
fn opts_of(bodies: &VarDictionary, key: &Variant) -> Option<VarDictionary> {
    let state = bodies.get(key)?.try_to::<VarDictionary>().ok()?;
    if state.is_empty() {
        return None;
    }
    Some(crate::any_dict::element(&state.get("opts")?))
}
