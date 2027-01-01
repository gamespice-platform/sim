//! `GSSimBullets`: gs-weapon's bullets in the air and their whole tick (`GSWeaponBullets.step`) in one call. The rows live
//! here. A bullet clear of every body and wall flies with no script at all; one near something asks the game's cast at
//! each sub-step, under the game's rewind when it was fired with lag. The node hears `hit`,
//! `expired`, `tracer` and `rewinding`; any handler may add or drop bullets.

use crate::bullet_flight::{spheres, v3, vector};
use crate::drop_rays::GSSimDropRays;
use crate::roster_tick::field;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D, Script, World3D};
use godot::prelude::*;
use gs_sim_weapon::bullet::{V3, distance, length};
use gs_sim_weapon::bullet_flight::{Bounds, Bullet, SLOWEST, Tuning, falloff, fly, step};
use std::rc::Rc;

type Obj = Gd<Object>;

/// The methods of a `GSTracePhysics` that decide what a ray meets: a class that overrides one has every bullet cast by the
/// game, except that `_world_ray` may differ when the class has `batch_mask() -> int`, every layer its world ray ever tests.
static TRACE: Stock = Stock::new("gs_trace_physics.gd", &["ray", "_world_ray"]);
/// Fatal Contact's trace: its mask also holds the jail glass, and what its observer acts on is the lying weapons.
static GLASS: Stock = Stock::new("fc_glass_trace.gd", &["batch_mask", "watched_bounds"]);
static DROPS: Stock = Stock::new("gs_weapon_drops_push.gd", &["bounds"]);

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        #[allow(non_snake_case)] // One is a class name.
        struct Names { $($n: StringName),* }
        impl Default for Names {
            fn default() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    // The node, its signals and what it hands out.
    cast_fn, rewind_fn, restore_fn, rewound_bounds_fn, hit, expired, tracer, rewinding, _fly_tick, _remove,
    // The `GSWeaponBulletWorld`, its combat manager's trace.
    combat, trace, _world, collision_mask, exclude_rids, ray_observer, batch_mask, watched_bounds,
    glass, glass_mask, drops, drops_observer, bounds, _rays, is_authority, rules, shootable,
    // A tuning, a cast's answer, the hitbox sets.
    bullet_gravity, drag, max_range, falloff_start, falloff_min, position, bounds_offset, bounds_radius, bounds_centre, GSHitboxSet,
}

fn relaxed(value: &Variant) -> i64 {
    value.try_to_relaxed::<i64>().unwrap_or(0)
}

/// What a glass trace's `ray_observer` acts on: `[centres, radii]` of the lying weapons a shot can push. Empty for an
/// observer that is not the trace's own.
fn lying(trace: &Obj, k: &Names) -> VarArray {
    let Ok(mut drops) = trace.get(&k.drops).try_to::<Obj>() else {
        return VarArray::new();
    };
    if trace.get(&k.ray_observer) != trace.get(&k.drops_observer) {
        return VarArray::new();
    }
    if !DROPS.extends(&drops) || DROPS.own(&drops) != 0 {
        return drops
            .call(&k.bounds, &[])
            .try_to::<VarArray>()
            .unwrap_or_default();
    }
    let on = drops.get(&k.is_authority).booleanize()
        && drops
            .get(&k.rules)
            .try_to::<Obj>()
            .is_ok_and(|rules| rules.get(&k.shootable).booleanize());
    match drops.get(&k._rays).try_to::<Gd<GSSimDropRays>>() {
        Ok(rays) if on => rays.bind().bounds(),
        _ => varray![&PackedVector3Array::new(), &PackedFloat64Array::new()],
    }
}

struct Row {
    id: i32,
    owner: i64,
    lag: f32,
    bullet: Bullet,
    /// Its row in `tunings`.
    kind: usize,
    tracer: bool,
    /// The tick that flew it last; one fired during a tick waits for the next.
    flown_in: u64,
}

/// What one tick flies by: the clock, the air and the game's callables.
#[derive(Clone)]
struct Tick {
    now: f64,
    subs: i64,
    dt: f64,
    air: V3,
    cast: Callable,
    rewind: Callable,
    restore: Callable,
    rewinds: bool,
}

/// A tracer bullet's way this tick.
struct Trace {
    id: i32,
    from: V3,
    to: V3,
}

/// A run of clear bullets: the tracers among them, and the bullet that stopped it.
struct Run {
    traces: Vec<Trace>,
    stopped: Option<i32>,
}

/// Every bullet in flight.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBullets {
    k: Rc<Names>,
    rows: Vec<Row>,
    /// The tunings in flight and what they read this tick; emptied when a bullet is fired into empty air.
    tunings: Vec<(Obj, Tuning)>,
    #[init(val = 1)]
    next_id: i32,
    most_lag: f32,
    ticks: u64,
    clear: i64,
    tick: Option<Tick>,
    bodies: Vec<Bounds>,
    /// How many of `bodies` stand as they are now; the rest are where a rewind may put one.
    present: usize,
    swept: bool,
    world: Option<Gd<World3D>>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

fn read_tuning(b: &Obj, k: &Names) -> Tuning {
    Tuning {
        gravity: field(b, &k.bullet_gravity).unwrap_or(0.0),
        drag: field(b, &k.drag).unwrap_or(0.0),
        max_range: field(b, &k.max_range).unwrap_or(0.0),
    }
}

fn callable(node: &Obj, name: &StringName) -> Callable {
    field(node, name).unwrap_or_else(Callable::invalid)
}

/// `GSHitboxSet.bounds_centre()` and `bounds_radius`; a class of the game's own answers for its centre itself.
fn bounds_of(set: &Variant, k: &Names) -> Option<Bounds> {
    let node = set.try_to::<Gd<Node3D>>().ok()?;
    let object = node.clone().upcast::<Object>();
    let stock = object
        .get_script()
        .and_then(|s| s.try_cast::<Script>().ok())
        .is_some_and(|s| s.get_global_name() == k.GSHitboxSet);
    let centre = if stock {
        node.get_global_transform() * field(&object, &k.bounds_offset).unwrap_or(Vector3::ZERO)
    } else {
        let mut object = object.clone();
        object.call(&k.bounds_centre, &[]).try_to().ok()?
    };
    Some(Bounds {
        centre: v3(centre),
        radius: field(&object, &k.bounds_radius)?,
    })
}

#[godot_api]
impl GSSimBullets {
    /// A bullet of [param tuning] at [param origin]; returns its id. It flies from the next [method step] on.
    #[func]
    pub(crate) fn spawn(
        &mut self,
        owner: i64,
        origin: Vector3,
        velocity: Vector3,
        tuning: Gd<Object>,
        lag: f64,
        tracer: bool,
    ) -> i64 {
        crate::calls::hit("GSSimBullets.spawn");
        if self.rows.is_empty() {
            self.tunings.clear();
            self.most_lag = 0.0;
        }
        let kind = self.tunings.iter().position(|(b, _)| *b == tuning);
        let kind = kind.unwrap_or_else(|| {
            let read = read_tuning(&tuning, &self.k);
            self.tunings.push((tuning, read));
            self.tunings.len() - 1
        });
        let id = self.next_id;
        self.next_id += 1;
        self.most_lag = self.most_lag.max(lag as f32);
        self.rows.push(Row {
            id,
            owner,
            lag: lag as f32,
            bullet: Bullet {
                position: v3(origin),
                velocity: v3(velocity),
                flown: 0.0,
            },
            kind,
            tracer,
            flown_in: self.ticks,
        });
        i64::from(id)
    }

    #[func]
    pub(crate) fn count(&self) -> i64 {
        crate::calls::hit("GSSimBullets.count");
        self.rows.len() as i64
    }

    /// The row bullet [param id] has now, or -1.
    #[func]
    pub(crate) fn find(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimBullets.find");
        self.at(id as i32).map_or(-1, |i| i as i64)
    }

    #[func]
    pub(crate) fn remove(&mut self, row: i64) {
        crate::calls::hit("GSSimBullets.remove");
        if (0..self.rows.len() as i64).contains(&row) {
            self.rows.remove(row as usize);
        }
    }

    #[func]
    pub(crate) fn velocity_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimBullets.velocity_of");
        self.at(id as i32)
            .map_or(Vector3::ZERO, |i| vector(self.rows[i].bullet.velocity))
    }

    #[func]
    pub(crate) fn tuning_of(&self, id: i64) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimBullets.tuning_of");
        self.at(id as i32)
            .map(|i| self.tunings[self.rows[i].kind].0.clone())
    }

    /// The columns of every bullet in flight, for tools and tests.
    #[func]
    fn ids(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBullets.ids");
        self.rows.iter().map(|r| r.id).collect()
    }

    #[func]
    fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBullets.positions");
        self.rows
            .iter()
            .map(|r| vector(r.bullet.position))
            .collect()
    }

    #[func]
    fn velocities(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBullets.velocities");
        self.rows
            .iter()
            .map(|r| vector(r.bullet.velocity))
            .collect()
    }

    #[func]
    fn distances(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimBullets.distances");
        self.rows.iter().map(|r| r.bullet.flown).collect()
    }

    /// How many bullet ticks flew clear, with no cast by the game.
    #[func]
    fn flown_clear(&self) -> i64 {
        crate::calls::hit("GSSimBullets.flown_clear");
        self.clear
    }

    /// The world to cast in, as gs-combat's `GSTracePhysics` does; the bodies are the hitbox sets of `combat` as
    /// they stand now, the shooter's own and disabled ones too, plus the spheres given.
    fn aim(
        &mut self,
        world: Option<Gd<World3D>>,
        mask: u32,
        exclude: Array<Rid>,
        combat: Gd<Object>,
        centres: PackedVector3Array,
        radii: PackedFloat64Array,
    ) {
        self.world = world;
        let query = self
            .query
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        query.set_collision_mask(mask);
        query.set_exclude(&exclude);
        query.set_collide_with_areas(false);
        query.set_collide_with_bodies(true);
        query.set_hit_from_inside(false);
        self.bodies.clear();
        let mut combat = combat;
        if let Ok(sets) = crate::gs_combat::hitbox_sets(&mut combat).try_to::<AnyArray>() {
            let k = self.k.clone();
            self.bodies
                .extend(sets.iter_shared().filter_map(|set| bounds_of(&set, &k)));
        }
        self.bodies
            .extend(spheres(centres.as_slice(), radii.as_slice()));
        self.present = self.bodies.len();
        self.swept = false;
    }

    /// Aims at what a `GSWeaponBulletWorld`'s combat manager traces against, as it stands now. False when only the game's
    /// cast can answer here. A trace with a `ray_observer` needs `watched_bounds() -> Array`: `[centres, radii]` of all that
    /// observer acts on, or empty when the trace cannot say. A bullet near one is cast by the game, so only its rays
    /// reach the observer.
    fn aim_at(this: &mut Gd<Self>, from: &Obj, k: &Names) -> bool {
        let Ok(combat) = from.get(&k.combat).try_to::<Obj>() else {
            return false;
        };
        let Ok(mut trace) = combat.get(&k.trace).try_to::<Obj>() else {
            return false;
        };
        if !TRACE.extends(&trace) {
            return false;
        }
        let Ok(world) = trace.get(&k._world).try_to::<Gd<World3D>>() else {
            return false;
        };
        let own = TRACE.own(&trace);
        if own & 1 != 0 {
            return false;
        }
        // The glass trace's own two answers are read here; a class that overrides one is asked.
        let glass = if GLASS.extends(&trace) {
            !GLASS.own(&trace)
        } else {
            0
        };
        let mask = if glass & 1 != 0 {
            let more = trace
                .get(&k.glass)
                .try_to::<Obj>()
                .map_or(0, |g| relaxed(&g.get(&k.glass_mask)));
            (relaxed(&trace.get(&k.collision_mask)) | more).to_variant()
        } else if trace.has_method(&k.batch_mask) {
            trace.call(&k.batch_mask, &[])
        } else if own & 2 != 0 {
            return false;
        } else {
            trace.get(&k.collision_mask)
        };
        let mask = mask.try_to_relaxed::<i64>().unwrap_or(0) as u32;
        let mut watched = VarArray::new();
        let observed = trace
            .get(&k.ray_observer)
            .try_to::<Callable>()
            .is_ok_and(|c| c.is_valid());
        if observed {
            if glass & 2 != 0 {
                watched = lying(&trace, k);
            } else if trace.has_method(&k.watched_bounds)
                && let Ok(found) = trace.call(&k.watched_bounds, &[]).try_to::<VarArray>()
            {
                watched = found;
            }
            if watched.len() != 2 {
                return false;
            }
        }
        let centres = watched
            .get(0)
            .and_then(|v| v.try_to::<PackedVector3Array>().ok())
            .unwrap_or_default();
        let radii = watched
            .get(1)
            .and_then(|v| v.try_to::<PackedFloat64Array>().ok())
            .unwrap_or_default();
        let exclude = trace
            .get(&k.exclude_rids)
            .try_to::<Array<Rid>>()
            .unwrap_or_default();
        this.bind_mut()
            .aim(Some(world), mask, exclude, combat, centres, radii);
        true
    }

    /// One game tick at [param now] for every bullet of [param node], last first: [param subs] steps of [param dt]
    /// seconds in [param air]. [param world] is the `GSWeaponBulletWorld` the node's cast asks, or null when only that
    /// cast knows what a bullet meets. [param hooked]: a game's script has its own `_fly_tick` or `_remove`, so both
    /// are asked for every bullet.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        this: Gd<Self>,
        node: Gd<Object>,
        now: f64,
        subs: i64,
        dt: f64,
        air: Vector3,
        world: Option<Gd<Object>>,
        hooked: bool,
    ) {
        crate::calls::hit("GSSimBullets.step");
        if this.bind().rows.is_empty() {
            return;
        }
        let mut this = this;
        let k = this.bind().k.clone();
        let (rewind, restore) = (
            callable(&node, &k.rewind_fn),
            callable(&node, &k.restore_fn),
        );
        let tick = Tick {
            now,
            subs,
            dt,
            air: v3(air),
            cast: callable(&node, &k.cast_fn),
            rewinds: rewind.is_valid() && restore.is_valid(),
            rewind,
            restore,
        };
        let most_lag = {
            let mut me = this.bind_mut();
            me.ticks += 1;
            me.tick = Some(tick.clone());
            for (b, read) in &mut me.tunings {
                *read = read_tuning(b, &k);
            }
            f64::from(me.most_lag)
        };
        let mut world = world.filter(|_| !hooked);
        let rewound = if world.is_some() && tick.rewinds && most_lag > 0.0 {
            Self::sweep(&node, &k, now - most_lag)
        } else {
            None
        };
        let mut aimed = false;
        loop {
            let Some((mut id, mut lagged)) = this.bind().next() else {
                break;
            };
            if let Some(from) = world.as_mut()
                && (rewound.is_some() || !lagged)
            {
                if !aimed {
                    aimed = Self::aim_at(&mut this, from, &k);
                    if aimed && let Some((centres, radii)) = &rewound {
                        let mut me = this.bind_mut();
                        me.bodies
                            .extend(spheres(centres.as_slice(), radii.as_slice()));
                        me.swept = true;
                    }
                }
                if aimed {
                    let run = this.bind_mut().fly_clear(&tick);
                    let mut node = node.clone();
                    for t in run.traces {
                        Self::trace(&mut node, &k, &t);
                    }
                    let Some(stopped) = run.stopped else {
                        continue;
                    };
                    // A tracer's handler may have dropped it.
                    let Some(is_lagged) = this.bind().lagged(stopped) else {
                        continue;
                    };
                    (id, lagged) = (stopped, is_lagged);
                } else {
                    world = None;
                }
            }
            let ended = Self::fly_near(&mut this, &node, &k, id, hooked);
            // A hit's handlers and a rewind may have moved the world it was aimed at.
            aimed = aimed && !ended && (rewound.is_some() || !lagged);
        }
        this.bind_mut().tick = None;
    }

    /// The bullet in [param row] flown through this tick by the node's cast; true when it ended. The stock
    /// `GSWeaponBullets._fly_tick`, so a script's own may call its parent's.
    #[func(gd_self)]
    fn fly_one(this: Gd<Self>, node: Gd<Object>, row: i64, now: f64, subs: i64) -> bool {
        let (k, tick, id) = {
            let me = this.bind();
            let id = usize::try_from(row).ok().and_then(|i| me.rows.get(i));
            let (Some(tick), Some(row)) = (me.tick.clone(), id) else {
                return false;
            };
            (me.k.clone(), Tick { now, subs, ..tick }, row.id)
        };
        Self::fly_cast(this, node, &k, &tick, id)
    }
}

impl GSSimBullets {
    /// Ids only grow and rows keep their order.
    fn at(&self, id: i32) -> Option<usize> {
        self.rows.binary_search_by_key(&id, |r| r.id).ok()
    }

    fn lagged(&self, id: i32) -> Option<bool> {
        let rewinds = self.tick.as_ref().is_some_and(|t| t.rewinds);
        self.at(id).map(|i| rewinds && self.rows[i].lag > 0.0)
    }

    /// The last bullet this tick has not flown, and whether it asks for a rewind.
    fn next(&self) -> Option<(i32, bool)> {
        let row = self.rows.iter().rev().find(|r| r.flown_in != self.ticks)?;
        Some((row.id, self.lagged(row.id)?))
    }

    /// `rewound_bounds_fn`'s spheres around all a rewind back to `oldest` may place, or `None` when it cannot say.
    fn sweep(
        node: &Obj,
        k: &Names,
        oldest: f64,
    ) -> Option<(PackedVector3Array, PackedFloat64Array)> {
        let ask = callable(node, &k.rewound_bounds_fn);
        if !ask.is_valid() {
            return None;
        }
        let answer: AnyArray = ask.call(&[oldest.to_variant()]).try_to().ok()?;
        let centres = answer.get(0)?.try_to().ok()?;
        Some((centres, answer.get(1)?.try_to().ok()?))
    }

    fn trace(node: &mut Obj, k: &Names, t: &Trace) {
        let way = [
            i64::from(t.id).to_variant(),
            vector(t.from).to_variant(),
            vector(t.to).to_variant(),
        ];
        node.emit_signal(&k.tracer, &way);
    }

    /// Flies the bullets this tick has left, last first, until one would meet something or end.
    fn fly_clear(&mut self, tick: &Tick) -> Run {
        let mut run = Run {
            traces: Vec::new(),
            stopped: None,
        };
        let space = self.world.as_ref().and_then(|w| w.get_direct_space_state());
        let (Some(mut space), Some(query)) = (space, self.query.as_mut()) else {
            run.stopped = self.next().map(|(id, _)| id);
            return run;
        };
        let mut blocked = |from: V3, direction: V3, reach: f64| {
            let from = vector(from);
            query.set_from(from);
            query.set_to(from + vector(direction) * reach as f32);
            !space.intersect_ray(&*query).is_empty()
        };
        for row in self.rows.iter_mut().rev() {
            if row.flown_in == self.ticks {
                continue;
            }
            let lagged = tick.rewinds && row.lag > 0.0;
            let bodies = if lagged {
                &self.bodies[..]
            } else {
                &self.bodies[..self.present]
            };
            let tuning = &self.tunings[row.kind].1;
            let time = (tick.subs, tick.dt);
            let flown = if lagged && !self.swept {
                None
            } else {
                fly(row.bullet, tuning, tick.air, time, bodies, &mut blocked)
            };
            let Some(flown) = flown else {
                run.stopped = Some(row.id);
                break;
            };
            if row.tracer {
                run.traces.push(Trace {
                    id: row.id,
                    from: row.bullet.position,
                    to: flown.position,
                });
            }
            row.bullet = flown;
            row.flown_in = self.ticks;
            self.clear += 1;
        }
        run
    }

    /// Bullet `id` through this tick by the game's cast, then out of the air if it ended. True when it did.
    fn fly_near(this: &mut Gd<Self>, node: &Obj, k: &Names, id: i32, hooked: bool) -> bool {
        let (row, tick) = {
            let mut me = this.bind_mut();
            let ticks = me.ticks;
            let (Some(row), Some(tick)) = (me.at(id), me.tick.clone()) else {
                return true;
            };
            me.rows[row].flown_in = ticks;
            (row, tick)
        };
        let mut node = node.clone();
        let ended = if hooked {
            let ask = [
                (row as i64).to_variant(),
                tick.now.to_variant(),
                tick.subs.to_variant(),
            ];
            node.call(&k._fly_tick, &ask).booleanize()
        } else {
            Self::fly_cast(this.clone(), node.clone(), k, &tick, id)
        };
        // Handlers may have dropped it, or others below it.
        let row = this.bind().at(id);
        if ended && let Some(row) = row {
            if hooked {
                node.call(&k._remove, &[(row as i64).to_variant()]);
            } else {
                this.bind_mut().rows.remove(row);
            }
        }
        ended
    }

    /// Writes bullet `id` back; false when a handler dropped it.
    fn put(this: &mut Gd<Self>, id: i32, bullet: Bullet) -> bool {
        let mut me = this.bind_mut();
        let row = me.at(id);
        if let Some(row) = row {
            me.rows[row].bullet = bullet;
        }
        row.is_some()
    }

    /// One bullet's sub-steps, each asked of the game's cast, in the world its shooter saw.
    fn fly_cast(mut this: Gd<Self>, mut node: Obj, k: &Names, tick: &Tick, id: i32) -> bool {
        let (mut b, owner, lag, tracer, object, tuning) = {
            let me = this.bind();
            let Some(row) = me.at(id).map(|i| &me.rows[i]) else {
                return false;
            };
            let (object, tuning) = &me.tunings[row.kind];
            let object = object.clone();
            (row.bullet, row.owner, row.lag, row.tracer, object, *tuning)
        };
        let start = b.position;
        let rewound = tick.rewinds && lag > 0.0;
        if rewound {
            node.emit_signal(&k.rewinding, &[owner.to_variant()]);
            crate::gs_weapon::bullet_bridge::rewind(&tick.rewind, tick.now - f64::from(lag));
        }
        let mut done = false;
        for _ in 0..tick.subs {
            let (next, velocity) = step(b.position, b.velocity, &tuning, tick.air, tick.dt);
            let met = if tick.cast.is_valid() {
                crate::gs_weapon::bullet_bridge::cast(
                    &tick.cast,
                    vector(b.position),
                    vector(next),
                    owner,
                )
            } else {
                None
            };
            let met = met.filter(|m| !m.is_empty());
            let to = met.as_ref().map_or(next, |m| {
                let at = m.get(&k.position).or_else(|| m.get("position"));
                at.and_then(|at| at.try_to().ok()).map_or(next, v3)
            });
            b.flown = (f64::from(b.flown) + f64::from(distance(b.position, to))) as f32;
            b.position = to;
            if let Some(met) = met {
                Self::put(&mut this, id, b);
                let flown = f64::from(b.flown);
                let start = field(&object, &k.falloff_start).unwrap_or(0.0);
                let min = field(&object, &k.falloff_min).unwrap_or(1.0);
                let left = falloff(flown, start, min, tuning.max_range);
                let landed = [
                    i64::from(id).to_variant(),
                    owner.to_variant(),
                    met.to_variant(),
                    flown.to_variant(),
                    left.to_variant(),
                    object.to_variant(),
                ];
                node.emit_signal(&k.hit, &landed);
                done = true;
                break;
            }
            b.velocity = velocity;
            if !Self::put(&mut this, id, b) {
                done = true;
                break;
            }
            if f64::from(b.flown) >= tuning.max_range || f64::from(length(velocity)) < SLOWEST {
                node.emit_signal(&k.expired, &[i64::from(id).to_variant()]);
                done = true;
                break;
            }
        }
        if rewound {
            crate::gs_weapon::bullet_bridge::restore(&tick.restore);
        }
        if tracer {
            let to = b.position;
            Self::trace(
                &mut node,
                k,
                &Trace {
                    id,
                    from: start,
                    to,
                },
            );
        }
        done
    }
}
