//! `GSCombatManager.resolve_shot`: a shot validated, rewound, traced against the world and the registered hitbox sets,
//! resolved, applied to the victims' health and announced, without a script call per pellet or per victim.
//!
//! What still reaches script: a class that overrides one of the hooks named in the [`Stock`] tables below, the game's
//! `adjust`, `team_of`, `pass_through_fn`, material, rewind and observer callables, an immunity rule, a breakable
//! pane, and the manager's own signals. Hitbox sets and boxes are read as data: a subclass with a ray of its own is
//! not asked.

#[cfg(feature = "weapon")]
pub(crate) mod bullets;

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{
    CollisionObject3D, GDScript, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    Time, World3D,
};
use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_damage::{
    Damage, DamageType, GroupScales, Refused, Resolver, Rules, Side, Sides, Vitals, coarse, side_of,
};
use gs_sim_math::Vec3;
use gs_sim_weapon::bullet::{
    Found, HitSet, Hitbox, Pen, Shape, V3, WorldHit, WorldTrace, Xform, bounce, grazing_deg,
    hits_bounds, normalized, trace_ray,
};

use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::sever::group_of;
use crate::stock::Stock;

pub(crate) type Obj = Gd<Object>;

names!(Keys {
    adjust,
    alive,
    allow,
    amount,
    are_team_mates,
    armour,
    armour_absorbed,
    armour_changed,
    armour_share,
    armour_wear,
    attacker,
    base_amount,
    begin_shot,
    body_cost,
    body_zones,
    bounds_offset,
    bounds_radius,
    buckets = "_buckets",
    burst,
    by_entity = "_by_entity",
    cannot_die,
    collider,
    collision_mask,
    config,
    contains_point,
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
    emit_limb = "_emit_limb_hit",
    damages,
    default_damage_type,
    default_resistance,
    deferred,
    died,
    direction,
    distance,
    duplicate_scaled,
    enabled,
    entity_killed,
    exclude,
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
    is_immune,
    kind = "type",
    lag_compensation,
    last_damage_tick,
    last_fatal,
    last_stand_health,
    last_sweep = "_last_sweep_ms",
    lethal,
    lethal_is_final,
    limb,
    limiter = "_shot_limiter",
    log_damage = "_log_damage",
    make_limiter = "_make_limiter",
    material,
    material_fn,
    material_shape_fn,
    materials,
    max_depth,
    max_health,
    max_origin_error,
    max_passes,
    max_range,
    max_rewind_ms,
    max_rewind_sec,
    max_ricochets,
    maximum,
    min_damage,
    minimum,
    multipliers = "_multipliers",
    new,
    normal,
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
    penetration_players,
    penetration_scale,
    penetrations,
    point,
    power,
    precedence,
    radius,
    rate,
    ray_observer,
    reference_speed,
    reflection,
    refusal,
    refused,
    reject_future_ticks,
    resolve,
    resolve_owner,
    resolve_shot,
    resolver,
    restore_fn,
    rewind_fn,
    rewinds = "_rewinds",
    ricochet_angle,
    ricochet_enabled,
    ricochet_keep,
    ricochet_materials,
    ricochets,
    rules,
    self_damage,
    self_scale,
    set_list = "_set_list",
    sets = "_sets",
    sets_revision,
    shape,
    sheet_thickness,
    shot,
    shot_refused,
    shot_resolved,
    shots_refused = "_shots_refused",
    shots_resolved = "_shots_resolved",
    speed,
    sets_near,
    sphere_observer,
    splash_damage,
    splash_hurts_owner,
    splash_radius,
    splash_type,
    sweep = "sweep_interval_ms",
    team_of,
    tick,
    tick_rate,
    trace,
    trace_pellet,
    trace_shots,
    tracer = "_tracer",
    uses_hit_groups,
    victim,
    weapon_id,
    world = "_world",
    world_ray = "_world_ray",
    is_critical,
    same_team = "_same_team",
    limb_hit,
    limb_min_damage,
    limb_target_fn,
    hit_limb,
    hit,
});

thread_local! {
    pub(crate) static KEYS: Keys = Keys::default();
}

static MANAGERS: Stock = Stock::new("gs_combat_manager.gd", &["resolve_shot"]);
static SETS: Stock = Stock::new("gs_hitbox_set.gd", &["contains_point", "overlaps_sphere"]);
static TRACES: Stock = Stock::new("gs_trace_physics.gd", &["_world_ray"]);
static TRACERS: Stock = Stock::new(
    "gs_pellet_tracer.gd",
    &["trace_pellet", "begin_shot", "sets_near"],
);
static RESOLVERS: Stock = Stock::new(
    "gs_damage_resolver.gd",
    &[
        "resolve",
        "is_critical",
        "reflection",
        "are_team_mates",
        "_same_team",
    ],
);
pub(super) static HEALTHS: Stock = Stock::new("gs_health.gd", &["apply"]);
static LIMITERS: Stock = Stock::new("gs_rate_limiter.gd", &["allow"]);
static CONFIGS: Stock = Stock::new("gs_combat_config.gd", &["max_rewind_sec"]);
static IMMUNITIES: Stock = Stock::new("gs_damage_immunity.gd", &["is_immune"]);

/// Whether `entity` ignores the damage kind `kind`: the table a class profile wrote, or an override's answer.
fn is_immune(k: &Keys, immunity: &Obj, entity: i64, kind: &str) -> bool {
    let kind = StringName::from(kind);
    if !IMMUNITIES.extends(immunity) || IMMUNITIES.own(immunity) != 0 {
        return immunity
            .clone()
            .call(&k.is_immune, &[entity.to_variant(), kind.to_variant()])
            .booleanize();
    }
    immunity
        .get(&k.by_entity)
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|all| all.get(entity)?.try_to::<AnyDictionary>().ok())
        .is_some_and(|kinds| {
            kinds.contains_key(&kind) || kinds.contains_key(&StringName::from("all"))
        })
}

pub(super) const DAMAGE: &str = "res://addons/gs_combat/core/gs_damage.gd";
/// How far past a broken pane the round starts again.
const PANE_STEP: f32 = 0.01;
/// How far off the wall a ricochet starts.
const BOUNCE_STEP: f32 = 0.02;

pub(super) fn v3(v: Vector3) -> V3 {
    [v.x, v.y, v.z]
}

pub(super) fn vector(v: V3) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

pub(super) fn vec(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn xform(t: Transform3D) -> Xform {
    let row = |i: usize| v3(t.basis.rows[i]);
    Xform {
        b: [row(0), row(1), row(2)],
        o: v3(t.origin),
    }
}

pub(super) fn list(of: &Gd<impl Inherits<Object>>, name: &StringName) -> VarArray {
    of.upcast_ref()
        .get(name)
        .try_to::<AnyArray>()
        .map(any_dict::array)
        .unwrap_or_default()
}

/// The `trace_shots` diagnostic: each damage of the shot goes to the manager's log.
pub(super) fn log_damages(k: &Keys, manager: &mut Obj, shot: &Obj) {
    for damage in list(shot, &k.damages).iter_shared() {
        manager.call(&k.log_damage, &[damage]);
    }
}

pub(super) fn dictionary(of: &Gd<impl Inherits<Object>>, name: &StringName) -> VarDictionary {
    any_dict::element(&of.upcast_ref().get(name))
}

pub(super) fn callable(of: &Obj, name: &StringName) -> Option<Callable> {
    of.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// The object a dictionary holds under an entity id, if it is still alive.
pub(super) fn entry(of: &VarDictionary, id: i64) -> Option<Obj> {
    of.get(id)?.try_to::<Option<Obj>>().ok().flatten()
}

/// The game's team lookup; every entity is on no team without one.
struct Teams(Option<Callable>, Option<bool>);

impl Sides for Teams {
    fn team_of(&self, entity: i64) -> i64 {
        // A resolver's own `_same_team` has answered: both on one team, or neither on any.
        if let Some(same) = self.1 {
            return i64::from(same);
        }
        self.0
            .as_ref()
            .and_then(|f| f.call(&[entity.to_variant()]).try_to_relaxed().ok())
            .unwrap_or(0)
    }
}

/// One `GSHitbox` as it stands.
pub(super) fn hitbox_of(k: &Keys, node: &Gd<Node3D>) -> Hitbox {
    let mut hitbox = Hitbox::new(
        xform(node.get_global_transform()),
        Shape::from_code(read(node, &k.shape)),
        read(node, &k.radius),
        read(node, &k.height),
        v3(read(node, &k.half_extents)),
    );
    hitbox.damage_scale = read(node, &k.damage_scale);
    hitbox.precedence = read(node, &k.precedence);
    hitbox.enabled = read(node, &k.enabled);
    hitbox
}

/// The registered sets as the tracer reads them, with their nodes.
#[derive(Default)]
pub(crate) struct Bodies {
    revision: i64,
    pub(crate) nodes: Vec<Gd<Node3D>>,
    pub(crate) sets: Vec<HitSet>,
    pub(super) boxes: Vec<Vec<Gd<Node3D>>>,
    /// The entity each set is registered for; 0 when it is not.
    pub(crate) ids: Vec<i64>,
}

impl Bodies {
    pub(crate) fn gather(k: &Keys, manager: &Obj) -> Self {
        let mut out = Self {
            revision: read(manager, &k.sets_revision),
            ..Self::default()
        };
        let ids: HashMap<InstanceId, i64> = dictionary(manager, &k.sets)
            .iter_shared()
            .filter_map(|(id, set)| {
                let set = set.try_to::<Option<Obj>>().ok().flatten()?;
                Some((set.instance_id(), id.try_to().ok()?))
            })
            .collect();
        for item in list(manager, &k.set_list).iter_shared() {
            let Some(node) = item.try_to::<Option<Gd<Node3D>>>().ok().flatten() else {
                continue;
            };
            out.ids
                .push(ids.get(&node.instance_id()).copied().unwrap_or(0));
            out.push(k, node);
        }
        out
    }

    /// Reads the boxes of every set on a pellet's line.
    pub(crate) fn ready(&mut self, k: &Keys, from: V3, dir: V3, max: f64) {
        for at in 0..self.sets.len() {
            // `hits_bounds` is geometry only; `enabled` is read with the boxes.
            if !self.sets[at].pending || !hits_bounds(&self.sets[at], from, dir, max) {
                continue;
            }
            self.fill(k, at);
        }
    }

    pub(crate) fn fill(&mut self, k: &Keys, at: usize) {
        let set = &mut self.sets[at];
        set.pending = false;
        set.enabled = read(&self.nodes[at], &k.enabled);
        for item in list(&self.nodes[at], &k.hitboxes).iter_shared() {
            let Some(node) = item.try_to::<Option<Gd<Node3D>>>().ok().flatten() else {
                continue;
            };
            set.boxes.push(hitbox_of(k, &node));
            self.boxes[at].push(node);
        }
    }

    /// The point of a set's boxes nearest to `centre`; `None` when none of them is within `radius`.
    pub(super) fn nearest(
        &mut self,
        k: &Keys,
        at: usize,
        centre: Vector3,
        radius: f64,
    ) -> Option<Vector3> {
        if self.sets[at].pending {
            self.fill(k, at);
        }
        let set = &self.sets[at];
        let from = v3(centre);
        if !set.enabled || !set.boxes.iter().any(|b| b.overlaps_sphere(from, radius)) {
            return None;
        }
        let mut best = (f32::INFINITY, vector(set.centre));
        for hitbox in set.boxes.iter().filter(|b| b.enabled) {
            let point = vector(hitbox.closest_point(from));
            let far = point.distance_squared_to(centre);
            if far < best.0 {
                best = (far, point);
            }
        }
        Some(best.1)
    }
}

/// What a ray met, for the pane and the material questions.
pub(super) struct Met {
    pub(super) collider: Variant,
    rid: Option<Rid>,
    shape: i64,
    material: Option<StringName>,
}

/// `GSTrace._world_ray`, keeping what the last ray met.
pub(super) struct Space {
    /// `None` for a trace without a world (every ray misses) or with a `_world_ray` of its own.
    direct: Option<(
        Gd<PhysicsDirectSpaceState3D>,
        Gd<PhysicsRayQueryParameters3D>,
    )>,
    own: bool,
    glass: Option<Obj>,
    mask: u32,
    #[cfg(feature = "trace")]
    flat: bool,
    trace: Obj,
    first: Array<Rid>,
    skip: Array<Rid>,
    by_body: Option<Callable>,
    by_shape: Option<Callable>,
    pub(super) met: Option<Met>,
}

impl Space {
    pub(super) fn new(k: &Keys, trace: &Obj) -> Self {
        Self::open(k, trace, false)
    }

    /// The backend's own ray, whatever `_world_ray` a subclass declares: what `super` in one of those means.
    pub(super) fn plain(k: &Keys, trace: &Obj) -> Self {
        Self::open(k, trace, true)
    }

    fn open(k: &Keys, trace: &Obj, plain: bool) -> Self {
        static GLASS: Stock = Stock::new("fc_glass_trace.gd", &["_world_ray"]);
        let glass_trace = !plain && GLASS.extends(trace) && GLASS.own(trace) == 0;
        let glass = if glass_trace {
            crate::game_frame::obj(trace, "glass")
        } else {
            None
        };
        #[cfg(feature = "trace")]
        let flat = if plain {
            FLAT.extends(trace)
        } else {
            flat_stock(trace)
        };
        let own = !plain && TRACES.own(trace) != 0 && !glass_trace;
        let mask = if glass_trace || !own {
            read::<u32>(trace, &k.collision_mask)
        } else {
            0
        };
        let first: Array<Rid> = read(trace, &k.exclude_rids);
        let skip = first.duplicate_shallow();
        let space = if own {
            None
        } else {
            held::<World3D>(trace, &k.world).and_then(|w| w.get_direct_space_state())
        };
        let direct = space.map(|space| {
            let mut query = PhysicsRayQueryParameters3D::new_gd();
            query.set_collision_mask(mask);
            query.set_collide_with_areas(false);
            query.set_collide_with_bodies(true);
            query.set_hit_from_inside(false);
            query.set_exclude(&skip);
            (space, query)
        });
        Self {
            direct,
            own,
            glass,
            mask,
            #[cfg(feature = "trace")]
            flat,
            trace: trace.clone(),
            first,
            skip,
            by_body: callable(trace, &k.material_fn),
            by_shape: callable(trace, &k.material_shape_fn),
            met: None,
        }
    }

    /// Lets the rays after this one through a body.
    fn pass(&mut self, k: &Keys, rid: Rid) {
        self.skip.push(rid);
        if let Some((_, query)) = &mut self.direct {
            query.set_exclude(&self.skip);
        }
        if self.own {
            write(&mut self.trace, &k.exclude_rids, self.skip.clone());
        }
    }

    /// The next pellet meets again what this one went through.
    fn close(&mut self, k: &Keys) {
        if self.skip.len() == self.first.len() {
            return;
        }
        self.skip = self.first.duplicate_shallow();
        if let Some((_, query)) = &mut self.direct {
            query.set_exclude(&self.skip);
        }
        if self.own {
            write(&mut self.trace, &k.exclude_rids, self.first.clone());
        }
    }

    /// Whether a bound physics world had no space state to ask: every ray misses then.
    pub(super) fn stranded(&self, k: &Keys) -> bool {
        !self.own && self.direct.is_none() && held::<World3D>(&self.trace, &k.world).is_some()
    }

    pub(super) fn material(&self, met: &Met) -> StringName {
        if let Some(known) = &met.material {
            return known.clone();
        }
        let told = if let Some(ask) = &self.by_shape {
            ask.call(&[met.collider.clone(), met.shape.to_variant()])
        } else if let Some(ask) = &self.by_body {
            crate::port_gs_physics::told(ask, &met.collider)
        } else {
            return StringName::default();
        };
        told.try_to_relaxed::<StringName>().unwrap_or_default()
    }

    fn own_ray(&mut self, k: &Keys, from: V3, dir: V3, max: f64) -> Option<WorldHit> {
        let hit = self
            .trace
            .call(
                &k.world_ray,
                &[
                    vector(from).to_variant(),
                    vector(dir).to_variant(),
                    max.to_variant(),
                ],
            )
            .try_to::<Option<Obj>>()
            .ok()
            .flatten()?;
        let distance: f64 = read(&hit, &k.distance);
        if distance < 0.0 {
            return None;
        }
        let collider = hit.get(&k.collider);
        self.met = Some(Met {
            rid: collider
                .try_to::<Option<Gd<CollisionObject3D>>>()
                .ok()
                .flatten()
                .map(|body| body.get_rid()),
            collider,
            shape: -1,
            material: Some(read(&hit, &k.material)),
        });
        Some(struck(
            distance,
            read(&hit, &k.point),
            read(&hit, &k.normal),
        ))
    }
}

pub(crate) fn struck(distance: f64, point: Vector3, normal: Vector3) -> WorldHit {
    WorldHit {
        distance,
        point: v3(point),
        normal: v3(normal),
        material: 0,
        resistance: 0.0,
        ricochet: false,
        sheet: 0.0,
        pane: false,
    }
}

impl WorldTrace for Space {
    fn ray(&mut self, from: V3, dir: V3, max: f64) -> Option<WorldHit> {
        self.met = None;
        #[cfg(feature = "trace")]
        if self.flat {
            return self.flat_ray(vector(from), vector(dir), max);
        }
        if self.own {
            return KEYS.with(|k| self.own_ray(k, from, dir, max));
        }
        let (space, query) = self.direct.as_mut()?;
        let start = vector(from);
        if let Some(glass) = &self.glass {
            let mask = super::glass::mask_of(glass, start, self.mask);
            query.set_collision_mask(mask);
        }
        query.set_from(start);
        query.set_to(start + vector(dir) * max as f32);
        let hit = space.intersect_ray(&*query);
        if hit.is_empty() {
            return None;
        }
        let point: Vector3 = hit.get("position")?.to();
        let normal: Vector3 = hit.get("normal")?.to();
        self.met = Some(Met {
            collider: hit.get("collider")?,
            rid: hit.get("rid").and_then(|rid| rid.try_to().ok()),
            shape: hit
                .get("shape")
                .and_then(|shape| shape.try_to_relaxed().ok())
                .unwrap_or(-1),
            material: None,
        });
        Some(struck(f64::from(start.distance_to(point)), point, normal))
    }
}

/// A number a dictionary holds under a name, as a StringName or a String.
pub(super) fn named(of: &VarDictionary, name: &StringName) -> Option<f64> {
    of.get(name)
        .or_else(|| of.get(&name.to_string().to_variant()))?
        .try_to_relaxed::<f64>()
        .ok()
}

/// A shot's `GSPenetration`, scaled.
struct Round {
    pen: Pen,
    listed: Variant,
    materials: VarDictionary,
    zones: VarDictionary,
    sheets: VarDictionary,
    resistance: f64,
}

impl Round {
    /// `None` for a round that goes through nothing.
    fn open(k: &Keys, manager: &Obj, of: &Obj, scale: f64) -> Option<Self> {
        let power: f64 = read(of, &k.power);
        let pen = Pen {
            power: power * scale,
            max_depth: read(of, &k.max_depth),
            body_cost: read(of, &k.body_cost),
            speed: read(of, &k.speed),
            reference_speed: read(of, &k.reference_speed),
            min_damage: read(of, &k.min_damage),
            max_passes: read(of, &k.max_passes),
            ricochet_angle: read(of, &k.ricochet_angle),
            ricochet_keep: read(of, &k.ricochet_keep),
            max_ricochets: read(of, &k.max_ricochets),
            ricochet_enabled: read(manager, &k.ricochet_enabled),
            players: read(manager, &k.penetration_players),
            ..Pen::default()
        };
        (power > 0.0 && pen.power > 0.0 && pen.max_passes > 0).then(|| Self {
            pen,
            listed: of.get(&k.ricochet_materials),
            materials: dictionary(of, &k.materials),
            zones: dictionary(of, &k.body_zones),
            sheets: dictionary(manager, &k.sheet_thickness),
            resistance: read(of, &k.default_resistance),
        })
    }

    fn bounces(&self, material: &StringName, dir: V3, normal: V3, bounces: i64) -> bool {
        let square: f32 = normal.iter().map(|n| n * n).sum();
        self.pen.ricochet_enabled
            && bounces < self.pen.max_ricochets
            && square >= 0.25
            && self.pen.ricochet_angle > 0.0
            && grazing_deg(dir, normal) <= self.pen.ricochet_angle
            && self
                .listed
                .call("has", &[material.to_string().to_variant()])
                .booleanize()
    }
}

/// What a round has spent when it meets a body.
#[derive(Clone, Copy)]
struct Wear {
    strength: f64,
    passes: i64,
    walls: i64,
    bounces: i64,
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
            let (Ok(name), Ok(scale)) = (
                name.try_to_relaxed::<StringName>(),
                scale.try_to_relaxed::<f64>(),
            ) else {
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
pub(crate) fn allow_peer(limiter: &mut Obj, key: i64) -> bool {
    if LIMITERS.own(limiter) != 0 || !LIMITERS.extends(limiter) {
        return limiter.call("allow", &[key.to_variant()]).booleanize();
    }
    KEYS.with(|k| allow(k, limiter, &key.to_variant(), 1.0))
}

pub(crate) fn charge(limiter: &mut Obj, key: i64, cost: f64) -> bool {
    if LIMITERS.own(limiter) != 0 || !LIMITERS.extends(limiter) {
        return limiter.call("allow", vslice![key, cost]).booleanize();
    }
    KEYS.with(|k| allow(k, limiter, &key.to_variant(), cost))
}
pub(crate) fn allow_address(limiter: &mut Obj, key: &GString) -> bool {
    if LIMITERS.own(limiter) != 0 || !LIMITERS.extends(limiter) {
        return limiter.call("allow", &[key.to_variant()]).booleanize();
    }
    KEYS.with(|k| allow(k, limiter, &key.to_variant(), 1.0))
}
fn allow(k: &Keys, limiter: &mut Obj, key: &Variant, cost: f64) -> bool {
    let now = Time::singleton().get_ticks_msec() as i64;
    let rate: f64 = read(limiter, &k.rate);
    let burst: f64 = read(limiter, &k.burst);
    let refilled = |entry: &VarArray| {
        let tokens: f64 = entry
            .get(0)
            .and_then(|v| v.try_to_relaxed().ok())
            .unwrap_or(0.0);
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
        allowed = tokens >= cost;
        let left = if allowed { tokens - cost } else { tokens };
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
    teams: Teams,
    pure: Resolver,
    own_groups: Vec<StringName>,
    sets: VarDictionary,
    owners: VarDictionary,
    bodies: Bodies,
    script: Option<Gd<GDScript>>,
    own_resolver: bool,
    immunity: Option<Obj>,
    /// Bodies may have moved, died or come back since they were read.
    stale: bool,
}

impl Desk {
    /// `None` for a manager that is not set up.
    fn open(k: &Keys, manager: &Obj) -> Option<Self> {
        let config = held::<Object>(manager, &k.config)?;
        let trace = held::<Object>(manager, &k.trace)?;
        let resolver = held::<Object>(manager, &k.resolver)?;
        let rules = rules_of(k, &held::<Object>(&resolver, &k.rules)?);
        let teams = callable(&resolver, &k.team_of);
        let bodies = Bodies::gather(k, manager);
        let (groups, own_groups) = groups_of(k, &resolver);
        Some(Self {
            manager: manager.clone(),
            adjust: callable(&resolver, &k.adjust),
            observer: callable(&trace, &k.ray_observer),
            teams: Teams(teams, None),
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
            own_resolver: RESOLVERS.own(&resolver) != 0,
            immunity: held::<Object>(&resolver, &k.immunity),
            resolver,
            script: None,
            stale: false,
        })
    }

    fn healthy(&self, k: &Keys, id: i64) -> Option<Obj> {
        entry(&dictionary(&self.manager, &k.healths), id)
    }

    fn mates(&self, k: &Keys, a: i64, b: i64) -> bool {
        if self.own_resolver {
            self.resolver
                .clone()
                .call(&k.are_team_mates, &[a.to_variant(), b.to_variant()])
                .booleanize()
        } else {
            Resolver::are_team_mates(&self.teams, a, b)
        }
    }

    fn refusal(&self, k: &Keys, shot: &Obj, attacker: i64) -> Option<&'static str> {
        if read(&self.config, &k.reject_future_ticks) && read::<i64>(shot, &k.tick) < 0 {
            return Some("negative tick");
        }
        if !read::<Vector3>(shot, &k.origin).is_finite()
            || !read::<Vector3>(shot, &k.direction).is_finite()
            || read::<Array<Vector3>>(shot, &k.pellets)
                .iter_shared()
                .any(|pellet| !pellet.is_finite())
        {
            return Some("non-finite shot");
        }
        if held::<Object>(&self.manager, &k.limiter).is_none() {
            self.manager.clone().call(&k.make_limiter, &[]);
        }
        if let Some(mut limiter) = held::<Object>(&self.manager, &k.limiter) {
            let allowed = if LIMITERS.own(&limiter) == 0 {
                allow(k, &mut limiter, &attacker.to_variant(), 1.0)
            } else {
                limiter
                    .call(&k.allow, &[attacker.to_variant()])
                    .booleanize()
            };
            if !allowed {
                return Some("shot rate exceeded");
            }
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
        self.script.as_mut()?.call(&k.new, &[]).try_to::<Obj>().ok()
    }

    /// `resolve_shot`.
    fn shot(&mut self, k: &Keys, shot: &mut Obj, view_tick: f64) {
        let attacker: i64 = read(shot, &k.attacker);
        if let Some(why) = self.refusal(k, shot, attacker) {
            let count: i64 = read(&self.manager, &k.shots_refused);
            write(&mut self.manager, &k.shots_refused, count + 1);
            self.manager
                .emit_signal(&k.shot_refused, &[shot.to_variant(), why.to_variant()]);
            return;
        }
        let told: Vector3 = read(shot, &k.origin);
        let most: f64 = read(&self.config, &k.max_origin_error);
        if let Some(believed) = self.believed(k, attacker)
            && f64::from(believed.distance_to(told)) > most
        {
            write(shot, &k.origin, believed);
        }

        // Nothing between here and the restore may return early.
        let restore = self.rewind(k, shot, view_tick);
        if self.stale
            || restore.is_some()
            || self.bodies.revision != read::<i64>(&self.manager, &k.sets_revision)
        {
            self.regather(k);
        }
        self.trace_shot(k, shot);
        if read::<f64>(shot, &k.splash_radius) > 0.0 {
            self.splash(k, shot, attacker);
        }
        if let Some(restore) = &restore {
            restore.call(&[]);
        }

        let died = read(&self.manager, &k.is_authority) && self.apply_all(k, shot);
        self.stale = restore.is_some() || died;
        let count: i64 = read(&self.manager, &k.shots_resolved);
        write(&mut self.manager, &k.shots_resolved, count + 1);
        if read(&self.config, &k.trace_shots) {
            log_damages(k, &mut self.manager, shot);
        }
        self.manager
            .emit_signal(&k.shot_resolved, &[shot.to_variant()]);
    }

    /// Puts the world back to what the shooter saw; the callable that restores it.
    fn rewind(&mut self, k: &Keys, shot: &Obj, view_tick: f64) -> Option<Callable> {
        // A view tick that is not a number is the present, like a negative one.
        if !view_tick.is_finite()
            || view_tick < 0.0
            || !read::<bool>(&self.config, &k.lag_compensation)
        {
            return None;
        }
        let back = callable(&self.manager, &k.rewind_fn)?;
        let restore = callable(&self.manager, &k.restore_fn)?;
        let most = if CONFIGS.extends(&self.config) && CONFIGS.own(&self.config) == 0 {
            self.config
                .get(&k.max_rewind_ms)
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
                * 0.001
        } else {
            self.config
                .call(&k.max_rewind_sec, &[])
                .try_to_relaxed()
                .unwrap_or(0.0)
        };
        let rate: f64 = self
            .manager
            .get(&k.tick_rate)
            .try_to_relaxed()
            .unwrap_or(0.0);
        let oldest = read::<i64>(shot, &k.tick) as f64 - most * rate;
        back.call(&[view_tick.max(oldest).to_variant()]);
        let count: i64 = read(&self.manager, &k.rewinds);
        write(&mut self.manager, &k.rewinds, count + 1);
        Some(restore)
    }

    /// The pellets of a shot.
    fn trace_shot(&mut self, k: &Keys, shot: &mut Obj) {
        for name in [&k.impacts, &k.penetrations, &k.ricochets] {
            shot.get(name).call("clear", &[]);
        }
        let pellets: Array<Vector3> = read(shot, &k.pellets);
        let mut impacts: Array<Vector3> = read(shot, &k.impacts);
        let mut flight = self.flight(k, shot);
        if read(shot, &k.deferred) {
            for dir in pellets.iter_shared() {
                impacts.push(flight.origin + dir * flight.max as f32);
            }
            return;
        }
        let mine = entry(&self.sets, flight.attacker).map(|s| s.instance_id());
        let mut skip: Vec<bool> = self
            .bodies
            .nodes
            .iter()
            .map(|n| Some(n.instance_id()) == mine)
            .collect();
        let mut tracer = held::<Object>(&self.manager, &k.tracer).filter(|t| TRACERS.own(t) != 0);
        // A tracer that posed the shot names the bodies that can hold the muzzle, except under the broad rule.
        let posed = tracer
            .as_mut()
            .is_some_and(|t| t.call(&k.begin_shot, &[shot.to_variant()]).booleanize());
        let near = tracer
            .as_mut()
            .filter(|_| posed && !self.pure.rules.pass_through_team_mates)
            .map(|t| {
                // A copy of the manager's list keeps the element type `sets_near` asks for.
                let out = self.manager.get(&k.set_list).call("duplicate", &[]);
                out.call("clear", &[]);
                t.call(&k.sets_near, &[flight.origin.to_variant(), out.clone()]);
                any_dict::array(out.to::<AnyArray>())
                    .iter_shared()
                    .filter_map(|v| Some(v.try_to::<Option<Obj>>().ok()??.instance_id()))
                    .collect::<Vec<InstanceId>>()
            });
        self.pass_through(k, shot, &flight, near.as_deref(), &mut skip);
        let scale: f64 = read(&self.manager, &k.penetration_scale);
        let pen = held::<Object>(shot, &k.penetration)
            .filter(|_| read(&self.manager, &k.penetration_enabled));
        flight.round = pen
            .as_ref()
            .and_then(|p| Round::open(k, &self.manager, p, scale));

        if let Some(mut tracer) = tracer {
            let mut excluded = VarArray::new();
            for (node, _) in self.bodies.nodes.iter().zip(&skip).filter(|(_, s)| **s) {
                excluded.push(&node.to_variant());
            }
            write(&mut self.trace, &k.exclude, excluded.clone());
            let scaled = pen
                .filter(|_| flight.round.is_some())
                .map_or(Variant::nil(), |mut p| {
                    p.call(&k.duplicate_scaled, &[scale.to_variant()])
                });
            let kind = flight
                .kind
                .as_ref()
                .map_or(Variant::nil(), ToGodot::to_variant);
            for at in 0..pellets.len() {
                tracer.call(
                    &k.trace_pellet,
                    &[
                        shot.to_variant(),
                        (at as i64).to_variant(),
                        kind.clone(),
                        scaled.clone(),
                        excluded.to_variant(),
                    ],
                );
            }
            return;
        }

        let mut space = Space::new(k, &self.trace);
        for (at, dir) in pellets.iter_shared().enumerate() {
            let end = self.walk(k, shot, &flight, at as i64, dir, &mut space, &skip);
            impacts.push(end);
            space.close(k);
        }
    }

    /// What every pellet of a shot has in common, and the shot's type and weapon for the damage rules.
    fn flight(&mut self, k: &Keys, shot: &Obj) -> Flight {
        let kind = self.damage_type(k, shot);
        let weapon: StringName = read(shot, &k.weapon_id);
        self.pure.types = kind.iter().map(|t| type_of(k, t)).collect();
        self.pure.weapons = vec![weapon.to_string()];
        Flight {
            attacker: read(shot, &k.attacker),
            max: read(shot, &k.max_range),
            origin: read(shot, &k.origin),
            amount: read::<f64>(shot, &k.damage) * read::<f64>(&self.config, &k.damage_scale),
            weapon,
            tick: read(shot, &k.tick),
            kind,
            round: None,
        }
    }

    /// `pass_through_sets`: the bodies a shot does not see, by the game's policy or the team rules.
    fn pass_through(
        &self,
        k: &Keys,
        shot: &Obj,
        flight: &Flight,
        near_only: Option<&[InstanceId]>,
        skip: &mut [bool],
    ) {
        let policy = callable(&self.manager, &k.pass_through_fn);
        let at_muzzle = self.pure.rules.pass_through_team_mate_at_muzzle;
        let everywhere = self.pure.rules.pass_through_team_mates;
        if policy.is_none() && !everywhere && !at_muzzle {
            return;
        }
        for (at, skip) in skip.iter_mut().enumerate() {
            if near_only.is_some_and(|n| !n.contains(&self.bodies.nodes[at].instance_id())) {
                continue;
            }
            let bounds = &self.bodies.sets[at];
            // The bounds first: nearly every body is far from the muzzle.
            let near = f64::from(vector(bounds.centre).distance_to(flight.origin)) <= bounds.radius;
            let mut node = self.bodies.nodes[at].clone();
            let holds = near
                && if SETS.extends(&node) && SETS.own(&node) == 0 {
                    super::trace::GSSimCombatTrace::set_overlaps(node.clone(), flight.origin, 0.0)
                } else {
                    node.call(&k.contains_point, &[flight.origin.to_variant()])
                        .booleanize()
                };
            if !everywhere && !holds {
                continue;
            }
            let entity = self.bodies.ids[at];
            if entity == flight.attacker {
                continue;
            }
            let passes = if everywhere && self.mates(k, flight.attacker, entity) {
                true
            } else if !holds {
                false
            } else if let Some(policy) = &policy {
                policy
                    .call(&[shot.to_variant(), node.to_variant(), entity.to_variant()])
                    .booleanize()
            } else {
                at_muzzle && self.mates(k, flight.attacker, entity)
            };
            *skip |= passes;
        }
    }

    fn regather(&mut self, k: &Keys) {
        self.bodies = Bodies::gather(k, &self.manager);
        self.sets = dictionary(&self.manager, &k.sets);
        self.owners = dictionary(&self.manager, &k.owner_ids);
    }

    /// One pellet from the muzzle to where it stops, through the panes it breaks and the walls and bodies it has the
    /// power for.
    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        k: &Keys,
        shot: &Obj,
        flight: &Flight,
        pellet: i64,
        mut dir: Vector3,
        space: &mut Space,
        skip: &[bool],
    ) -> Vector3 {
        let mut skip = skip.to_vec();
        let mut from = flight.origin;
        let mut walked = 0.0;
        let mut power = flight.round.as_ref().map_or(0.0, |r| r.pen.power);
        let mut wear = Wear {
            strength: 1.0,
            passes: 0,
            walls: 0,
            bounces: 0,
        };
        loop {
            let left = flight.max - walked;
            if left <= 0.0 {
                return from;
            }
            let passing = flight
                .round
                .as_ref()
                .filter(|r| wear.passes < r.pen.max_passes && power > 0.0);
            self.bodies.ready(k, v3(from), v3(dir), left);
            let found = trace_ray(space, &mut self.bodies.sets, &skip, v3(from), v3(dir), left);
            let reach = found.as_ref().map_or(left, Found::distance);
            self.observe(from, dir, reach);
            match found {
                None => return from + dir * left as f32,
                Some(Found::Body {
                    set,
                    index,
                    distance,
                    point,
                    ..
                }) => {
                    let point = vector(point);
                    if let Some(round) = &flight.round
                        && (wear.passes > 0 || wear.bounces > 0)
                    {
                        wear.strength = round.pen.strength(power);
                    }
                    let at = (set, index);
                    let hurt =
                        self.strike(k, shot, flight, dir, at, point, distance + walked, wear);
                    let Some(round) = passing.filter(|r| hurt && r.pen.players) else {
                        return point;
                    };
                    power -= round.pen.body_cost
                        * self.zone(k, round, at)
                        * round.pen.speed_factor(power);
                    if power <= 0.0 {
                        return point;
                    }
                    skip[set] = true;
                    wear.passes += 1;
                    walked += distance;
                    from = point + dir * PANE_STEP;
                }
                Some(Found::World { hit, inside_start }) => {
                    let point = vector(hit.point);
                    let normal = vector(hit.normal);
                    let Some(met) = space.met.take() else {
                        return point;
                    };
                    if broken(k, flight, dir, point, &met) {
                        if let Some(rid) = met.rid {
                            space.pass(k, rid);
                        }
                        walked += hit.distance;
                        from = point + dir * PANE_STEP;
                        continue;
                    }
                    let Some(round) = &flight.round else {
                        return point;
                    };
                    let material = space.material(&met);
                    if round.bounces(&material, v3(dir), hit.normal, wear.bounces) {
                        let angle = grazing_deg(v3(dir), hit.normal);
                        dir = vector(normalized(bounce(v3(dir), hit.normal)));
                        power *= round.pen.ricochet_keep;
                        wear.bounces += 1;
                        let mut told = VarDictionary::new();
                        told.set("pellet", pellet);
                        told.set("material", &material);
                        told.set("point", point);
                        told.set("normal", normal);
                        told.set("angle", angle);
                        told.set("direction", dir);
                        shot.get(&k.ricochets).call("append", &[told.to_variant()]);
                        walked += hit.distance;
                        from = point + normal * BOUNCE_STEP;
                        if power <= 0.0 || walked >= flight.max {
                            return point;
                        }
                        continue;
                    }
                    let Some(round) = passing else {
                        return point;
                    };
                    let (exit, out, sheet) = if inside_start {
                        (point, normal, false)
                    } else {
                        let depth = round.pen.max_depth;
                        let back = -dir;
                        let start = point + dir * depth as f32;
                        let far = space.ray(v3(start), v3(back), depth);
                        self.observe(start, back, far.as_ref().map_or(depth, |f| f.distance));
                        if let Some(far) = far {
                            (vector(far.point), vector(far.normal), false)
                        } else if let Some(thick) =
                            named(&round.sheets, &material).filter(|t| *t > 0.0)
                        {
                            (point + dir * thick as f32, -normal, true)
                        } else {
                            return point;
                        }
                    };
                    let entry = if inside_start { from } else { point };
                    let thickness = f64::from(if inside_start {
                        point.distance_to(from)
                    } else {
                        point.distance_to(exit)
                    });
                    let resistance = named(&round.materials, &material)
                        .unwrap_or(round.resistance)
                        .max(0.0);
                    let cost = thickness * resistance * round.pen.speed_factor(power);
                    power -= cost;
                    if power <= 0.0 {
                        return point;
                    }
                    let mut told = VarDictionary::new();
                    told.set("pellet", pellet);
                    told.set("material", &material);
                    told.set("thickness", thickness);
                    told.set("cost", cost);
                    told.set("entry", entry);
                    told.set("exit", exit);
                    told.set("entry_normal", normal);
                    told.set("exit_normal", out);
                    told.set("sheet", sheet);
                    shot.get(&k.penetrations)
                        .call("append", &[told.to_variant()]);
                    wear.passes += 1;
                    wear.walls += 1;
                    walked += hit.distance + if inside_start { 0.0 } else { thickness };
                    from = exit + dir * PANE_STEP;
                }
            }
        }
    }

    fn observe(&self, from: Vector3, dir: Vector3, reach: f64) {
        if let Some(observer) = &self.observer {
            notify_ray(observer, from, dir, reach);
        }
    }

    /// What a body part costs a round, as the rules name parts.
    fn zone(&self, k: &Keys, round: &Round, (set, index): (usize, usize)) -> f64 {
        let name: StringName = read(&self.bodies.boxes[set][index], &k.group);
        let text = name.to_string();
        let name = match text.as_str() {
            "" => StringName::from("generic"),
            _ if self.pure.rules.hitzones => name,
            "neck" | "stomach" => StringName::from("chest"),
            "hand" => StringName::from("arm"),
            "foot" | "knee" => StringName::from("leg"),
            _ => name,
        };
        named(&round.zones, &name).unwrap_or(1.0)
    }

    /// One body hit, resolved and added to the shot; false when nobody owns the body.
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
        wear: Wear,
    ) -> bool {
        let mut hitbox = self.bodies.boxes[set][index].clone();
        let entity = held::<Object>(&hitbox, &k.owner).or_else(|| {
            hitbox
                .call(&k.resolve_owner, &[])
                .try_to::<Option<Obj>>()
                .ok()
                .flatten()
        });
        let Some(entity) = entity else {
            return false;
        };
        let victim = self
            .owners
            .get(entity.instance_id().to_i64())
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        if victim == 0 {
            return false;
        }
        let Some(mut damage) = self.new_damage(k) else {
            return false;
        };
        let amount = flight.amount * wear.strength;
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
        write(&mut damage, &k.hit_group, name.clone());
        write(&mut damage, &k.limb, read::<StringName>(&hitbox, &k.limb));
        write(&mut damage, &k.point, point);
        write(&mut damage, &k.direction, dir);
        write(&mut damage, &k.distance, distance);
        write(&mut damage, &k.weapon_id, flight.weapon.clone());
        write(&mut damage, &k.tick, flight.tick);
        let mut context: VarDictionary = read(&damage, &k.context);
        context.set(&StringName::from("hit_side"), &StringName::from(side));
        context.set("entity", &entity);
        if wear.passes > 0 {
            context.set("penetrated", wear.passes);
            context.set("wallbang", wear.walls > 0);
        }
        if wear.bounces > 0 {
            context.set("ricochet", wear.bounces);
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
        self.settle(k, &mut damage, &mut context, row, vec![("hitbox", factor)]);
        shot.get(&k.damages).call("append", &[damage.to_variant()]);
        true
    }

    /// `GSDamageResolver.resolve`, after the factors in `lines`.
    fn settle(
        &mut self,
        k: &Keys,
        damage: &mut Obj,
        context: &mut VarDictionary,
        mut row: Damage,
        mut lines: Vec<(&'static str, f64)>,
    ) {
        if self.own_resolver {
            self.put(k, damage, context, &row, &lines);
            self.resolver.call(&k.resolve, &[damage.to_variant()]);
            return;
        }
        if let (Some(immunity), Some(kind)) = (&self.immunity, self.pure.types.first())
            && is_immune(k, immunity, row.victim, kind.name.as_str())
        {
            row.refused = Some(Refused::Immune);
        }
        self.pure.before_adjust(&self.teams, &mut row);
        self.reasons(&row, &mut lines);
        self.put(k, damage, context, &row, &lines);
        if row.refused.is_some() {
            return;
        }
        if let Some(adjust) = &self.adjust {
            #[cfg(feature = "zombie")]
            let native = crate::zz_rules_box::adjust::dispatch(adjust, damage);
            #[cfg(not(feature = "zombie"))]
            let native = false;
            if !native {
                adjust.call(&[damage.to_variant()]);
            }
            row.amount = read(damage, &k.amount);
            row.critical = read(damage, &k.critical);
        }
        if read::<bool>(damage, &k.refused) {
            return;
        }
        let before = row.amount;
        self.pure.after_adjust(&mut row);
        let most = self.pure.rules.maximum;
        let clamp = if most > 0.0 && before > most {
            most / before
        } else {
            1.0
        };
        self.put(k, damage, context, &row, &[("clamp", clamp)]);
    }

    /// `_apply_splash`: everybody near where the shot landed, nearest first, whom no wall covers.
    fn splash(&mut self, k: &Keys, shot: &Obj, attacker: i64) {
        // A projectile has not landed yet: nothing to splash.
        let Some(centre) = read::<Array<Vector3>>(shot, &k.impacts).get(0) else {
            return;
        };
        let radius: f64 = read(shot, &k.splash_radius);
        let full: f64 = read(shot, &k.splash_damage);
        let scale: f64 = read(&self.config, &k.damage_scale);
        let kind = held::<Object>(shot, &k.splash_type).or_else(|| self.damage_type(k, shot));
        self.pure.types = kind.iter().map(|t| type_of(k, t)).collect();
        let weapon: StringName = read(shot, &k.weapon_id);
        let tick: i64 = read(shot, &k.tick);
        let mine = entry(&self.sets, attacker)
            .filter(|_| !read::<bool>(shot, &k.splash_hurts_owner))
            .map(|s| s.instance_id());
        if let Some(observer) = callable(&self.trace, &k.sphere_observer) {
            notify_blast(&observer, centre, radius);
        }
        let mut space = Space::new(k, &self.trace);
        let mut caught = Vec::new();
        for at in 0..self.bodies.nodes.len() {
            let bounds = &self.bodies.sets[at];
            let near = f64::from(vector(bounds.centre).distance_to(centre));
            if Some(self.bodies.nodes[at].instance_id()) == mine || near > bounds.radius + radius {
                continue;
            }
            let Some(closest) = self.bodies.nearest(k, at, centre, radius) else {
                continue;
            };
            let distance = f64::from(centre.distance_to(closest));
            let open = distance <= 0.0001
                || space
                    .ray(v3(centre), v3((closest - centre).normalized()), distance)
                    .is_none();
            if open {
                caught.push((distance, self.bodies.ids[at], closest));
            }
        }
        caught.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (distance, victim, closest) in caught {
            let amount = if distance >= radius {
                0.0
            } else {
                full * (1.0 - distance / radius) * scale
            };
            if victim == 0 || amount <= 0.0 {
                continue;
            }
            let Some(mut damage) = self.new_damage(k) else {
                return;
            };
            let dir = if closest == centre {
                Vector3::ZERO
            } else {
                (closest - centre).normalized()
            };
            let group = StringName::from("generic");
            write(&mut damage, &k.attacker, attacker);
            write(&mut damage, &k.victim, victim);
            write(&mut damage, &k.base_amount, amount);
            write(&mut damage, &k.kind, kind.clone());
            write(&mut damage, &k.hit_group, group.clone());
            write(&mut damage, &k.point, closest);
            write(&mut damage, &k.direction, dir);
            // The falloff is spent on the splash curve: a distance here would apply it twice.
            write(&mut damage, &k.distance, 0.0);
            write(&mut damage, &k.weapon_id, weapon.clone());
            write(&mut damage, &k.tick, tick);
            let mut context: VarDictionary = read(&damage, &k.context);
            let row = Damage {
                group: numbered(&group, &mut self.own_groups),
                point: vec(closest),
                direction: vec(dir),
                distance: 0.0,
                tick,
                weapon: Some(0),
                ..Damage::new(attacker, victim, amount, kind.is_some().then_some(0))
            };
            self.settle(k, &mut damage, &mut context, row, Vec::new());
            shot.get(&k.damages).call("append", &[damage.to_variant()]);
        }
    }

    /// The factors `before_adjust` multiplied by, in its order, for the damage's `scales` lines.
    fn reasons(&self, row: &Damage, out: &mut Vec<(&'static str, f64)>) {
        let (Some(kind), None) = (self.pure.types.first(), row.refused) else {
            return;
        };
        let rules = &self.pure.rules;
        if row.is_self_inflicted() {
            out.push(("self", kind.self_scale));
        } else if Resolver::are_team_mates(&self.teams, row.attacker, row.victim) {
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
                limb_hit(k, &mut self.manager, &damage);
            }
            if read(&damage, &k.lethal) {
                died = true;
                self.manager.emit_signal(
                    &k.entity_killed,
                    &[victim.to_variant(), damage.to_variant()],
                );
            }
            if let Some(back) = self.reflected(k, &damage, victim) {
                shot.get(&k.damages).call("append", &[back.to_variant()]);
            }
        }
        died
    }

    /// The damage an attacker takes back for hitting a team mate, not resolved again.
    fn reflected(&mut self, k: &Keys, damage: &Obj, victim: i64) -> Option<Obj> {
        if self.own_resolver {
            return self
                .resolver
                .call(&k.reflection, &[damage.to_variant()])
                .try_to::<Option<Obj>>()
                .ok()
                .flatten();
        }
        let share = self.pure.rules.friendly_reflect;
        let lost: f64 = read(damage, &k.health_lost);
        let attacker: i64 = read(damage, &k.attacker);
        if share <= 0.0
            || lost <= 0.0
            || attacker == victim
            || dictionary(damage, &k.context).contains_key("reflected_from")
            || !self.mates(k, attacker, victim)
        {
            return None;
        }
        let mut back = self.new_damage(k)?;
        write(&mut back, &k.attacker, victim);
        write(&mut back, &k.victim, attacker);
        write(&mut back, &k.amount, lost * share);
        write(&mut back, &k.base_amount, lost * share);
        write(&mut back, &k.kind, held::<Object>(damage, &k.kind));
        write(&mut back, &k.tick, read::<i64>(damage, &k.tick));
        write(
            &mut back,
            &k.weapon_id,
            read::<StringName>(damage, &k.weapon_id),
        );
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
    /// `None` for a round that stops at the first wall or body.
    round: Option<Round>,
}

fn refuse(k: &Keys, damage: &mut Obj, why: Refused, kind: &str, victim: i64) {
    write(damage, &k.refused, true);
    write(damage, &k.refusal, GString::from(&why.reason(kind, victim)));
    write(damage, &k.amount, 0.0);
}

/// Hits a breakable pane; whether the round goes on through it.
fn broken(k: &Keys, flight: &Flight, dir: Vector3, point: Vector3, met: &Met) -> bool {
    let Some(mut pane) = met.collider.try_to::<Option<Gd<Node>>>().ok().flatten() else {
        return false;
    };
    #[cfg(feature = "movers")]
    if let Some(broken) = crate::map_glass::bullet(&pane, flight.amount, point, flight.attacker) {
        return broken;
    }
    if !pane.has_method(&k.hurt) || !pane.has_method(&k.is_broken) {
        return false;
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
    !pane.is_instance_valid() || pane.call(&k.is_broken, &[]).booleanize()
}

/// `GSHealth.apply`, with its signals.
pub(super) fn hurt(k: &Keys, health: &mut Obj, damage: &mut Obj, victim: i64) {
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
    write(health, &k.last_fatal, damage.clone());
    health.emit_signal(&k.damaged, &told);
    health.emit_signal(&k.died, &told);
}

/// Every shot of a tick, in order, on the server.
pub(crate) fn resolve_all(manager: &Obj, shots: &VarArray) {
    if shots.is_empty() {
        return;
    }
    KEYS.with(|k| {
        let own = MANAGERS.own(manager) != 0;
        let mut desk = if own { None } else { Desk::open(k, manager) };
        for item in shots.iter_shared() {
            let Ok(mut shot) = item.try_to::<Obj>() else {
                continue;
            };
            if own {
                manager.clone().call(&k.resolve_shot, &[item]);
            } else if let Some(desk) = &mut desk {
                desk.shot(k, &mut shot, -1.0);
            }
        }
    });
}

impl Desk {
    /// A desk for judging one damage by `resolver`'s stock rules: no manager, bodies or trace behind it.
    fn bench(k: &Keys, resolver: &Obj) -> Option<Self> {
        let rules = rules_of(k, &held::<Object>(resolver, &k.rules)?);
        let (groups, own_groups) = groups_of(k, resolver);
        Some(Self {
            manager: resolver.clone(),
            config: resolver.clone(),
            trace: resolver.clone(),
            adjust: callable(resolver, &k.adjust),
            observer: None,
            teams: Teams(callable(resolver, &k.team_of), None),
            pure: Resolver {
                rules,
                groups,
                ..Resolver::default()
            },
            own_groups,
            sets: VarDictionary::new(),
            owners: VarDictionary::new(),
            bodies: Bodies::default(),
            script: None,
            own_resolver: false,
            immunity: held::<Object>(resolver, &k.immunity),
            resolver: resolver.clone(),
            stale: false,
        })
    }
}

/// `GSDamageResolver.resolve`'s stock rules on one damage. A class's own `is_critical` and `_same_team` are asked.
fn judge(k: &Keys, resolver: &Obj, damage: &mut Obj) {
    let Some(mut desk) = Desk::bench(k, resolver) else {
        return;
    };
    let Some(kind) = held::<Object>(damage, &k.kind) else {
        write(damage, &k.refused, true);
        write(damage, &k.refusal, GString::from("no damage type"));
        write(damage, &k.amount, 0.0);
        return;
    };
    let own = RESOLVERS.own(resolver);
    let own_critical = own & (1 << 1) != 0;
    let attacker: i64 = read(damage, &k.attacker);
    let victim: i64 = read(damage, &k.victim);
    if own & (1 << 4) != 0 {
        desk.teams.1 = Some(
            resolver
                .clone()
                .call(&k.same_team, &[attacker.to_variant(), victim.to_variant()])
                .booleanize(),
        );
    }
    if own_critical {
        desk.pure.rules.critical_headshots = false;
        desk.pure.rules.critical_chance = 0.0;
    }
    desk.pure.types = vec![type_of(k, &kind)];
    let weapon: StringName = read(damage, &k.weapon_id);
    desk.pure.weapons = vec![weapon.to_string()];
    let group: StringName = read(damage, &k.hit_group);
    let mut context: VarDictionary = read(damage, &k.context);
    let row = Damage {
        group: numbered(&group, &mut desk.own_groups),
        point: vec(read(damage, &k.point)),
        direction: vec(read(damage, &k.direction)),
        distance: read(damage, &k.distance),
        tick: read(damage, &k.tick),
        weapon: Some(0),
        ignores_teams: context.get("ignores_teams").is_some_and(|v| v.booleanize()),
        ..Damage::new(attacker, victim, read(damage, &k.amount), Some(0))
    };
    desk.settle(k, damage, &mut context, row, Vec::new());
    if own_critical
        && !read::<bool>(damage, &k.refused)
        && resolver
            .clone()
            .call(&k.is_critical, &[damage.to_variant()])
            .booleanize()
    {
        write(damage, &k.critical, true);
        let scaled = read::<f64>(damage, &k.amount) * desk.pure.rules.critical_scale;
        write(damage, &k.amount, scaled);
    }
}

/// The damage limb `limb` needs before it counts: its own entry, else `default`, else 0.
fn threshold(k: &Keys, manager: &Obj, limb: &StringName) -> f64 {
    let table = dictionary(manager, &k.limb_min_damage);
    table
        .get(limb.to_string())
        .or_else(|| table.get(&limb.clone()))
        .or_else(|| table.get("default"))
        .and_then(|v| {
            v.try_to::<f64>()
                .ok()
                .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
        })
        .unwrap_or(0.0)
}

/// Announces a hit on a tagged limb and passes it to whoever the game says has limbs.
pub(super) fn limb_hit(k: &Keys, manager: &mut Obj, damage: &Obj) {
    let limb: StringName = read(damage, &k.limb);
    let amount: f64 = read(damage, &k.amount);
    if limb.is_empty() || amount < threshold(k, manager, &limb) {
        return;
    }
    let context: VarDictionary = read(damage, &k.context);
    let Some(entity) = context
        .get("entity")
        .and_then(|v| v.try_to::<Option<Gd<Node>>>().ok().flatten())
        .filter(|e| e.is_instance_valid())
    else {
        return;
    };
    let point: Vector3 = read(damage, &k.point);
    let impulse = read::<Vector3>(damage, &k.direction) * amount as f32;
    let told = [
        limb.to_variant(),
        point.to_variant(),
        amount.to_variant(),
        impulse.to_variant(),
    ];
    let mut args = vec![entity.to_variant()];
    args.extend_from_slice(&told);
    manager.emit_signal(&k.limb_hit, &args);
    let Some(lookup) = callable(manager, &k.limb_target_fn) else {
        return;
    };
    let Some(mut target) = lookup
        .call(&[entity.to_variant()])
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
    else {
        return;
    };
    if target.has_method(&k.hit_limb) {
        target.call(&k.hit_limb, &told);
    } else if target.has_method(&k.hit) {
        target.call(&k.hit, &told[1..]);
    }
}

/// `GSCombatManager.apply_damage`: a damage no weapon dealt, resolved, applied and announced.
fn deal(k: &Keys, manager: &mut Obj, damage: &mut Obj) {
    let Some(mut resolver) = held::<Object>(manager, &k.resolver) else {
        return;
    };
    if held::<Object>(damage, &k.kind).is_none() {
        let types = dictionary(manager, &k.damage_types);
        let fallback = held::<Object>(manager, &k.config)
            .map(|c| read::<StringName>(&c, &k.default_damage_type))
            .unwrap_or_default();
        let kind = [StringName::default(), fallback].iter().find_map(|n| {
            types
                .get(&n.clone())?
                .try_to::<Option<Obj>>()
                .ok()
                .flatten()
        });
        write(damage, &k.kind, kind);
    }
    if RESOLVERS.own(&resolver) != 0 {
        resolver.call(&k.resolve, &[damage.to_variant()]);
    } else {
        judge(k, &resolver, damage);
    }
    if !read::<bool>(manager, &k.is_authority) || read::<bool>(damage, &k.refused) {
        return;
    }
    let victim: i64 = read(damage, &k.victim);
    let Some(mut health) = entry(&dictionary(manager, &k.healths), victim) else {
        write(damage, &k.refused, true);
        let why = format!("no health registered for victim {victim}");
        write(damage, &k.refusal, GString::from(&why));
        write(damage, &k.amount, 0.0);
        return;
    };
    if HEALTHS.own(&health) == 0 {
        hurt(k, &mut health, damage, victim);
    } else {
        health.call(&StringName::from("apply"), &[damage.to_variant()]);
    }
    if read(damage, &k.refused) {
        return;
    }
    manager.emit_signal(&k.damage_applied, &[damage.to_variant()]);
    if read(damage, &k.lethal) {
        manager.emit_signal(
            &k.entity_killed,
            &[victim.to_variant(), damage.to_variant()],
        );
    }
}

/// `GSCombatManager.explode`: everybody in reach whom no wall covers, nearest first. `out` is the script's array.
#[allow(clippy::too_many_arguments)]
fn blast(
    k: &Keys,
    manager: &mut Obj,
    centre: Vector3,
    radius: f64,
    full: f64,
    attacker: i64,
    kind: Option<Obj>,
    tick: i64,
    out: &mut Variant,
) {
    let Some(mut desk) = Desk::open(k, manager) else {
        return;
    };
    let kind = kind.or_else(|| {
        let types = dictionary(manager, &k.damage_types);
        let fallback: StringName = read(&desk.config, &k.default_damage_type);
        [StringName::default(), fallback].iter().find_map(|n| {
            types
                .get(&n.clone())?
                .try_to::<Option<Obj>>()
                .ok()
                .flatten()
        })
    });
    let scale: f64 = read(&desk.config, &k.damage_scale);
    write(&mut desk.trace, &k.exclude, VarArray::new());
    if let Some(observer) = callable(&desk.trace, &k.sphere_observer) {
        notify_blast(&observer, centre, radius);
    }
    let mut space = Space::new(k, &desk.trace);
    let mut caught = Vec::new();
    for at in 0..desk.bodies.nodes.len() {
        let bounds = &desk.bodies.sets[at];
        if f64::from(vector(bounds.centre).distance_to(centre)) > bounds.radius + radius {
            continue;
        }
        let Some(closest) = desk.bodies.nearest(k, at, centre, radius) else {
            continue;
        };
        let distance = f64::from(centre.distance_to(closest));
        let open = distance <= 0.0001
            || space
                .ray(v3(centre), v3((closest - centre).normalized()), distance)
                .is_none();
        if open {
            caught.push((distance, desk.bodies.ids[at], closest));
        }
    }
    space.close(k);
    caught.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (distance, victim, closest) in caught {
        let amount = full * (1.0 - (distance / radius.max(0.001)).clamp(0.0, 1.0));
        if victim == 0 || amount <= 0.0 {
            continue;
        }
        let Some(mut damage) = desk.new_damage(k) else {
            return;
        };
        let dir = if closest == centre {
            Vector3::ZERO
        } else {
            (closest - centre).normalized()
        };
        write(&mut damage, &k.attacker, attacker);
        write(&mut damage, &k.victim, victim);
        write(&mut damage, &k.amount, amount * scale);
        write(&mut damage, &k.base_amount, amount * scale);
        write(&mut damage, &k.kind, kind.clone());
        write(&mut damage, &k.hit_group, StringName::from("generic"));
        write(&mut damage, &k.point, closest);
        write(&mut damage, &k.direction, dir);
        write(&mut damage, &k.tick, tick);
        deal(k, manager, &mut damage);
        out.call("append", &[damage.to_variant()]);
    }
}

/// `GSCombatManager`'s shots, for its script to hand over.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimCombatShots {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimCombatShots {
    /// `resolve_shot`: traces a shot, applies its damage and fills in the outcome.
    /// A `view_tick` below 0 is the present.
    #[func]
    pub(crate) fn resolve(&self, manager: Obj, mut shot: Obj, view_tick: f64) {
        crate::calls::hit("GSSimCombatShots.resolve");
        KEYS.with(|k| {
            if let Some(mut desk) = Desk::open(k, &manager) {
                desk.shot(k, &mut shot, view_tick);
            }
        });
    }

    /// `GSDamageResolver.resolve` for a damage no shot carries.
    #[func]
    fn judge(&self, resolver: Obj, mut damage: Obj) {
        crate::calls::hit("GSSimCombatShots.judge");
        KEYS.with(|k| judge(k, &resolver, &mut damage));
    }

    /// `apply_damage`.
    #[func]
    pub(super) fn apply_damage(&self, mut manager: Obj, mut damage: Obj) {
        crate::calls::hit("GSSimCombatShots.apply_damage");
        KEYS.with(|k| deal(k, &mut manager, &mut damage));
    }

    /// `explode`; the damages are appended to `out`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn explode(
        &self,
        mut manager: Obj,
        centre: Vector3,
        radius: f64,
        damage_amount: f64,
        attacker: i64,
        kind: Option<Obj>,
        tick: i64,
        mut out: Variant,
    ) {
        crate::calls::hit("GSSimCombatShots.explode");
        KEYS.with(|k| {
            blast(
                k,
                &mut manager,
                centre,
                radius,
                damage_amount,
                attacker,
                kind,
                tick,
                &mut out,
            );
        });
    }

    /// `pass_through_sets`, appended to `out`.
    #[func]
    fn pass_through_sets(&self, manager: Obj, shot: Obj, out: Variant) {
        crate::calls::hit("GSSimCombatShots.pass_through_sets");
        KEYS.with(|k| {
            let Some(mut desk) = Desk::open(k, &manager) else {
                return;
            };
            let flight = desk.flight(k, &shot);
            let mut skip = vec![false; desk.bodies.nodes.len()];
            desk.pass_through(k, &shot, &flight, None, &mut skip);
            for (node, _) in desk.bodies.nodes.iter().zip(&skip).filter(|(_, s)| **s) {
                out.call("append", &[node.to_variant()]);
            }
        });
    }

    #[func]
    fn limb_threshold(&self, manager: Obj, limb: StringName) -> f64 {
        crate::calls::hit("GSSimCombatShots.limb_threshold");
        KEYS.with(|k| threshold(k, &manager, &limb))
    }

    /// Every shot of a tick, in order, against the present.
    #[func]
    fn resolve_all(&self, manager: Obj, shots: AnyArray) {
        crate::calls::hit("GSSimCombatShots.resolve_all");
        resolve_all(&manager, &any_dict::array(shots));
    }

    /// One pellet, for a tracer of the game's own that leaves this one to the stock walk. `pen` is already scaled;
    /// `excluded` holds the sets the pellet does not see.
    #[func]
    fn trace_pellet(
        &self,
        manager: Obj,
        shot: Obj,
        pellet: i64,
        kind: Option<Obj>,
        pen: Option<Obj>,
        excluded: AnyArray,
    ) {
        crate::calls::hit("GSSimCombatShots.trace_pellet");
        KEYS.with(|k| {
            let Some(mut desk) = Desk::open(k, &manager) else {
                return;
            };
            let Some(dir) = read::<Array<Vector3>>(&shot, &k.pellets).get(pellet as usize) else {
                return;
            };
            let mut flight = desk.flight(k, &shot);
            desk.pure.types = kind.iter().map(|t| type_of(k, t)).collect();
            flight.kind = kind;
            flight.round = pen.as_ref().and_then(|p| Round::open(k, &manager, p, 1.0));
            let hidden: Vec<InstanceId> = any_dict::array(excluded)
                .iter_shared()
                .filter_map(|v| Some(v.try_to::<Option<Obj>>().ok()??.instance_id()))
                .collect();
            let skip: Vec<bool> = desk
                .bodies
                .nodes
                .iter()
                .map(|n| hidden.contains(&n.instance_id()))
                .collect();
            let mut space = Space::new(k, &desk.trace);
            let end = desk.walk(k, &shot, &flight, pellet, dir, &mut space, &skip);
            read::<Array<Vector3>>(&shot, &k.impacts).push(end);
            space.close(k);
        });
    }
}

/// What a [`Caster`] ray met.
pub(crate) struct Cast {
    pub(crate) point: Vector3,
    pub(crate) normal: Vector3,
    /// The hitbox set, when it was a body and not the world.
    pub(crate) body: Option<Gd<Node3D>>,
}

/// `GSTrace.ray` over a manager's own trace and sets, for something that flies rather than a shot. The sets are read
/// once, so open one a tick.
pub(crate) struct Caster {
    space: Space,
    bodies: Bodies,
    observer: Option<Callable>,
}

impl Caster {
    pub(crate) fn open(manager: &Obj) -> Option<Self> {
        KEYS.with(|k| {
            let trace = held::<Object>(manager, &k.trace)?;
            Some(Self {
                space: Space::new(k, &trace),
                bodies: Bodies::gather(k, manager),
                observer: callable(&trace, &k.ray_observer),
            })
        })
    }

    /// The set registered for `entity`.
    pub(crate) fn body_of(&self, entity: i64) -> Option<InstanceId> {
        let at = self
            .bodies
            .ids
            .iter()
            .position(|&id| id == entity && id != 0)?;
        Some(self.bodies.nodes[at].instance_id())
    }

    /// `GSHitboxSet.contains_point`.
    pub(crate) fn contains(&mut self, body: InstanceId, point: Vector3) -> bool {
        let Some(at) = self
            .bodies
            .nodes
            .iter()
            .position(|n| n.instance_id() == body)
        else {
            return false;
        };
        if f64::from(vector(self.bodies.sets[at].centre).distance_to(point))
            > self.bodies.sets[at].radius
        {
            return false;
        }
        KEYS.with(|k| self.bodies.nearest(k, at, point, 0.0))
            .is_some()
    }

    /// The nearest thing along unit `dir` within `max`, seeing none of `hidden`.
    pub(crate) fn ray(
        &mut self,
        from: Vector3,
        dir: Vector3,
        max: f64,
        hidden: &[InstanceId],
    ) -> Option<Cast> {
        KEYS.with(|k| self.bodies.ready(k, v3(from), v3(dir), max));
        let skip: Vec<bool> = self
            .bodies
            .nodes
            .iter()
            .map(|n| hidden.contains(&n.instance_id()))
            .collect();
        let found = trace_ray(
            &mut self.space,
            &mut self.bodies.sets,
            &skip,
            v3(from),
            v3(dir),
            max,
        );
        if let Some(observer) = &self.observer {
            let reach = found.as_ref().map_or(max, Found::distance);
            notify_ray(observer, from, dir, reach);
        }
        Some(match found? {
            Found::World { hit, .. } => Cast {
                point: vector(hit.point),
                normal: vector(hit.normal),
                body: None,
            },
            Found::Body {
                set, point, normal, ..
            } => Cast {
                point: vector(point),
                normal: vector(normal),
                body: Some(self.bodies.nodes[set].clone()),
            },
        })
    }
}

#[cfg(feature = "trace")]
static FLAT: Stock = Stock::new("gs_trace_flat.gd", &["_world_ray"]);

#[cfg(feature = "trace")]
fn flat_stock(trace: &Obj) -> bool {
    FLAT.extends(trace) && FLAT.own(trace) == 0
}

#[cfg(feature = "trace")]
impl Space {
    fn flat_ray(&mut self, from: Vector3, dir: Vector3, max: f64) -> Option<WorldHit> {
        let floor = crate::game_frame::num(&self.trace, "floor_y");
        let ray = crate::flat_trace::prepare(&mut self.trace);
        let result = if let Some(ray) = ray {
            ray.bind()
                .world_ray(floor, [from.x, from.y, from.z], [dir.x, dir.y, dir.z], max)
        } else {
            gs_sim_trace::Bvh::new(&[]).world_ray(
                floor,
                [from.x, from.y, from.z],
                [dir.x, dir.y, dir.z],
                max,
            )
        };
        let (distance, normal, material) = match result {
            gs_sim_trace::Found::Miss => return None,
            gs_sim_trace::Found::Floor(t) => (t, Vector3::UP, StringName::default()),
            gs_sim_trace::Found::Box(i, t) => {
                let bounds = self
                    .trace
                    .get("boxes")
                    .try_to::<Array<Aabb>>()
                    .ok()?
                    .get(i)?;
                let point = from + dir * t as f32;
                let half = bounds.size * 0.5;
                let offset = point - (bounds.position + half);
                let scaled = [
                    offset.x / half.x.max(0.0001),
                    offset.y / half.y.max(0.0001),
                    offset.z / half.z.max(0.0001),
                ];
                let mut axis = 0;
                for j in 1..3 {
                    if scaled[j].abs() > scaled[axis].abs() {
                        axis = j;
                    }
                }
                let sign = if scaled[axis] == 0. {
                    0.
                } else {
                    scaled[axis].signum()
                };
                let normal = match axis {
                    0 => Vector3::new(sign, 0., 0.),
                    1 => Vector3::new(0., sign, 0.),
                    _ => Vector3::new(0., 0., sign),
                };
                let material = self
                    .trace
                    .get("box_materials")
                    .try_to::<Array<StringName>>()
                    .ok()
                    .and_then(|m| m.get(i))
                    .unwrap_or_default();
                (t, normal, material)
            }
        };
        self.met = Some(Met {
            collider: Variant::nil(),
            rid: None,
            shape: -1,
            material: Some(material),
        });
        Some(struck(distance, from + dir * distance as f32, normal))
    }
}

pub(crate) fn notify_ray(observer: &Callable, from: Vector3, dir: Vector3, reach: f64) {
    #[cfg(feature = "spawn")]
    if observer.method_name() == Some(StringName::from("ray"))
        && let Some(ears) = observer
            .object()
            .and_then(|o| o.try_cast::<crate::drop_shots::GSSimDropShots>().ok())
    {
        ears.bind().ray(from, dir, reach);
        return;
    }
    observer.call(vslice![from, dir, reach]);
}

pub(super) fn notify_blast(observer: &Callable, centre: Vector3, radius: f64) {
    #[cfg(feature = "spawn")]
    if observer.method_name() == Some(StringName::from("splash"))
        && let Some(ears) = observer
            .object()
            .and_then(|o| o.try_cast::<crate::drop_shots::GSSimDropShots>().ok())
    {
        ears.bind().splash(centre, radius);
        return;
    }
    observer.call(vslice![centre, radius]);
}

pub(crate) fn wall_probe(
    trace: &mut Obj,
    from: Vector3,
    dir: Vector3,
    reach: f64,
) -> VarDictionary {
    static RAY: Stock = Stock::new("gs_trace.gd", &["ray"]);
    if !RAY.extends(trace) || RAY.own(trace) != 0 {
        let mut out = VarDictionary::new();
        if let Ok(mut hit) = trace.call("ray", vslice![from, dir, reach]).try_to::<Obj>()
            && hit.call("ok", &[]).booleanize()
        {
            out.set("normal", &hit.get("normal"));
            out.set("distance", &hit.get("distance"));
        }
        return out;
    }
    KEYS.with(|k| {
        let mut space = Space::new(k, trace);
        let hit = space.ray(v3(from), v3(dir), reach);
        if let Some(ears) = callable(trace, &k.ray_observer) {
            notify_ray(&ears, from, dir, hit.as_ref().map_or(reach, |h| h.distance));
        }
        hit.map_or_else(
            VarDictionary::new,
            |h| vdict! {"normal" => vector(h.normal),"distance" => h.distance},
        )
    })
}

pub(crate) fn visible(trace: &mut Obj, from: Vector3, to: Vector3) -> bool {
    static SIGHT: Stock = Stock::new("gs_trace.gd", &["line_of_sight"]);
    #[cfg(feature = "trace")]
    let flat = {
        static FLAT_SIGHT: Stock = Stock::new("gs_trace_flat.gd", &["line_of_sight"]);
        flat_stock(trace) && FLAT_SIGHT.own(trace) == 0
    };
    #[cfg(not(feature = "trace"))]
    let flat = false;
    static GLASS: Stock = Stock::new("fc_glass_trace.gd", &["line_of_sight"]);
    let glass = GLASS.extends(trace) && GLASS.own(trace) == 0;
    if !flat && !glass && (!SIGHT.extends(trace) || SIGHT.own(trace) != 0) {
        return trace.call("line_of_sight", vslice![from, to]).booleanize();
    }
    clear_line(trace, from, to)
}

/// `GSTrace.line_of_sight` itself: a `_world_ray` of the trace's own is asked, a `line_of_sight` of its own is not.
pub(super) fn clear_line(trace: &Obj, from: Vector3, to: Vector3) -> bool {
    let offset = to - from;
    let len = offset.length();
    if len <= 0.0001 {
        return true;
    }
    KEYS.with(|k| {
        let mut space = Space::new(k, trace);
        if let Some(glass) = space.glass.take()
            && let Some((_, query)) = space.direct.as_mut()
        {
            let layer = glass
                .get("glass_mask")
                .try_to_relaxed::<u32>()
                .unwrap_or_default();
            query.set_collision_mask(space.mask & !layer);
        }
        space.ray(v3(from), v3(offset / len), len as f64).is_none()
    })
}
