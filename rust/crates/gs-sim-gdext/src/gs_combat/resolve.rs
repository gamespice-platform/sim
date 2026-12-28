//! `GSCombatManager.resolve_shot` for a batch of shots: validated, traced against the world and the registered hitbox
//! sets, resolved, applied to the victims' health and announced, without a script call per shot.
//!
//! What still reaches script: a class that overrides one of the hooks named in the [`Stock`] tables below (its whole
//! shot goes to `resolve_shot`), a manager with `trace_shots` on (its log lines are the script's), the game's `adjust`,
//! `team_of`, `pass_through_fn`, material and observer callables, a breakable pane, and the manager's own signals.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{
    GDScript, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, Time, World3D,
};
use godot::prelude::*;
use gs_sim_damage::{
    Damage, DamageType, GroupScales, Refused, Resolver, Rules, Side, Sides, Vitals, coarse, side_of,
};
use gs_sim_math::Vec3;
use gs_sim_weapon::bullet::{
    Found, HitSet, Hitbox, Shape, V3, WorldHit, WorldTrace, Xform, bounce, hits_bounds, normalized,
    trace_ray,
};

use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::sever::group_of;
use crate::stock::Stock;

mod pierce;
mod splash;

use pierce::Pierce;

type Obj = Gd<Object>;

names!(Keys {
    adjust,
    alive,
    allow,
    amount,
    armour,
    armour_absorbed,
    armour_changed,
    armour_share,
    armour_wear,
    attacker,
    base_amount,
    bounds_offset,
    bounds_radius,
    buckets = "_buckets",
    burst,
    cannot_die,
    collision_mask,
    config,
    context,
    critical,
    critical_chance,
    critical_headshots,
    critical_scale,
    damage,
    damage_applied,
    damage_scale,
    damage_taken,
    damage_type,
    damage_types,
    damaged,
    damages,
    default_damage_type,
    deferred,
    died,
    direction,
    distance,
    emit_limb = "_emit_limb_hit",
    enabled,
    entity_killed,
    exclude_rids,
    falloff,
    falloff_end,
    falloff_floor,
    falloff_start,
    friendly_fire,
    friendly_reflect,
    friendly_scale,
    group,
    half_extents,
    health,
    health_lost,
    healths = "_healths",
    height,
    hit_group,
    hit_groups,
    hitboxes = "_hitboxes",
    hitzones,
    hurt,
    id,
    idle = "idle_eviction_sec",
    immunity,
    impacts,
    invulnerable,
    invulnerable_until_tick,
    is_authority,
    is_broken,
    last_damage_tick,
    last_fatal,
    last_stand_health,
    last_sweep = "_last_sweep_ms",
    lethal,
    lethal_is_final,
    limb,
    limiter = "_shot_limiter",
    max_health,
    max_origin_error,
    max_range,
    maximum,
    minimum,
    multipliers = "_multipliers",
    new,
    origin,
    origins = "_origins",
    owner = "_owner",
    owner_ids = "_owner_ids",
    pass_at_muzzle = "pass_through_team_mate_at_muzzle",
    pass_through_fn,
    pass_through_team_mates,
    pellets,
    penetration,
    penetration_enabled,
    penetrations,
    point,
    precedence,
    radius,
    rate,
    ray_observer,
    refusal,
    refused,
    reject_future_ticks,
    resolve_owner,
    resolve_shot,
    resolver,
    ricochets,
    rules,
    self_damage,
    self_scale,
    set_list = "_set_list",
    sets = "_sets",
    sets_revision,
    shape,
    shot,
    shot_refused,
    shot_resolved,
    shots_refused = "_shots_refused",
    shots_resolved = "_shots_resolved",
    splash_radius,
    sweep = "sweep_interval_ms",
    team_of,
    tick,
    trace,
    trace_shots,
    tracer = "_tracer",
    body_cost,
    body_zones,
    by_entity = "_by_entity",
    default_resistance,
    material_fn,
    material_shape_fn,
    materials,
    max_depth,
    max_passes,
    max_ricochets,
    min_damage,
    penetration_players,
    penetration_scale,
    power,
    reference_speed,
    refresh,
    ricochet_angle,
    ricochet_enabled,
    ricochet_keep,
    ricochet_materials,
    sheet_thickness,
    speed,
    sphere_observer,
    splash_damage,
    splash_hurts_owner,
    splash_type,
    kind = "type",
    uses_hit_groups,
    victim,
    weapon_id,
    world = "_world",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static MANAGERS: Stock = Stock::new(
    "gs_combat_manager.gd",
    &[
        "resolve_shot",
        "_validate_shot",
        "_correct_origin",
        "_begin_rewind",
        "_end_rewind",
        "_trace_shot",
        "_trace_pellet",
        "pass_through_sets",
        "_append_pass_through",
        "_apply_damages",
        "_entity_id_of",
        "health_of",
        "hitboxes_of",
        "damage_type",
        "_apply_splash",
        "_ricochets_off",
        "_set_of",
    ],
);
static TRACES: Stock = Stock::new(
    "gs_trace_physics.gd",
    &["ray", "_world_ray", "_is_excluded", "sphere_overlap", "line_of_sight"],
);
static TRACERS: Stock = Stock::new(
    "gs_pellet_tracer.gd",
    &[
        "trace_pellet",
        "begin_shot",
        "sets_near",
        "wall_exit",
        "sheet_exit",
        "_step_world",
        "_step_body",
        "_advance",
        "_ricochet",
        "_walk",
    ],
);
static RESOLVERS: Stock = Stock::new(
    "gs_damage_resolver.gd",
    &["resolve", "is_critical", "reflection", "are_team_mates", "_same_team"],
);
static HEALTHS: Stock = Stock::new("gs_health.gd", &["apply"]);
static LIMITERS: Stock = Stock::new("gs_rate_limiter.gd", &["allow"]);
static SETS: Stock = Stock::new(
    "gs_hitbox_set.gd",
    &[
        "intersect_ray",
        "may_be_hit",
        "bounds_centre",
        "closest_point",
        "overlaps_sphere",
        "contains_point",
        "entity_owner",
    ],
);
static BOXES: Stock = Stock::new(
    "gs_hitbox.gd",
    &["intersect_ray", "effective_group", "closest_point", "overlaps_sphere"],
);
static PENS: Stock = Stock::new(
    "gs_penetration.gd",
    &[
        "enabled",
        "resistance_of",
        "wall_cost",
        "body_cost_of",
        "speed_at",
        "speed_factor",
        "ricochets",
        "strength",
        "duplicate_scaled",
    ],
);
static SHOTS: Stock = Stock::new("gs_shot.gd", &["splash_at"]);
static IMMUNE: Stock = Stock::new("gs_damage_immunity.gd", &["is_immune"]);

const DAMAGE: &str = "res://addons/gs_combat/core/gs_damage.gd";
/// How far past what a round went through it starts again.
const PAST: f32 = 0.01;
/// How far off a face a ricochet starts.
const OFF_FACE: f32 = 0.02;

fn v3(v: Vector3) -> V3 {
    [v.x, v.y, v.z]
}

fn vector(v: V3) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

fn vec(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn xform(t: Transform3D) -> Xform {
    let row = |i: usize| v3(t.basis.rows[i]);
    Xform {
        b: [row(0), row(1), row(2)],
        o: v3(t.origin),
    }
}

fn list(of: &Gd<impl Inherits<Object>>, name: &StringName) -> VarArray {
    of.upcast_ref()
        .get(name)
        .try_to::<AnyArray>()
        .map(any_dict::array)
        .unwrap_or_default()
}

fn dictionary(of: &Gd<impl Inherits<Object>>, name: &StringName) -> VarDictionary {
    any_dict::element(&of.upcast_ref().get(name))
}

fn callable(of: &Obj, name: &StringName) -> Option<Callable> {
    of.get(name).try_to::<Callable>().ok().filter(Callable::is_valid)
}

/// The object a dictionary holds under an entity id, if it is still alive.
fn entry(of: &VarDictionary, id: i64) -> Option<Obj> {
    of.get(id)?.try_to::<Option<Obj>>().ok().flatten()
}

/// The game's team lookup; every entity is on no team without one.
struct Teams(Option<Callable>);

impl Sides for Teams {
    fn team_of(&self, entity: i64) -> i64 {
        self.0
            .as_ref()
            .and_then(|f| f.call(&[entity.to_variant()]).try_to().ok())
            .unwrap_or(0)
    }
}

/// The registered sets as the tracer reads them, with their nodes.
#[derive(Default)]
struct Bodies {
    revision: i64,
    nodes: Vec<Gd<Node3D>>,
    sets: Vec<HitSet>,
    boxes: Vec<Vec<Gd<Node3D>>>,
    /// A set of a class with hooks of its own.
    own_sets: bool,
    /// What [`Self::all_plain`] found.
    plain: Option<bool>,
}

impl Bodies {
    fn gather(k: &Keys, manager: &Obj) -> Self {
        let mut out = Self {
            revision: read(manager, &k.sets_revision),
            ..Self::default()
        };
        for item in list(manager, &k.set_list).iter_shared() {
            let Some(node) = item.try_to::<Option<Gd<Node3D>>>().ok().flatten() else {
                continue;
            };
            out.own_sets |= SETS.own(&node) != 0;
            let offset: Vector3 = read(&node, &k.bounds_offset);
            out.sets.push(HitSet {
                centre: v3(node.get_global_transform() * offset),
                radius: read(&node, &k.bounds_radius),
                pending: true,
                ..HitSet::default()
            });
            out.nodes.push(node);
            out.boxes.push(Vec::new());
        }
        out
    }

    /// Reads the boxes of every set on a pellet's line; false when one of them has hooks of its own.
    fn ready(&mut self, k: &Keys, from: V3, dir: V3, max: f64) -> bool {
        // `hits_bounds` is geometry only; `enabled` is read with the boxes.
        (0..self.sets.len()).all(|at| {
            !self.sets[at].pending
                || !hits_bounds(&self.sets[at], from, dir, max)
                || self.fill(k, at)
        })
    }

    /// Reads one set's boxes; false, and still pending, when a box's class has hooks of its own.
    fn fill(&mut self, k: &Keys, at: usize) -> bool {
        let set = &mut self.sets[at];
        set.pending = false;
        set.enabled = read(&self.nodes[at], &k.enabled);
        for item in list(&self.nodes[at], &k.hitboxes).iter_shared() {
            let Some(node) = item.try_to::<Option<Gd<Node3D>>>().ok().flatten() else {
                continue;
            };
            if BOXES.own(&node) != 0 {
                set.pending = true;
                set.boxes.clear();
                self.boxes[at].clear();
                return false;
            }
            let mut hitbox = Hitbox::new(
                xform(node.get_global_transform()),
                Shape::from_code(read(&node, &k.shape)),
                read(&node, &k.radius),
                read(&node, &k.height),
                v3(read(&node, &k.half_extents)),
            );
            hitbox.damage_scale = read(&node, &k.damage_scale);
            hitbox.precedence = read(&node, &k.precedence);
            hitbox.enabled = read(&node, &k.enabled);
            set.boxes.push(hitbox);
            self.boxes[at].push(node);
        }
        true
    }

    /// Whether no box of any set has hooks of its own, for a shot whose whole path is not known when it starts.
    fn all_plain(&mut self, k: &Keys) -> bool {
        if let Some(plain) = self.plain {
            return plain;
        }
        let plain = self.nodes.iter().all(|node| {
            list(node, &k.hitboxes).iter_shared().all(|item| {
                item.try_to::<Option<Gd<Node3D>>>()
                    .ok()
                    .flatten()
                    .is_none_or(|hitbox| BOXES.own(&hitbox) == 0)
            })
        });
        self.plain = Some(plain);
        plain
    }

    /// Whether a sphere touches a box of a set that is on. Call after [`Self::all_plain`].
    fn touches(&mut self, k: &Keys, at: usize, centre: V3, r: f64) -> bool {
        if self.sets[at].pending {
            self.fill(k, at);
        }
        let set = &self.sets[at];
        set.enabled && set.boxes.iter().any(|b| b.overlaps_sphere(centre, r))
    }
}

/// The body a world ray met.
struct Met {
    collider: Variant,
    rid: Rid,
    shape: i64,
}

/// `GSTracePhysics._world_ray`, keeping what the last ray met.
struct Space {
    space: Gd<PhysicsDirectSpaceState3D>,
    query: Gd<PhysicsRayQueryParameters3D>,
    /// What the trace excludes for everybody.
    base: Array<Rid>,
    skip: Array<Rid>,
    material_fn: Option<Callable>,
    material_shape_fn: Option<Callable>,
    met: Option<Met>,
}

impl Space {
    fn new(k: &Keys, trace: &Obj) -> Option<Self> {
        let world = held::<World3D>(trace, &k.world)?;
        let space = world.clone().get_direct_space_state()?;
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        let base: Array<Rid> = read(trace, &k.exclude_rids);
        let skip = base.duplicate_shallow();
        query.set_collision_mask(read::<u32>(trace, &k.collision_mask));
        query.set_collide_with_areas(false);
        query.set_collide_with_bodies(true);
        query.set_hit_from_inside(false);
        query.set_exclude(&skip);
        Some(Self {
            space,
            query,
            base,
            skip,
            material_fn: callable(trace, &k.material_fn),
            material_shape_fn: callable(trace, &k.material_shape_fn),
            met: None,
        })
    }

    /// Forgets the panes the last pellet broke.
    fn reset(&mut self) {
        self.skip = self.base.duplicate_shallow();
        self.query.set_exclude(&self.skip);
    }

    /// The game's name for the surface, empty without a lookup.
    fn material(&self, met: &Met) -> StringName {
        let told = if let Some(of_shape) = &self.material_shape_fn {
            of_shape.call(&[met.collider.clone(), met.shape.to_variant()])
        } else if let Some(of_body) = &self.material_fn {
            of_body.call(&[met.collider.clone()])
        } else {
            return StringName::default();
        };
        told.try_to::<StringName>()
            .or_else(|_| told.try_to::<GString>().map(|t| StringName::from(&t)))
            .unwrap_or_default()
    }

    fn pass(&mut self, rid: Rid) {
        self.skip.push(rid);
        self.query.set_exclude(&self.skip);
    }
}

impl WorldTrace for Space {
    fn ray(&mut self, from: V3, dir: V3, max: f64) -> Option<WorldHit> {
        let start = vector(from);
        self.met = None;
        self.query.set_from(start);
        self.query.set_to(start + vector(dir) * max as f32);
        let hit = self.space.intersect_ray(&self.query);
        if hit.is_empty() {
            return None;
        }
        let point: Vector3 = hit.get("position")?.to();
        let normal: Vector3 = hit.get("normal")?.to();
        self.met = Some(Met {
            collider: hit.get("collider")?,
            rid: hit.get("rid")?.to(),
            shape: hit
                .get("shape")
                .and_then(|s| s.try_to().ok())
                .unwrap_or(-1),
        });
        Some(WorldHit {
            distance: f64::from(start.distance_to(point)),
            point: v3(point),
            normal: v3(normal),
            material: 0,
            resistance: 0.0,
            ricochet: false,
            sheet: 0.0,
            pane: false,
        })
    }
}

fn type_of(k: &Keys, of: &Obj) -> DamageType {
    DamageType {
        name: read::<StringName>(of, &k.id).to_string(),
        falloff_start: read(of, &k.falloff_start),
        falloff_end: read(of, &k.falloff_end),
        falloff_floor: read(of, &k.falloff_floor),
        armour_share: read(of, &k.armour_share),
        armour_wear: read(of, &k.armour_wear),
        self_scale: read(of, &k.self_scale),
        friendly_scale: read(of, &k.friendly_scale),
        uses_hit_groups: read(of, &k.uses_hit_groups),
        // Knockback is the game's to read off the script type.
        knockback_per_point: 0.0,
        lethal_is_final: read(of, &k.lethal_is_final),
    }
}

fn rules_of(k: &Keys, of: &Obj) -> Rules {
    Rules {
        friendly_fire: read(of, &k.friendly_fire),
        friendly_scale: read(of, &k.friendly_scale),
        friendly_reflect: read(of, &k.friendly_reflect),
        pass_through_team_mate_at_muzzle: read(of, &k.pass_at_muzzle),
        pass_through_team_mates: read(of, &k.pass_through_team_mates),
        self_damage: read(of, &k.self_damage),
        hit_groups: read(of, &k.hit_groups),
        hitzones: read(of, &k.hitzones),
        critical_headshots: read(of, &k.critical_headshots),
        critical_chance: read(of, &k.critical_chance),
        critical_scale: read(of, &k.critical_scale),
        falloff: read(of, &k.falloff),
        minimum: read(of, &k.minimum),
        maximum: read(of, &k.maximum),
    }
}

/// The hit groups' factors, and a group number for each name `group_of` does not know.
fn groups_of(k: &Keys, resolver: &Obj) -> (GroupScales, Vec<StringName>) {
    let mut scales = GroupScales::default();
    let mut own = Vec::new();
    for at in 0..gs_sim_damage::Group::OWN {
        scales.set(gs_sim_damage::Group(at), 1.0);
    }
    if let Some(groups) = held::<Object>(resolver, &k.hit_groups) {
        for (name, scale) in dictionary(&groups, &k.multipliers).iter_shared() {
            let (Ok(name), Ok(scale)) = (name.try_to::<StringName>(), scale.try_to::<f64>()) else {
                continue;
            };
            let group = numbered(&name, &mut own);
            scales.set(group, scale);
        }
    }
    (scales, own)
}

fn numbered(name: &StringName, own: &mut Vec<StringName>) -> gs_sim_damage::Group {
    let text = name.to_string();
    let known = group_of(&text);
    if known != gs_sim_damage::Group::GENERIC || text == "generic" {
        return known;
    }
    let at = own.iter().position(|n| n == name).unwrap_or_else(|| {
        own.push(name.clone());
        own.len() - 1
    });
    gs_sim_damage::Group(gs_sim_damage::Group::OWN + at as u16)
}

/// `GSRateLimiter.allow`, over the script limiter's own buckets.
fn allow(k: &Keys, limiter: &mut Obj, key: i64) -> bool {
    let now = Time::singleton().get_ticks_msec() as i64;
    let rate: f64 = read(limiter, &k.rate);
    let burst: f64 = read(limiter, &k.burst);
    let refilled = |entry: &VarArray| {
        let tokens: f64 = entry.get(0).and_then(|v| v.try_to().ok()).unwrap_or(0.0);
        let at: i64 = entry.get(1).and_then(|v| v.try_to().ok()).unwrap_or(now);
        (burst.min(tokens + (now - at) as f64 / 1000.0 * rate), at)
    };
    let sweeps = now - read::<i64>(limiter, &k.last_sweep) >= read::<i64>(limiter, &k.sweep);
    if sweeps {
        write(limiter, &k.last_sweep, now);
    }
    let oldest = now - (read::<f64>(limiter, &k.idle) * 1000.0) as i64;
    let Ok(buckets) = limiter.get(&k.buckets).try_to::<AnyDictionary>() else {
        return true;
    };
    let mut allowed = true;
    any_dict::edit(buckets, |buckets| {
        if sweeps {
            let idle: Vec<Variant> = buckets
                .iter_shared()
                .filter(|(_, entry)| {
                    entry.try_to::<VarArray>().is_ok_and(|entry| {
                        let (tokens, at) = refilled(&entry);
                        at < oldest && tokens >= burst - 0.001
                    })
                })
                .map(|(key, _)| key)
                .collect();
            for key in idle {
                buckets.remove(&key);
            }
        }
        let tokens = buckets
            .get(key)
            .and_then(|e| e.try_to::<VarArray>().ok())
            .map_or(burst, |entry| refilled(&entry).0);
        allowed = tokens >= 1.0;
        let left = if allowed { tokens - 1.0 } else { tokens };
        buckets.set(key, &varray![left, now].to_variant());
    });
    allowed
}

/// Everything one call reads once.
struct Desk {
    manager: Obj,
    config: Obj,
    trace: Obj,
    resolver: Obj,
    adjust: Option<Callable>,
    observer: Option<Callable>,
    sphere_observer: Option<Callable>,
    pass_fn: Option<Callable>,
    immunity: Option<Obj>,
    teams: Teams,
    pure: Resolver,
    own_groups: Vec<StringName>,
    sets: VarDictionary,
    owners: VarDictionary,
    bodies: Bodies,
    script: Option<Gd<GDScript>>,
}

impl Desk {
    /// `None` when a class in the chain has a rule of its own, or the shots are to be logged.
    fn open(k: &Keys, manager: &Obj) -> Option<Self> {
        let config = held::<Object>(manager, &k.config)?;
        let trace = held::<Object>(manager, &k.trace)?;
        let resolver = held::<Object>(manager, &k.resolver)?;
        let rules = rules_of(k, &held::<Object>(&resolver, &k.rules)?);
        let limiter = held::<Object>(manager, &k.limiter)?;
        let teams = callable(&resolver, &k.team_of);
        let immunity = held::<Object>(&resolver, &k.immunity);
        if MANAGERS.own(manager) != 0
            || TRACES.own(&trace) != 0
            || RESOLVERS.own(&resolver) != 0
            || LIMITERS.own(&limiter) != 0
            || held::<Object>(manager, &k.tracer).is_some_and(|t| TRACERS.own(&t) != 0)
            || immunity.as_ref().is_some_and(|i| IMMUNE.own(i) != 0)
            || read(&config, &k.trace_shots)
        {
            return None;
        }
        let bodies = Bodies::gather(k, manager);
        if bodies.own_sets {
            return None;
        }
        let (groups, own_groups) = groups_of(k, &resolver);
        Some(Self {
            manager: manager.clone(),
            adjust: callable(&resolver, &k.adjust),
            observer: callable(&trace, &k.ray_observer),
            sphere_observer: callable(&trace, &k.sphere_observer),
            pass_fn: callable(manager, &k.pass_through_fn),
            immunity,
            teams: Teams(teams),
            pure: Resolver {
                rules,
                groups,
                ..Resolver::default()
            },
            own_groups,
            sets: dictionary(manager, &k.sets),
            owners: dictionary(manager, &k.owner_ids),
            bodies,
            config,
            trace,
            resolver,
            script: None,
        })
    }

    fn healthy(&self, k: &Keys, id: i64) -> Option<Obj> {
        entry(&dictionary(&self.manager, &k.healths), id)
    }

    fn refusal(&self, k: &Keys, shot: &Obj, attacker: i64) -> Option<&'static str> {
        if read(&self.config, &k.reject_future_ticks) && read::<i64>(shot, &k.tick) < 0 {
            return Some("negative tick");
        }
        if let Some(mut limiter) = held::<Object>(&self.manager, &k.limiter)
            && !allow(k, &mut limiter, attacker)
        {
            return Some("shot rate exceeded");
        }
        self.healthy(k, attacker)
            .is_some_and(|h| !read::<bool>(&h, &k.alive))
            .then_some("shooter is dead")
    }

    fn believed(&self, k: &Keys, attacker: i64) -> Option<Vector3> {
        dictionary(&self.manager, &k.origins)
            .get(attacker)?
            .try_to()
            .ok()
    }

    fn damage_type(&self, k: &Keys, shot: &Obj) -> Option<Obj> {
        held::<Object>(shot, &k.damage_type).or_else(|| {
            let types = dictionary(&self.manager, &k.damage_types);
            let name: StringName = read(&self.config, &k.default_damage_type);
            [StringName::default(), name]
                .iter()
                .find_map(|n| types.get(n)?.try_to::<Option<Obj>>().ok().flatten())
        })
    }

    fn new_damage(&mut self, k: &Keys) -> Option<Obj> {
        if self.script.is_none() {
            self.script = godot::tools::try_load::<GDScript>(DAMAGE).ok();
        }
        self.script
            .as_mut()?
            .call(&k.new, &[])
            .try_to::<Obj>()
            .ok()
    }

    /// `resolve_shot`; false when this shot is one for the script, before anything of it was done.
    fn shot(&mut self, k: &Keys, shot: &mut Obj) -> bool {
        let pellets: Array<Vector3> = read(shot, &k.pellets);
        let deferred: bool = read(shot, &k.deferred);
        let bursts = read::<f64>(shot, &k.splash_radius) > 0.0;
        if Pierce::scripted(k, &self.manager, shot) || (bursts && SHOTS.own(shot) != 0) {
            return false;
        }
        let pierce = Pierce::of(k, &self.manager, shot);
        if self.bodies.revision != read::<i64>(&self.manager, &k.sets_revision) {
            self.regather(k);
        }
        if self.bodies.own_sets {
            return false;
        }
        let rules = &self.pure.rules;
        let passes = self.pass_fn.is_some()
            || rules.pass_through_team_mates
            || rules.pass_through_team_mate_at_muzzle;
        let turns = pierce.as_ref().is_some_and(Pierce::turns);
        if (bursts || passes || turns) && !self.bodies.all_plain(k) {
            return false;
        }
        let attacker: i64 = read(shot, &k.attacker);
        let max: f64 = read(shot, &k.max_range);
        let told: Vector3 = read(shot, &k.origin);
        let most: f64 = read(&self.config, &k.max_origin_error);
        let origin = self
            .believed(k, attacker)
            .filter(|b| f64::from(b.distance_to(told)) > most)
            .unwrap_or(told);
        let clear = deferred
            || pellets
                .iter_shared()
                .all(|dir| self.bodies.ready(k, v3(origin), v3(dir), max));
        if !clear {
            return false;
        }
        let Some(mut space) = Space::new(k, &self.trace) else {
            return false;
        };

        if let Some(why) = self.refusal(k, shot, attacker) {
            let count: i64 = read(&self.manager, &k.shots_refused);
            write(&mut self.manager, &k.shots_refused, count + 1);
            self.manager
                .emit_signal(&k.shot_refused, &[shot.to_variant(), why.to_variant()]);
            return true;
        }
        if origin != told {
            write(shot, &k.origin, origin);
        }

        let kind = self.damage_type(k, shot);
        self.pure.types = kind.iter().map(|t| type_of(k, t)).collect();
        for name in [&k.impacts, &k.penetrations, &k.ricochets] {
            shot.get(name).call("clear", &[]);
        }
        let mine = entry(&self.sets, attacker).map(|s| s.instance_id());
        let mut skip: Vec<bool> = self
            .bodies
            .nodes
            .iter()
            .map(|n| Some(n.instance_id()) == mine)
            .collect();
        self.pass_mates(k, shot, attacker, origin, &mut skip);
        let flight = Flight {
            attacker,
            max,
            origin,
            amount: read::<f64>(shot, &k.damage) * read::<f64>(&self.config, &k.damage_scale),
            weapon: read(shot, &k.weapon_id),
            tick: read(shot, &k.tick),
            kind,
        };
        self.pure.weapons = vec![flight.weapon.to_string()];
        let mut impacts: Array<Vector3> = read(shot, &k.impacts);
        for (pellet, dir) in pellets.iter_shared().enumerate() {
            // A deferred round has a flight of its own: only where it would end is told.
            let end = if deferred {
                origin + dir * max as f32
            } else {
                let from = (pellet as i64, dir);
                self.walk(k, shot, &flight, from, pierce.as_ref(), &mut space, &skip)
            };
            impacts.push(end);
        }
        if bursts {
            self.splash(k, shot, &flight, &mut space);
        }

        if read(&self.manager, &k.is_authority) && self.apply_all(k, shot) {
            // A death may have put a set away; the next shot reads them again.
            self.regather(k);
        }
        let count: i64 = read(&self.manager, &k.shots_resolved);
        write(&mut self.manager, &k.shots_resolved, count + 1);
        self.manager
            .emit_signal(&k.shot_resolved, &[shot.to_variant()]);
        true
    }

    fn regather(&mut self, k: &Keys) {
        self.bodies = Bodies::gather(k, &self.manager);
        self.sets = dictionary(&self.manager, &k.sets);
        self.owners = dictionary(&self.manager, &k.owner_ids);
    }

    /// The entity id a set answers to, 0 for nobody's.
    fn entity_of(&self, k: &Keys, set: usize) -> i64 {
        let mut node = self.bodies.nodes[set].clone();
        let owner = held::<Object>(&node, &k.owner).or_else(|| {
            node.call(&k.refresh, &[]);
            held::<Object>(&node, &k.owner)
        });
        owner
            .and_then(|o| self.owners.get(o.instance_id().to_i64()))
            .and_then(|v| v.try_to::<i64>().ok())
            .unwrap_or(0)
    }

    fn mates(&self, a: i64, b: i64) -> bool {
        self.teams.0.is_some() && Resolver::are_team_mates(&self.teams, a, b)
    }

    /// `_append_pass_through`: the bodies this shot does not see.
    fn pass_mates(
        &mut self,
        k: &Keys,
        shot: &Obj,
        attacker: i64,
        origin: Vector3,
        skip: &mut [bool],
    ) {
        let everywhere = self.pure.rules.pass_through_team_mates;
        let at_muzzle = self.pure.rules.pass_through_team_mate_at_muzzle;
        if self.pass_fn.is_none() && !everywhere && !at_muzzle {
            return;
        }
        let muzzle = v3(origin);
        for at in 0..skip.len() {
            if skip[at] {
                continue;
            }
            let set = &self.bodies.sets[at];
            let near = f64::from(vector(set.centre).distance_to(origin)) <= set.radius;
            let holds = near && self.bodies.touches(k, at, muzzle, 0.0);
            if !everywhere && !holds {
                continue;
            }
            let entity = self.entity_of(k, at);
            if entity == attacker {
                continue;
            }
            skip[at] = if everywhere && self.mates(attacker, entity) {
                true
            } else if !holds {
                false
            } else if let Some(policy) = &self.pass_fn {
                let set = self.bodies.nodes[at].to_variant();
                policy
                    .call(&[shot.to_variant(), set, entity.to_variant()])
                    .booleanize()
            } else {
                at_muzzle && self.mates(attacker, entity)
            };
        }
    }

    fn observe(&self, from: Vector3, dir: Vector3, reach: f64) {
        if let Some(observer) = &self.observer {
            observer.call(&[from.to_variant(), dir.to_variant(), reach.to_variant()]);
        }
    }

    /// One pellet from the muzzle to where it stops: through panes it breaks, walls and bodies it has the power for,
    /// and off faces it grazes.
    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        k: &Keys,
        shot: &Obj,
        flight: &Flight,
        (pellet, mut dir): (i64, Vector3),
        pierce: Option<&Pierce>,
        space: &mut Space,
        base: &[bool],
    ) -> Vector3 {
        space.reset();
        let mut skip = base.to_vec();
        let mut from = flight.origin;
        let mut walked = 0.0;
        let mut power = pierce.map_or(0.0, |p| p.pen.power);
        let (mut passes, mut walls, mut bounces) = (0_i64, 0_i64, 0_i64);
        loop {
            let left = flight.max - walked;
            if left <= 0.0 {
                return from;
            }
            let found = trace_ray(space, &mut self.bodies.sets, &skip, v3(from), v3(dir), left);
            self.observe(from, dir, found.as_ref().map_or(left, Found::distance));
            let through = pierce.filter(|p| passes < p.pen.max_passes && power > 0.0);
            let (hit, inside) = match found {
                None => return flight.origin + dir * flight.max as f32,
                Some(Found::World { hit, inside_start }) => (hit, inside_start),
                Some(Found::Body {
                    set,
                    index,
                    distance,
                    point,
                    ..
                }) => {
                    let point = vector(point);
                    let past = Past {
                        strength: match pierce {
                            Some(p) if passes > 0 || bounces > 0 => p.pen.strength(power),
                            _ => 1.0,
                        },
                        passes,
                        walls,
                        bounces,
                    };
                    let far = distance + walked;
                    let Some(group) =
                        self.strike(k, shot, flight, dir, (set, index), point, far, &past)
                    else {
                        return point;
                    };
                    let Some(pierce) = through.filter(|p| p.pen.players) else {
                        return point;
                    };
                    power -= pierce.body_cost(&group, self.pure.rules.hitzones, power);
                    if power <= 0.0 {
                        return point;
                    }
                    skip[set] = true;
                    passes += 1;
                    walked += distance;
                    from = point + dir * PAST;
                    continue;
                }
            };

            let point = vector(hit.point);
            let normal = vector(hit.normal);
            let met = space.met.take();
            if let Some(rid) = met.as_ref().and_then(|m| broken(k, flight, dir, point, m)) {
                space.pass(rid);
                walked += hit.distance;
                from = point + dir * PAST;
                continue;
            }
            let Some(pierce) = pierce else { return point };
            let material = met.map_or_else(StringName::default, |m| space.material(&m));
            if let Some(angle) = pierce.bounces_off(&material, hit.normal, v3(dir), bounces) {
                dir = vector(normalized(bounce(v3(dir), hit.normal)));
                power *= pierce.pen.ricochet_keep;
                bounces += 1;
                let mut line = VarDictionary::new();
                line.set("pellet", pellet);
                line.set("material", &material);
                line.set("point", point);
                line.set("normal", normal);
                line.set("angle", angle);
                line.set("direction", dir);
                shot.get(&k.ricochets).call("append", &[line.to_variant()]);
                walked += hit.distance;
                from = point + normal * OFF_FACE;
                let left = flight.max - walked;
                if power <= 0.0 || left <= 0.0 {
                    return point;
                }
                // Every box is plain here: `shot` asked before a round that can turn set out.
                self.bodies.ready(k, v3(from), v3(dir), left);
                continue;
            }
            if through.is_none() {
                return point;
            }

            // The far face: where the ray started inside the wall, a ray back through it, or the sheet's thickness.
            let depth = pierce.pen.max_depth;
            let (exit, exit_normal, sheet) = if inside {
                (point, normal, false)
            } else {
                let far = point + dir * depth as f32;
                let back = space.ray(v3(far), v3(-dir), depth);
                self.observe(far, -dir, back.as_ref().map_or(depth, |b| b.distance));
                let sheet = pierce.sheet(&material);
                match back {
                    Some(back) => (vector(back.point), vector(back.normal), false),
                    None if sheet > 0.0 => (point + dir * sheet as f32, -normal, true),
                    None => return point,
                }
            };
            let entry = if inside { from } else { point };
            let thickness = f64::from(entry.distance_to(exit));
            let cost = pierce.wall_cost(thickness, &material, power);
            power -= cost;
            if power <= 0.0 {
                return point;
            }
            let mut line = VarDictionary::new();
            line.set("pellet", pellet);
            line.set("material", &material);
            line.set("thickness", thickness);
            line.set("cost", cost);
            line.set("entry", entry);
            line.set("exit", exit);
            line.set("entry_normal", normal);
            line.set("exit_normal", exit_normal);
            line.set("sheet", sheet);
            shot.get(&k.penetrations)
                .call("append", &[line.to_variant()]);
            passes += 1;
            walls += 1;
            walked += if inside {
                hit.distance
            } else {
                hit.distance + thickness
            };
            from = exit + dir * PAST;
        }
    }

    /// A pellet's hit on a body, resolved into the shot's damages: the hit group, or `None` for nobody's body.
    #[allow(clippy::too_many_arguments)]
    fn strike(
        &mut self,
        k: &Keys,
        shot: &Obj,
        flight: &Flight,
        dir: Vector3,
        (set, index): (usize, usize),
        point: Vector3,
        distance: f64,
        past: &Past,
    ) -> Option<StringName> {
        let mut hitbox = self.bodies.boxes[set][index].clone();
        let entity = held::<Object>(&hitbox, &k.owner).or_else(|| {
            hitbox
                .call(&k.resolve_owner, &[])
                .try_to::<Option<Obj>>()
                .ok()
                .flatten()
        });
        let entity = entity?;
        let victim = self
            .owners
            .get(entity.instance_id().to_i64())
            .and_then(|v| v.try_to::<i64>().ok())
            .unwrap_or(0);
        if victim == 0 {
            return None;
        }
        let mut damage = self.new_damage(k)?;
        let amount = flight.amount * past.strength;
        let name: StringName = read(&hitbox, &k.group);
        let name = if name.is_empty() {
            StringName::from("generic")
        } else {
            name
        };
        let bounds = &self.bodies.sets[set];
        let side = match side_of(
            vec(point),
            vec(vector(bounds.centre)),
            vec(dir),
            bounds.radius * 0.25,
        ) {
            Side::Left => "left",
            Side::Middle => "middle",
            Side::Right => "right",
        };
        write(&mut damage, &k.attacker, flight.attacker);
        write(&mut damage, &k.victim, victim);
        write(&mut damage, &k.base_amount, amount);
        write(&mut damage, &k.kind, flight.kind.clone());
        write(&mut damage, &k.hit_group, &name);
        write(&mut damage, &k.limb, &read::<StringName>(&hitbox, &k.limb));
        write(&mut damage, &k.point, point);
        write(&mut damage, &k.direction, dir);
        write(&mut damage, &k.distance, distance);
        write(&mut damage, &k.weapon_id, &flight.weapon);
        write(&mut damage, &k.tick, flight.tick);
        let mut context: VarDictionary = read(&damage, &k.context);
        context.set(&StringName::from("hit_side"), &StringName::from(side));
        context.set("entity", &entity);
        if past.passes > 0 {
            context.set("penetrated", past.passes);
            context.set("wallbang", past.walls > 0);
        }
        if past.bounces > 0 {
            context.set("ricochet", past.bounces);
        }

        let mut row = Damage {
            group: numbered(&name, &mut self.own_groups),
            point: vec(point),
            direction: vec(dir),
            distance,
            tick: flight.tick,
            weapon: Some(0),
            ..Damage::new(
                flight.attacker,
                victim,
                amount,
                flight.kind.is_some().then_some(0),
            )
        };
        let factor = self.bodies.sets[set].boxes[index].damage_scale;
        row.scale_by(factor);
        self.finish(k, shot, damage, context, row, vec![("hitbox", factor)]);
        Some(name)
    }

    /// `GSDamageResolver.resolve`, the result added to the shot's damages.
    fn finish(
        &mut self,
        k: &Keys,
        shot: &Obj,
        mut damage: Obj,
        mut context: VarDictionary,
        mut row: Damage,
        mut lines: Vec<(&'static str, f64)>,
    ) {
        if row.kind.is_some() && self.immune(k, row.victim) {
            row.refuse(Refused::Immune);
        }
        self.pure.before_adjust(&self.teams, &mut row);
        self.reasons(&row, &mut lines);
        self.put(k, &mut damage, &mut context, &row, &lines);
        if row.refused.is_none() {
            if let Some(adjust) = &self.adjust {
                adjust.call(&[damage.to_variant()]);
                row.amount = read(&damage, &k.amount);
                row.critical = read(&damage, &k.critical);
            }
            if !read::<bool>(&damage, &k.refused) {
                let before = row.amount;
                self.pure.after_adjust(&mut row);
                let most = self.pure.rules.maximum;
                let clamp = if most > 0.0 && before > most {
                    most / before
                } else {
                    1.0
                };
                self.put(k, &mut damage, &mut context, &row, &[("clamp", clamp)]);
            }
        }
        shot.get(&k.damages).call("append", &[damage.to_variant()]);
    }

    /// `GSDamageImmunity.is_immune` for the shot's own type.
    fn immune(&self, k: &Keys, victim: i64) -> bool {
        let (Some(immunity), Some(kind)) = (&self.immunity, self.pure.types.first()) else {
            return false;
        };
        let Some(kinds) = dictionary(immunity, &k.by_entity).get(victim) else {
            return false;
        };
        let kinds = any_dict::element(&kinds);
        [kind.name.as_str(), "all"]
            .iter()
            .any(|name| kinds.contains_key(&StringName::from(*name)))
    }

    /// The factors `before_adjust` multiplied by, in its order, for the damage's `scales` lines.
    fn reasons(&self, row: &Damage, out: &mut Vec<(&'static str, f64)>) {
        let (Some(kind), None) = (self.pure.types.first(), row.refused) else {
            return;
        };
        let rules = &self.pure.rules;
        if row.is_self_inflicted() {
            out.push(("self", kind.self_scale));
        } else if self.teams.0.is_some()
            && Resolver::are_team_mates(&self.teams, row.attacker, row.victim)
        {
            out.push(("friendly", rules.friendly_scale * kind.friendly_scale));
        }
        if rules.falloff && row.distance > 0.0 {
            out.push(("falloff", kind.falloff(row.distance)));
        }
        if rules.hit_groups && kind.uses_hit_groups {
            let group = if rules.hitzones {
                row.group
            } else {
                coarse(row.group)
            };
            out.push(("group", self.pure.groups.of(group)));
        }
        if row.critical {
            out.push(("critical", rules.critical_scale));
        }
    }

    fn put(
        &self,
        k: &Keys,
        damage: &mut Obj,
        context: &mut VarDictionary,
        row: &Damage,
        lines: &[(&str, f64)],
    ) {
        for (reason, factor) in lines {
            if gs_sim_damage::is_equal_approx(*factor, 1.0) {
                continue;
            }
            let mut scales = context
                .get("scales")
                .and_then(|s| s.try_to::<VarArray>().ok())
                .unwrap_or_else(|| {
                    let made = VarArray::new();
                    context.set("scales", &made);
                    made
                });
            scales.push(&format!("{reason} x{factor:.3}").to_variant());
        }
        write(damage, &k.amount, row.amount);
        write(damage, &k.critical, row.critical);
        if let Some(why) = row.refused {
            let name = self.pure.types.first().map_or("", |t| t.name.as_str());
            refuse(k, damage, why, name, row.victim);
        }
    }

    /// `_apply_damages`; whether anybody died.
    fn apply_all(&mut self, k: &Keys, shot: &Obj) -> bool {
        let mut died = false;
        let mut at = 0;
        // By index: a listener may add a damage to the shot.
        while let Some(item) = list(shot, &k.damages).get(at) {
            at += 1;
            let Ok(mut damage) = item.try_to::<Obj>() else {
                continue;
            };
            if read(&damage, &k.refused) {
                continue;
            }
            let victim: i64 = read(&damage, &k.victim);
            let Some(mut health) = self.healthy(k, victim) else {
                continue;
            };
            if HEALTHS.own(&health) == 0 {
                hurt(k, &mut health, &mut damage, victim);
            } else {
                health.call(&StringName::from("apply"), &[damage.to_variant()]);
            }
            if read(&damage, &k.refused) {
                continue;
            }
            self.manager
                .emit_signal(&k.damage_applied, &[damage.to_variant()]);
            if !read::<StringName>(&damage, &k.limb).is_empty() {
                self.manager.call(&k.emit_limb, &[damage.to_variant()]);
            }
            if read(&damage, &k.lethal) {
                died = true;
                self.manager.emit_signal(
                    &k.entity_killed,
                    &[victim.to_variant(), damage.to_variant()],
                );
            }
            if let Some(back) = self.reflection(k, &damage, victim) {
                shot.get(&k.damages).call("append", &[back.to_variant()]);
            }
        }
        died
    }

    /// What the attacker takes back for hurting a team mate. A reflected hit is not reflected again.
    fn reflection(&mut self, k: &Keys, damage: &Obj, victim: i64) -> Option<Obj> {
        let share = self.pure.rules.friendly_reflect;
        let lost: f64 = read(damage, &k.health_lost);
        let attacker: i64 = read(damage, &k.attacker);
        if share <= 0.0 || lost <= 0.0 || attacker == victim || !self.mates(attacker, victim) {
            return None;
        }
        if read::<VarDictionary>(damage, &k.context).contains_key("reflected_from") {
            return None;
        }
        let mut back = self.new_damage(k)?;
        write(&mut back, &k.attacker, victim);
        write(&mut back, &k.victim, attacker);
        write(&mut back, &k.base_amount, lost * share);
        write(&mut back, &k.amount, lost * share);
        write(&mut back, &k.kind, held::<Object>(damage, &k.kind));
        write(&mut back, &k.tick, read::<i64>(damage, &k.tick));
        write(&mut back, &k.weapon_id, &read::<StringName>(damage, &k.weapon_id));
        write(&mut back, &k.hit_group, &StringName::from("generic"));
        let mut context: VarDictionary = read(&back, &k.context);
        context.set("reflected_from", victim);
        Some(back)
    }
}

/// What every pellet of a shot has in common.
struct Flight {
    attacker: i64,
    max: f64,
    origin: Vector3,
    amount: f64,
    weapon: StringName,
    tick: i64,
    kind: Option<Obj>,
}

/// What a round went through on its way to a body.
struct Past {
    strength: f64,
    passes: i64,
    walls: i64,
    bounces: i64,
}

fn refuse(k: &Keys, damage: &mut Obj, why: Refused, kind: &str, victim: i64) {
    write(damage, &k.refused, true);
    write(damage, &k.refusal, &GString::from(&why.reason(kind, victim)));
    write(damage, &k.amount, 0.0);
}

/// Hits a breakable pane: its body when the round goes on through it.
fn broken(
    k: &Keys,
    flight: &Flight,
    dir: Vector3,
    point: Vector3,
    met: &Met,
) -> Option<Rid> {
    let rid = met.rid;
    let mut pane = met.collider.try_to::<Option<Gd<Node>>>().ok().flatten()?;
    if !pane.has_method(&k.hurt) || !pane.has_method(&k.is_broken) {
        return None;
    }
    let amount = flight.amount.to_variant();
    if pane.has_method(&k.shot) {
        pane.call(
            &k.shot,
            &[
                amount,
                point.to_variant(),
                dir.to_variant(),
                flight.attacker.to_variant(),
            ],
        );
    } else {
        let bullet = StringName::from("bullet").to_variant();
        pane.call(&k.hurt, &[amount, point.to_variant(), bullet]);
    }
    if !pane.is_instance_valid() {
        return Some(rid);
    }
    pane.call(&k.is_broken, &[]).booleanize().then_some(rid)
}

/// `GSHealth.apply`, with its signals.
fn hurt(k: &Keys, health: &mut Obj, damage: &mut Obj, victim: i64) {
    let kind = held::<Object>(damage, &k.kind).map(|t| type_of(k, &t));
    let mut vitals = Vitals {
        health: read(health, &k.health),
        max_health: read(health, &k.max_health),
        armour: read(health, &k.armour),
        alive: read(health, &k.alive),
        invulnerable: read(health, &k.invulnerable),
        invulnerable_until: read(health, &k.invulnerable_until_tick),
        cannot_die: read(health, &k.cannot_die),
        last_stand: read(health, &k.last_stand_health),
        last_damage_tick: read(health, &k.last_damage_tick),
        damage_taken: read(health, &k.damage_taken),
        ..Vitals::default()
    };
    let mut row = Damage {
        tick: read(damage, &k.tick),
        ..Damage::new(0, victim, read(damage, &k.amount), None)
    };
    vitals.apply(&mut row, kind.as_ref());
    if let Some(why) = row.refused {
        refuse(k, damage, why, "", victim);
        return;
    }
    let told = [damage.to_variant()];
    write(health, &k.last_damage_tick, vitals.last_damage_tick);
    if row.amount <= 0.0 {
        health.emit_signal(&k.damaged, &told);
        return;
    }
    write(damage, &k.armour_absorbed, row.armour_absorbed);
    write(damage, &k.health_lost, row.health_lost);
    write(health, &k.health, vitals.health);
    write(health, &k.damage_taken, vitals.damage_taken);
    if row.armour_absorbed > 0.0 {
        write(health, &k.armour, vitals.armour);
        health.emit_signal(&k.armour_changed, &[vitals.armour.to_variant()]);
    }
    if !row.lethal {
        health.emit_signal(&k.damaged, &told);
        return;
    }
    // The setter announces the change.
    write(health, &k.alive, false);
    write(damage, &k.lethal, true);
    write(health, &k.last_fatal, &*damage);
    health.emit_signal(&k.damaged, &told);
    health.emit_signal(&k.died, &told);
}

/// Every shot of a tick, in order, on the server.
pub(crate) fn resolve_all(manager: &Obj, shots: &VarArray) {
    if shots.is_empty() {
        return;
    }
    KEYS.with(|k| {
        let mut desk = Desk::open(k, manager);
        for item in shots.iter_shared() {
            let Ok(mut shot) = item.try_to::<Obj>() else {
                continue;
            };
            if desk.as_mut().is_some_and(|d| d.shot(k, &mut shot)) {
                continue;
            }
            manager.clone().call(&k.resolve_shot, &[item]);
            // The script may have killed, moved or registered somebody, and it makes the rate limiter.
            desk = Desk::open(k, manager);
        }
    });
}
