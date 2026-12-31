//! `GSSimDropClock`: gs-weapon's `GSWeaponDrops.tick` walk. It holds every lying weapon's body and times, ages and
//! settles them, casts the floor ray of the ones that move, and hands back only the ones the script must act on.
//! The script pushes each write (woken, rested, placed); bodies, signals and the landing sweeps stay with it.

use crate::drop_ground::Tests;
use godot::builtin::AnyDictionary;
use godot::classes::{
    AnimatableBody3D, CharacterBody3D, CollisionObject3D, PhysicsDirectSpaceState3D,
    PhysicsRayQueryParameters3D, RigidBody3D,
};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_weapon::drop_clock::{Act, Row, Rules};
use gs_sim_weapon::reach;

/// How far under its drop point a weapon has fallen out of the world (`RESCUE_DEPTH`).
const RESCUE_DEPTH: f64 = 40.0;
/// Walls and moving bodies the floor ray passes before it gives up.
const FLOOR_PASSES: usize = 6;

crate::names::names!(Keys { columns = "_f", controller, position, state });

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Where a player's `controller.state` stands: a [GSFpsState]'s own columns, or any other state's `position`.
fn feet_of(k: &Keys, player: &Variant) -> Option<Vector3> {
    let player = player.try_to::<Option<Gd<Object>>>().ok().flatten()?;
    let controller = crate::names::held::<Object>(&player, &k.controller)?;
    let state = crate::names::held::<Object>(&controller, &k.state)?;
    match state.get(&k.columns).try_to::<PackedFloat64Array>() {
        Ok(f) if f.len() >= 3 => Some(Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32)),
        _ => state.get(&k.position).try_to::<Vector3>().ok(),
    }
}

struct Drop {
    id: i64,
    body: Gd<RigidBody3D>,
    half: Vector3,
    thin: f64,
    origin: Vector3,
    last: Vector3,
    /// No floor under it: its support is not asked for until it is woken.
    floorless: bool,
    row: Row,
}

/// The first floor a ray passes down through, as the script's `_floor_hit`.
struct FloorRay {
    query: Gd<PhysicsRayQueryParameters3D>,
    skip: Array<Rid>,
    position: Variant,
    normal: Variant,
    collider: Variant,
    rid: Variant,
}

impl FloorRay {
    fn new() -> Self {
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        query.set_hit_back_faces(true);
        Self {
            query,
            skip: Array::new(),
            position: "position".to_variant(),
            normal: "normal".to_variant(),
            collider: "collider".to_variant(),
            rid: "rid".to_variant(),
        }
    }

    fn cast(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        from: Vector3,
        to: Vector3,
        mask: u32,
    ) -> Option<(Vector3, Vector3)> {
        self.query.set_from(from);
        self.query.set_to(to);
        self.query.set_collision_mask(mask);
        if !self.skip.is_empty() {
            self.skip.clear();
            self.query.set_exclude(&self.skip);
        }
        let dir = (to - from).normalized_or_zero();
        for _ in 0..FLOOR_PASSES {
            let hit = space.intersect_ray(&self.query);
            if hit.is_empty() {
                return None;
            }
            let at: Vector3 = hit.get(&self.position)?.to();
            let mut n: Vector3 = hit.get(&self.normal)?.to();
            if n.dot(dir) > 0.0 {
                n = -n;
            }
            if hit.get(&self.collider).is_some_and(|c| moves(&c)) {
                self.skip.push(hit.get(&self.rid)?.to::<Rid>());
                self.query.set_exclude(&self.skip);
                continue;
            }
            if f64::from(n.y) < 0.3 {
                let next = at + dir * 0.002;
                self.query.set_from(next);
                if (to - next).dot(dir) <= 0.0 {
                    return None;
                }
                continue;
            }
            return Some((at, n));
        }
        None
    }
}

fn moves(collider: &Variant) -> bool {
    let Ok(body) = collider.try_to::<Gd<CollisionObject3D>>() else {
        return false;
    };
    body.clone().try_cast::<RigidBody3D>().is_ok()
        || body.clone().try_cast::<CharacterBody3D>().is_ok()
        || body.try_cast::<AnimatableBody3D>().is_ok()
}

/// Half the box measured along `n` in the pose `b` (`_support`).
pub(crate) fn support(b: Basis, half: Vector3, n: Vector3) -> f64 {
    let along =
        |axis: Vector3, h: f32| f64::from(axis.normalized_or_zero().dot(n)).abs() * f64::from(h);
    along(b.col_a(), half.x) + along(b.col_b(), half.y) + along(b.col_c(), half.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDropClock {
    /// In the order added, as the script's dictionary.
    drops: Vec<Drop>,
    #[init(val = FloorRay::new())]
    floor: FloorRay,
    points: Vec<Vec3>,
    #[init(val = -1)]
    points_rev: i64,
    /// The motion queries for this set of drops; none after a drop came or went.
    tests: Option<Tests>,
}

impl GSSimDropClock {
    pub(crate) fn floor_at(
        &mut self,
        body: &Gd<RigidBody3D>,
        from: Vector3,
        to: Vector3,
        mask: i64,
    ) -> Option<(Vector3, Vector3)> {
        let mut space = body.get_world_3d()?.get_direct_space_state()?;
        self.floor.cast(&mut space, from, to, mask as u32)
    }

    pub(crate) fn tests(&mut self) -> &mut Tests {
        let drops = &self.drops;
        self.tests.get_or_insert_with(|| {
            let mut skip = Array::new();
            for d in drops.iter().filter(|d| d.body.is_instance_valid()) {
                skip.push(d.body.get_rid());
            }
            Tests::new(&skip)
        })
    }

    /// The resting drops whose support is worth asking for, with the queries to ask it.
    pub(crate) fn resting(&mut self) -> (Vec<(i64, Gd<RigidBody3D>)>, &mut Tests) {
        let drops = self
            .drops
            .iter()
            .filter(|d| {
                d.row.rest && d.row.ground_in < 0 && !d.floorless && d.body.is_instance_valid()
            })
            .map(|d| (d.id, d.body.clone()))
            .collect();
        (drops, self.tests())
    }

    pub(crate) fn mark_floorless(&mut self, id: i64) {
        if let Some(d) = self.find(id) {
            d.floorless = true;
        }
    }

    fn find(&mut self, id: i64) -> Option<&mut Drop> {
        self.drops.iter_mut().find(|d| d.id == id)
    }

    /// Whether a moving drop needs the script's `_rescue`; keeps the last place above a floor otherwise.
    fn fell(d: &mut Drop, floor: &mut FloorRay, mask: u32) -> bool {
        let at = d.body.get_global_transform();
        let pos = at.origin;
        if f64::from(pos.y) < f64::from(d.origin.y) - RESCUE_DEPTH {
            return true;
        }
        if f64::from(pos.distance_squared_to(d.last)) < 0.000001 || !d.body.is_inside_tree() {
            return false;
        }
        let space = d
            .body
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state());
        let Some(mut space) = space else {
            return false;
        };
        match floor.cast(&mut space, d.last, pos, mask) {
            None => {
                d.last = pos;
                false
            }
            Some((floor_at, n)) => {
                f64::from((floor_at - pos).dot(n)) > support(at.basis, d.half, n) + 0.02
            }
        }
    }
}

#[godot_api]
impl GSSimDropClock {
    #[constant]
    const API: i64 = 1;

    /// Drop [param id] is [param body], a box of [param size] with [param half] sizes, moving from where it is now.
    /// [param times] is [method times_of]'s row.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add(
        &mut self,
        id: i64,
        body: Gd<RigidBody3D>,
        size: Vector3,
        half: Vector3,
        origin: Vector3,
        last: Vector3,
        times: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimDropClock.add");
        let t = times.as_slice();
        if t.len() < 8 {
            godot_error!("GSSimDropClock.add: 8 times wanted, got {}", t.len());
            return;
        }
        let drop = Drop {
            id,
            body,
            half,
            thin: f64::from(size.x)
                .min(f64::from(size.y))
                .min(f64::from(size.z)),
            origin,
            last,
            floorless: false,
            row: Row {
                age: t[0],
                life: t[1],
                delay: t[2],
                still: t[3],
                moving: t[4],
                touched: t[5],
                rest: t[6] != 0.0,
                ground_in: t[7] as i64,
            },
        };
        self.tests = None;
        match self.find(id) {
            Some(old) => *old = drop,
            None => self.drops.push(drop),
        }
    }

    #[func]
    pub(crate) fn remove(&mut self, id: i64) {
        crate::calls::hit("GSSimDropClock.remove");
        self.drops.retain(|d| d.id != id);
        self.tests = None;
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimDropClock.reset");
        self.drops.clear();
        self.tests = None;
        self.points_rev = -1;
    }

    /// One physics frame. Returns [id, what] pairs in the order added: 1 rescue, 2 settle, 3 ground, 4 land, 5 lost.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tick(
        &mut self,
        delta: f64,
        clock: f64,
        sleep_time: f64,
        settle_max: f64,
        rescue: bool,
        authority: bool,
        mask: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimDropClock.tick");
        let rules = Rules {
            sleep_time,
            settle_max,
        };
        let mut out = PackedInt64Array::new();
        let floor = &mut self.floor;
        for d in &mut self.drops {
            d.row.age_by(delta);
            if !d.body.is_instance_valid() {
                continue;
            }
            let act = if d.row.rest {
                if !authority {
                    continue;
                }
                d.row.lie(f64::from(d.body.get_global_position().y))
            } else {
                let speed = f64::from(d.body.get_linear_velocity().length());
                if !d.body.is_using_continuous_collision_detection() && speed * delta > d.thin * 0.5
                {
                    d.body.set_use_continuous_collision_detection(true);
                }
                if rescue && Self::fell(d, floor, mask as u32) {
                    Some(Act::Rescue)
                } else if authority {
                    let spin = f64::from(d.body.get_angular_velocity().length());
                    d.row.settle(delta, clock, speed, spin, rules)
                } else {
                    None
                }
            };
            if let Some(act) = act {
                out.push(d.id);
                out.push(act as i64);
            }
        }
        out
    }

    /// Drops that are moving right now.
    #[func]
    pub(crate) fn active(&self) -> i64 {
        crate::calls::hit("GSSimDropClock.active");
        self.drops.iter().filter(|d| !d.row.rest).count() as i64
    }

    /// The drops past their lifetime, in the order added.
    #[func]
    pub(crate) fn expired(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimDropClock.expired");
        self.drops
            .iter()
            .filter(|d| d.row.expired())
            .map(|d| d.id)
            .collect()
    }

    /// Seconds until drop [param id] may be taken.
    #[func]
    fn delay_of(&mut self, id: i64) -> f64 {
        crate::calls::hit("GSSimDropClock.delay_of");
        self.find(id).map_or(0.0, |d| d.row.delay)
    }

    /// Age, life, delay, still, moving, touched, rest (0 or 1) and the ticks until it is grounded (-1 for none);
    /// empty for an unknown drop.
    #[func]
    pub(crate) fn times_of(&mut self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimDropClock.times_of");
        let Some(d) = self.find(id) else {
            return PackedFloat64Array::new();
        };
        let r = &d.row;
        PackedFloat64Array::from([
            r.age,
            r.life,
            r.delay,
            r.still,
            r.moving,
            r.touched,
            f64::from(u8::from(r.rest)),
            r.ground_in as f64,
        ])
    }

    /// Where drop [param id] last was above every floor.
    #[func]
    pub(crate) fn last_of(&mut self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimDropClock.last_of");
        self.find(id).map_or(Vector3::ZERO, |d| d.last)
    }

    /// It was woken at [param at]: it moves, and every wait starts over.
    #[func]
    pub(crate) fn woken(&mut self, id: i64, clock: f64, at: Vector3) {
        crate::calls::hit("GSSimDropClock.woken");
        if let Some(d) = self.find(id) {
            d.row.touched = clock;
            d.row.rest = false;
            d.floorless = false;
            d.row.ground_in = -1;
            d.row.still = 0.0;
            d.row.moving = 0.0;
            d.origin = at;
            d.last = at;
        }
    }

    /// The authority pushed a mirror from [param at]: it moves, its waits run on.
    #[func]
    pub(crate) fn pushed(&mut self, id: i64, at: Vector3) {
        crate::calls::hit("GSSimDropClock.pushed");
        if let Some(d) = self.find(id) {
            d.row.rest = false;
            d.origin = at;
            d.last = at;
        }
    }

    /// It was put at [param at], still.
    #[func]
    pub(crate) fn placed(&mut self, id: i64, at: Vector3) {
        crate::calls::hit("GSSimDropClock.placed");
        if let Some(d) = self.find(id) {
            d.last = at;
            d.row.still = 0.0;
            d.row.moving = 0.0;
        }
    }

    #[func]
    pub(crate) fn rested(&mut self, id: i64) {
        crate::calls::hit("GSSimDropClock.rested");
        if let Some(d) = self.find(id) {
            d.row.rest = true;
        }
    }

    /// It is swept onto the floor in [param ticks] ticks.
    #[func]
    pub(crate) fn ground_in(&mut self, id: i64, ticks: i64) {
        crate::calls::hit("GSSimDropClock.ground_in");
        if let Some(d) = self.find(id) {
            d.row.ground_in = ticks;
        }
    }

    /// It was nudged: it has to lie still from the start again.
    #[func]
    pub(crate) fn nudged(&mut self, id: i64) {
        crate::calls::hit("GSSimDropClock.nudged");
        if let Some(d) = self.find(id) {
            d.row.still = 0.0;
        }
    }

    #[func]
    pub(crate) fn touched(&mut self, id: i64, clock: f64) {
        crate::calls::hit("GSSimDropClock.touched");
        if let Some(d) = self.find(id) {
            d.row.touched = clock;
        }
    }

    /// The drops within [param radius] of [param at] that may be taken now, best first for a taker who looks along
    /// [param direction]: near ones, and of two as near the one ahead. Equal ones keep the order they were added in.
    #[func]
    pub(crate) fn nearest(&self, at: Vector3, direction: Vector3, radius: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimDropClock.nearest");
        let v3 = |v: Vector3| Vec3::new(v.x, v.y, v.z);
        let (at, dir) = (v3(at), v3(direction).normalized());
        let mut found: Vec<(f64, i64)> = self
            .drops
            .iter()
            .filter(|d| d.row.delay <= 0.0 && d.body.is_instance_valid())
            .filter_map(|d| {
                reach::score(v3(d.body.get_global_position()), at, dir, radius).map(|s| (s, d.id))
            })
            .collect();
        reach::rank(&mut found);
        found.iter().map(|f| f.1).collect()
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimDropClock.count");
        self.drops.len() as i64
    }

    /// Where each drop in [param ids] lies, in order. Empty when one of them is not here. Reads the global transform, as
    /// a worker thread may, never the global position.
    #[func]
    pub(crate) fn positions_of(&self, ids: PackedInt64Array) -> PackedVector3Array {
        crate::calls::hit("GSSimDropClock.positions_of");
        let ids = ids.as_slice();
        // A reader asks in the order the drops were added, so the search goes on from the last one found.
        let mut at = 0;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let (before, after) = self.drops.split_at(at.min(self.drops.len()));
            let step = after.iter().chain(before).position(|d| d.id == *id);
            let Some(step) = step else {
                return PackedVector3Array::new();
            };
            let found = (at + step) % self.drops.len();
            let body = &self.drops[found].body;
            if !body.is_instance_valid() {
                return PackedVector3Array::new();
            }
            out.push(body.get_global_transform().origin);
            at = found + 1;
        }
        PackedVector3Array::from(out)
    }

    /// Whether any drop lies within [param radius] of [param at]. The places are read once per [param revision].
    #[func]
    pub(crate) fn any_within(&mut self, at: Vector3, radius: f64, revision: i64) -> bool {
        crate::calls::hit("GSSimDropClock.any_within");
        self.refresh_points(revision);
        let at = Vec3 {
            x: at.x,
            y: at.y,
            z: at.z,
        };
        reach::any_within(&self.points, at, radius)
    }

    /// The keys of [param players] (key to a player with a `controller.state.position`) that have a drop within
    /// [param radius] of a point [param lift] over their feet. One call a tick for the whole table.
    #[func]
    pub(crate) fn players_within(
        &mut self,
        players: AnyDictionary,
        lift: f64,
        radius: f64,
        revision: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimDropClock.players_within");
        self.refresh_points(revision);
        let mut out = VarArray::new();
        if self.points.is_empty() {
            return out;
        }
        for (key, player) in players.iter_shared() {
            let Some(p) = KEYS.with(|k| feet_of(k, &player)) else {
                continue;
            };
            let at = Vec3 {
                x: p.x,
                y: p.y + lift as f32,
                z: p.z,
            };
            if reach::any_within(&self.points, at, radius) {
                out.push(&key);
            }
        }
        out
    }
}

impl GSSimDropClock {
    /// Reads every drop's place again when [param revision] says something moved.
    fn refresh_points(&mut self, revision: i64) {
        if revision != self.points_rev || self.points.len() != self.drops.len() {
            self.points_rev = revision;
            self.points.clear();
            for d in &self.drops {
                if d.body.is_instance_valid() {
                    let p = d.body.get_global_position();
                    self.points.push(Vec3 {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                    });
                }
            }
        }
    }
}
