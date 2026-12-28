//! `GSCombatManager.resolve_shot` for a batch of shots: validated, traced against the world and the registered hitbox
//! sets, resolved, applied to the victims' health and announced, without a script call per shot.
//!
//! What still reaches script: a class that overrides one of the hooks named in the [`Stock`] tables below (its whole
//! shot goes to `resolve_shot`), the game's `adjust`, `team_of` and `ray_observer` callables, a breakable pane, and the
//! manager's own signals. A shot this file does not cover (splash, penetration, pass-through team mates, reflection,
//! random criticals) goes to `resolve_shot` too.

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
    Found, HitSet, Hitbox, Shape, V3, WorldHit, WorldTrace, Xform, hits_bounds, trace_ray,
};

use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::sever::group_of;
use crate::stock::Stock;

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
    ],
);
static TRACES: Stock = Stock::new("gs_trace_physics.gd", &["ray", "_world_ray", "_is_excluded"]);
static TRACERS: Stock = Stock::new(
    "gs_pellet_tracer.gd",
    &["trace_pellet", "begin_shot", "sets_near"],
);
static RESOLVERS: Stock = Stock::new(
    "gs_damage_resolver.gd",
    &["resolve", "is_critical", "reflection", "are_team_mates", "_same_team"],
);
static HEALTHS: Stock = Stock::new("gs_health.gd", &["apply"]);
static LIMITERS: Stock = Stock::new("gs_rate_limiter.gd", &["allow"]);
static SETS: Stock = Stock::new(
    "gs_hitbox_set.gd",
    &["intersect_ray", "may_be_hit", "bounds_centre"],
);
static BOXES: Stock = Stock::new("gs_hitbox.gd", &["intersect_ray", "effective_group"]);

const DAMAGE: &str = "res://addons/gs_combat/core/gs_damage.gd";
/// How far past a broken pane the round starts again.
const PANE_STEP: f32 = 0.01;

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
    /// A set or box of a class with its own ray.
    own_sets: bool,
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

    /// Reads the boxes of every set on a pellet's line; false when one of them has a ray of its own.
    fn ready(&mut self, k: &Keys, from: V3, dir: V3, max: f64) -> bool {
        for at in 0..self.sets.len() {
            // `hits_bounds` is geometry only; `enabled` is read with the boxes.
            if !self.sets[at].pending || !hits_bounds(&self.sets[at], from, dir, max) {
                continue;
            }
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
        }
        true
    }
}

/// `GSTracePhysics._world_ray`, keeping what the last ray met.
struct Space {
    space: Gd<PhysicsDirectSpaceState3D>,
    query: Gd<PhysicsRayQueryParameters3D>,
    skip: Array<Rid>,
    met: Option<(Variant, Rid)>,
}

impl Space {
    fn new(k: &Keys, trace: &Obj) -> Option<Self> {
        let world = held::<World3D>(trace, &k.world)?;
        let space = world.clone().get_direct_space_state()?;
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        let skip: Array<Rid> = read(trace, &k.exclude_rids);
        let skip = skip.duplicate_shallow();
        query.set_collision_mask(read::<u32>(trace, &k.collision_mask));
        query.set_collide_with_areas(false);
        query.set_collide_with_bodies(true);
        query.set_hit_from_inside(false);
        query.set_exclude(&skip);
        Some(Self {
            space,
            query,
            skip,
            met: None,
        })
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
        self.met = Some((hit.get("collider")?, hit.get("rid")?.to()));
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
    teams: Teams,
    pure: Resolver,
    own_groups: Vec<StringName>,
    sets: VarDictionary,
    owners: VarDictionary,
    bodies: Bodies,
    script: Option<Gd<GDScript>>,
}

impl Desk {
    /// `None` when a class in the chain has a rule of its own, or a setting asks for what is not ported.
    fn open(k: &Keys, manager: &Obj) -> Option<Self> {
        let config = held::<Object>(manager, &k.config)?;
        let trace = held::<Object>(manager, &k.trace)?;
        let resolver = held::<Object>(manager, &k.resolver)?;
        let rules = rules_of(k, &held::<Object>(&resolver, &k.rules)?);
        let limiter = held::<Object>(manager, &k.limiter)?;
        let teams = callable(&resolver, &k.team_of);
        let mates_pass = callable(manager, &k.pass_through_fn).is_some()
            || (teams.is_some()
                && (rules.pass_through_team_mate_at_muzzle || rules.pass_through_team_mates));
        if MANAGERS.own(manager) != 0
            || TRACES.own(&trace) != 0
            || RESOLVERS.own(&resolver) != 0
            || LIMITERS.own(&limiter) != 0
            || held::<Object>(manager, &k.tracer).is_some_and(|t| TRACERS.own(&t) != 0)
            || held::<Object>(&resolver, &k.immunity).is_some()
            || mates_pass
            || rules.friendly_reflect > 0.0
            || rules.critical_chance > 0.0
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
        let pierces = read(&self.manager, &k.penetration_enabled)
            && held::<Object>(shot, &k.penetration).is_some();
        if pellets.is_empty()
            || pierces
            || read(shot, &k.deferred)
            || read::<f64>(shot, &k.splash_radius) > 0.0
        {
            return false;
        }
        if self.bodies.revision != read::<i64>(&self.manager, &k.sets_revision) {
            self.regather(k);
        }
        if self.bodies.own_sets {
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
        for dir in pellets.iter_shared() {
            if !self.bodies.ready(k, v3(origin), v3(dir), max) {
                return false;
            }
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
        let skip: Vec<bool> = self
            .bodies
            .nodes
            .iter()
            .map(|n| Some(n.instance_id()) == mine)
            .collect();
        let flight = Flight {
            attacker,
            max,
            origin,
            amount: read::<f64>(shot, &k.damage) * read::<f64>(&self.config, &k.damage_scale),
            weapon: read(shot, &k.weapon_id),
            tick: read(shot, &k.tick),
            kind,
        };
        let mut impacts: Array<Vector3> = read(shot, &k.impacts);
        for dir in pellets.iter_shared() {
            let end = self.walk(k, shot, &flight, dir, &mut space, &skip);
            impacts.push(end);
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

    /// One pellet from the muzzle to where it stops, through the panes it breaks.
    fn walk(
        &mut self,
        k: &Keys,
        shot: &Obj,
        flight: &Flight,
        dir: Vector3,
        space: &mut Space,
        skip: &[bool],
    ) -> Vector3 {
        let mut from = flight.origin;
        let mut walked = 0.0;
        loop {
            let left = flight.max - walked;
            if left <= 0.0 {
                return from;
            }
            let found = trace_ray(space, &mut self.bodies.sets, skip, v3(from), v3(dir), left);
            if let Some(observer) = &self.observer {
                let reach = found.as_ref().map_or(left, Found::distance);
                observer.call(&[from.to_variant(), dir.to_variant(), reach.to_variant()]);
            }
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
                    self.strike(k, shot, flight, dir, (set, index), point, distance + walked);
                    return point;
                }
                Some(Found::World { hit, .. }) => {
                    let point = vector(hit.point);
                    let Some(rid) = space
                        .met
                        .take()
                        .and_then(|met| broken(k, flight, dir, point, met))
                    else {
                        return point;
                    };
                    space.pass(rid);
                    walked += hit.distance;
                    from = point + dir * PANE_STEP;
                }
            }
        }
    }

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
    ) {
        let mut hitbox = self.bodies.boxes[set][index].clone();
        let entity = held::<Object>(&hitbox, &k.owner).or_else(|| {
            hitbox
                .call(&k.resolve_owner, &[])
                .try_to::<Option<Obj>>()
                .ok()
                .flatten()
        });
        let Some(entity) = entity else { return };
        let victim = self
            .owners
            .get(entity.instance_id().to_i64())
            .and_then(|v| v.try_to::<i64>().ok())
            .unwrap_or(0);
        if victim == 0 {
            return;
        }
        let Some(mut damage) = self.new_damage(k) else {
            return;
        };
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
        write(&mut damage, &k.base_amount, flight.amount);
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

        let mut row = Damage {
            group: numbered(&name, &mut self.own_groups),
            point: vec(point),
            direction: vec(dir),
            distance,
            tick: flight.tick,
            ..Damage::new(
                flight.attacker,
                victim,
                flight.amount,
                flight.kind.is_some().then_some(0),
            )
        };
        let factor = self.bodies.sets[set].boxes[index].damage_scale;
        row.scale_by(factor);
        let mut lines = vec![("hitbox", factor)];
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
        }
        died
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
    (collider, rid): (Variant, Rid),
) -> Option<Rid> {
    let mut pane = collider.try_to::<Option<Gd<Node>>>().ok().flatten()?;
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
