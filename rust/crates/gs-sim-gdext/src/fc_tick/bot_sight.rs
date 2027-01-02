//! The bots' sight in Fatal Contact (fc_bots_world_sight.gd): the map's PVS first, then one ray with the smoke and jail
//! glass rules in it. Bound on the main thread once a tick; brains may then ask from worker threads.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use godot::classes::{Node3D, Script};
use godot::obj::InstanceId;
use godot::prelude::*;

use super::probe::{Probe, TickProbe};
use super::{as_object, float, global, int};
use crate::names::{alive, held, names, read, read_dict};
use crate::pvs::GSSimPvs;
use crate::sight::GSSimSightRay;
use crate::stock::Stock;

static TRACE: Stock = Stock::new("gs_trace.gd", &[]);
static CELL: Stock = Stock::new("gs_map_glass_sight.gd", &[]);

/// The traces whose own sight is one plain engine ray.
const PLAIN: [&str; 2] = ["fc_glass_trace.gd", "gs_trace_physics.gd"];

/// Declarations of `line_of_sight` in the stock world's class chain: GSBotWorld's and SightWorld's.
const STOCK_SIGHTS: usize = 2;

/// Asks, pairs ruled out, ruled-out pairs whose ray was clear, native answers that differed from the script set's.
static STATS: [AtomicI64; 4] = [const { AtomicI64::new(0) }; 4];

names!(Names {
    block_sight,
    centre,
    collision_mask,
    collision_root,
    combat,
    counting,
    enabled,
    exclude_rids,
    game,
    glass,
    glass_mask,
    glass_rules,
    line_of_sight,
    map,
    margin,
    pvs_set = "fc_bot_pvs_set",
    radius,
    ray_lock = "_ray_lock",
    sequence = "_blocker_seq",
    serial,
    sight_blockers,
    tick = "_tick",
    trace,
    verify,
    visible,
    world = "_world",
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// What sight asks this tick.
#[derive(Clone, Default)]
struct Bound {
    tick: Option<i64>,
    smoke: i64,
    ray: Option<Gd<GSSimSightRay>>,
    /// The game's shot trace.
    trace: Option<Gd<Object>>,
    /// The ray answers what `trace` would; else `trace` is asked after it.
    plain: bool,
}

/// The map's PVS and how it is asked.
#[derive(Clone, Default)]
struct Pvs {
    /// The set asked; `None`: every ray is cast.
    set: Option<Gd<GSSimPvs>>,
    script: Option<Gd<Object>>,
    verify: bool,
    counting: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcSight {
    base: Base<RefCounted>,
    bound: Mutex<Bound>,
    pvs: Mutex<Pvs>,
    /// The PVS copy, kept while no map uses it.
    copy: Mutex<Option<Gd<GSSimPvs>>>,
    /// The world [`GSSimFcSight::seen`] answers for, and whether a subclass of the game's world has its own `line_of_sight`.
    asker: Mutex<Option<(InstanceId, bool)>>,
    probe: TickProbe,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn count(slot: usize) {
    STATS[slot].fetch_add(1, Ordering::Relaxed);
}

#[godot_api]
impl GSSimFcSight {
    /// Binds this tick's PVS and ray for `world`, before any brain asks.
    #[func]
    pub(crate) fn begin(&self, world: Gd<Object>, game: Option<Gd<Object>>) {
        crate::calls::hit("GSSimFcSight.begin");
        self.bind_pvs(game);
        NAMES.with(|k| {
            let _now = self.bind(k, &world);
        });
    }

    /// Finds the map's PVS on `game`: none while cvar `fc_bot_pvs` is off or the map has none.
    #[func]
    fn bind_pvs(&self, game: Option<Gd<Object>>) {
        crate::calls::hit("GSSimFcSight.bind_pvs");
        let found = NAMES.with(|k| self.find_pvs(k, game)).unwrap_or_default();
        *lock(&self.pvs) = found;
    }

    /// Whether the map in play has a PVS that is asked.
    #[func]
    fn active(&self) -> bool {
        crate::calls::hit("GSSimFcSight.active");
        lock(&self.pvs).set.is_some()
    }

    /// Whether a sight from `from` to `to` still needs its ray.
    #[func]
    fn open(&self, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimFcSight.open");
        let pvs = lock(&self.pvs).clone();
        pvs.open(from, to)
    }

    /// Asks, pairs ruled out, ruled-out pairs whose ray was clear, answers that differed from the script set's.
    #[func]
    fn pvs_stats(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimFcSight.pvs_stats");
        STATS.iter().map(|n| n.load(Ordering::Relaxed)).collect()
    }

    #[func]
    fn reset_pvs_stats(&self) {
        crate::calls::hit("GSSimFcSight.reset_pvs_stats");
        for n in &STATS {
            n.store(0, Ordering::Relaxed);
        }
    }

    /// GSBotWorld.line_of_sight.
    #[func]
    pub(crate) fn look(&self, world: Gd<Object>, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimFcSight.look");
        NAMES.with(|k| {
            let probe = self.probe.at(&world);
            let since = probe.as_ref().map_or(0, |_| Probe::now());
            let bound = self.of(k, &world);
            let pvs = lock(&self.pvs).clone();
            let seen = if pvs.open(from, to) {
                bound.clear(k, from, to)
            } else if pvs.verify {
                let seen = bound.clear(k, from, to);
                if seen {
                    count(2);
                }
                seen
            } else {
                false
            };
            if let Some(mut probe) = probe {
                probe.add("bot_los", since);
            }
            seen
        })
    }

    /// [`GSSimFcSight::look`] for the world last given to [`GSSimFcSight::callable`]: brains ask here, with no script between.
    #[func]
    fn seen(&self, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimFcSight.seen");
        let asker = *lock(&self.asker);
        asker
            .and_then(|(id, _)| Gd::<Object>::try_from_instance_id(id).ok())
            .is_some_and(|world| self.look(world, from, to))
    }

    /// GSBotWorld.sight_callable: the ray's own `clear` when it answers what the game's trace would, else
    /// [`GSSimFcSight::seen`]. A world whose subclass has its own `line_of_sight` is asked for that.
    #[func]
    pub(crate) fn callable(&self, world: Gd<Object>) -> Callable {
        crate::calls::hit("GSSimFcSight.callable");
        NAMES.with(|k| {
            let bound = self.of(k, &world);
            match bound.ray {
                Some(ray) if bound.plain => ray.callable("clear"),
                _ if self.overridden(k, &world) => {
                    Callable::from_object_method(&world, &k.line_of_sight)
                }
                // the world holds this object, so the callable outlives no brain that keeps it
                _ => Callable::from_object_method(&self.to_gd(), "seen"),
            }
        })
    }

    /// The game's shot trace, or null.
    #[func]
    fn shot_trace(&self, world: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcSight.shot_trace");
        NAMES.with(|k| self.of(k, &world).trace)
    }

    /// GSBotWorld.wall_ahead: what a shot from `from` along `dir` meets within `reach`, `{}` for nothing.
    #[func]
    pub(crate) fn wall_ahead(
        &self,
        world: Gd<Object>,
        from: Vector3,
        dir: Vector3,
        reach: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimFcSight.wall_ahead");
        let probe = self.probe.at(&world);
        let since = probe.as_ref().map_or(0, |_| Probe::now());
        let out = NAMES.with(|k| {
            let Some(mut trace) = self.of(k, &world).trace else {
                return VarDictionary::new();
            };
            crate::gs_combat::resolve::wall_probe(&mut trace, from, dir, reach)
        });
        if let Some(mut probe) = probe {
            probe.add("bot_wall_ray", since);
        }
        out
    }

    /// The map changed: the next ask binds again.
    #[func]
    fn forget(&self) {
        crate::calls::hit("GSSimFcSight.forget");
        let mut bound = lock(&self.bound);
        *bound = Bound {
            ray: bound.ray.take(),
            ..Bound::default()
        };
    }
}

impl GSSimFcSight {
    /// Whether `world` has a `line_of_sight` past gs-bot's and fc_bots_world_sight.gd's. Looked up once a world.
    fn overridden(&self, k: &Names, world: &Gd<Object>) -> bool {
        let id = world.instance_id();
        let mut asker = lock(&self.asker);
        if let Some((known, own)) = *asker
            && known == id
        {
            return own;
        }
        let name = k.line_of_sight.to_string();
        let declared = world.get_script().map_or(0, |script: Gd<Script>| {
            script
                .clone()
                .get_script_method_list()
                .iter_shared()
                .filter(|m| {
                    m.get("name")
                        .is_some_and(|n| n.stringify().to_string() == name)
                })
                .count()
        });
        let own = declared > STOCK_SIGHTS;
        *asker = Some((id, own));
        own
    }

    /// This tick's binding; a smoke set off or gone since binds again.
    fn of(&self, k: &Names, world: &Gd<Object>) -> Bound {
        let tick = read::<i64>(world, &k.tick);
        let now = lock(&self.bound).clone();
        if now.tick == Some(tick) && now.ray.is_some() && now.smoke == smoke_of(k, world) {
            return now;
        }
        self.bind(k, world)
    }

    fn bind(&self, k: &Names, world: &Gd<Object>) -> Bound {
        // the one ray for good: a brain keeps its `clear` as a callable, which holds no reference
        let kept = lock(&self.bound).ray.clone();
        let mut ray = kept.unwrap_or_else(GSSimSightRay::new_gd);
        let game = held::<Object>(world, &k.game);
        let trace = game
            .as_ref()
            .and_then(|game| held::<Object>(game, &k.combat))
            .and_then(|combat| held::<Object>(&combat, &k.trace))
            .filter(|trace| TRACE.extends(trace));
        let space = trace
            .as_ref()
            .filter(|trace| is_plain(trace))
            .and_then(|trace| space_of_world(&held::<Object>(trace, &k.world)?));
        let plain = space.is_some();
        let cell = game.as_ref().and_then(|game| cell_of(k, game));
        let (glass_space, glass) = cell.unzip();
        let number = |name: &StringName| glass.as_ref().map_or(0.0, |g| float(&g.get(name)));
        let (radius, margin) = (number(&k.radius), number(&k.margin));
        let exclude = trace
            .as_ref()
            .and_then(|t| t.get(&k.exclude_rids).try_to::<Array<Rid>>().ok())
            .unwrap_or_default();
        {
            let mut ray = ray.bind_mut();
            ray.set_spheres(spheres_of(k, world));
            ray.bind(
                space,
                trace.as_ref().map_or(0, |t| sight_mask(k, t)),
                exclude,
                held::<RefCounted>(world, &k.ray_lock),
                glass_space,
                glass.as_ref().map_or(0, |g| read(g, &k.glass_mask)),
                glass.as_ref().map_or(Vector3::ZERO, |g| read(g, &k.centre)),
                radius,
                radius + margin,
            );
        }
        let bound = Bound {
            tick: Some(read(world, &k.tick)),
            smoke: smoke_of(k, world),
            ray: Some(ray),
            trace,
            plain,
        };
        *lock(&self.bound) = bound.clone();
        bound
    }

    fn find_pvs(&self, k: &Names, game: Option<Gd<Object>>) -> Option<Pvs> {
        let switch = global("res://game/fc_bot_pvs.gd")?;
        let game = game?;
        if !read::<bool>(&switch, &k.enabled) || !game.has_meta(&k.pvs_set) {
            return None;
        }
        let mut script = as_object(&game.get_meta(&k.pvs_set))?;
        if !script.has_method("native_dict") || !script.call("is_ready", &[]).booleanize() {
            return None;
        }
        let copy = lock(&self.copy).clone();
        let mut copy = copy.unwrap_or_else(GSSimPvs::new_gd);
        *lock(&self.copy) = Some(copy.clone());
        if copy.bind().serial() != int(&script.get(&k.serial)) {
            let dict = script.call("native_dict", &[]).try_to::<AnyDictionary>();
            if !dict.is_ok_and(|dict| copy.bind_mut().load(dict)) {
                return None;
            }
        }
        Some(Pvs {
            set: Some(copy),
            script: Some(script),
            verify: read(&switch, &k.verify),
            counting: read(&switch, &k.counting),
        })
    }
}

impl Bound {
    /// Nothing blocks the line: smoke, the jail glass, then the map.
    fn clear(&self, _k: &Names, from: Vector3, to: Vector3) -> bool {
        let open = self
            .ray
            .as_ref()
            .is_none_or(|ray| ray.bind().clear(from, to));
        if !open || self.plain {
            return open;
        }
        self.trace
            .clone()
            .is_none_or(|mut trace| crate::gs_combat::resolve::visible(&mut trace, from, to))
    }
}

impl Pvs {
    fn open(&self, from: Vector3, to: Vector3) -> bool {
        let Some(set) = &self.set else {
            return true;
        };
        let seen = set.bind().visible(from, to);
        if self.verify
            && let Some(mut script) = self.script.clone()
        {
            let asked = [from.to_variant(), to.to_variant()];
            let theirs = NAMES.with(|k| script.call(&k.visible, &asked).booleanize());
            if theirs != seen {
                count(3);
            }
        }
        if self.counting {
            count(0);
            if !seen {
                count(1);
            }
        }
        seen
    }
}

/// Changes whenever a smoke starts or ends.
fn smoke_of(k: &Names, world: &Gd<Object>) -> i64 {
    read::<i64>(world, &k.sequence) * 4096 + read_dict(world, &k.sight_blockers).len() as i64
}

/// The smoke clouds as x, y, z, radius.
fn spheres_of(k: &Names, world: &Gd<Object>) -> PackedFloat64Array {
    let mut rows = Vec::new();
    for cloud in read_dict(world, &k.sight_blockers)
        .values_array()
        .iter_shared()
    {
        let Ok(cloud) = cloud.try_to::<AnyDictionary>() else {
            continue;
        };
        let centre = cloud
            .get("center")
            .map_or(Vector3::ZERO, |c| super::vec3(&c));
        let radius = cloud.get("radius").map_or(0.0, |r| float(&r));
        rows.extend([
            f64::from(centre.x),
            f64::from(centre.y),
            f64::from(centre.z),
            radius,
        ]);
    }
    PackedFloat64Array::from(rows.as_slice())
}

fn is_plain(trace: &Gd<Object>) -> bool {
    trace.get_script().is_some_and(|script: Gd<Script>| {
        let path = script.get_path().to_string();
        PLAIN.contains(&path.rsplit('/').next().unwrap_or_default())
    })
}

fn space_of_world(world: &Gd<Object>) -> Option<Gd<godot::classes::PhysicsDirectSpaceState3D>> {
    held(world, &StringName::from("direct_space_state"))
}

/// The trace's mask without its sight glass layer.
fn sight_mask(k: &Names, trace: &Gd<Object>) -> i64 {
    let mask = read::<i64>(trace, &k.collision_mask);
    let glass = held::<Object>(trace, &k.glass).filter(|glass| CELL.extends(glass));
    mask & !glass.map_or(0, |glass| read::<i64>(&glass, &k.glass_mask))
}

/// The jail glass rule and the space it is asked in, while it blocks sight and the map is in the tree.
fn cell_of(
    k: &Names,
    game: &Gd<Object>,
) -> Option<(Gd<godot::classes::PhysicsDirectSpaceState3D>, Gd<Object>)> {
    let rules = held::<Object>(game, &k.glass_rules).filter(|rules| CELL.extends(rules))?;
    if !read::<bool>(&rules, &k.block_sight) {
        return None;
    }
    let root = alive::<Node3D>(&held::<Object>(game, &k.map)?, &k.collision_root)?;
    if !root.is_inside_tree() {
        return None;
    }
    let world = root.get_world_3d()?;
    Some((world.get_direct_space_state()?, rules))
}
