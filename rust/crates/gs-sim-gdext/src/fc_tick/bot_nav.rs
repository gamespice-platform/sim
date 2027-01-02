//! What a bot asks of the map it walks on in Fatal Contact (fc_bots_world_nav.gd): the routes, the mesh and the places.
//! The map's load itself (bake, edge and ladder join, a slice a frame) is the script's, called until it is done.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

#[cfg(all(feature = "navjoin", feature = "navpoly", feature = "navroute"))]
mod links;
use std::sync::{Mutex, MutexGuard, PoisonError};

use godot::prelude::*;

use super::probe::{Probe, TickProbe};
use super::rides::mesh_ready;
use super::{as_object, bot_world, vec3};
#[cfg(all(feature = "navpoly", feature = "navroute"))]
use crate::gs_bot::navigation;
use crate::names::{held, names, read, read_array, read_dict, write};
use crate::stock::Stock;

static CONFIG: Stock = Stock::new("gs_config.gd", &[]);
/// The bots' world of a Fatal Contact game.
pub(crate) static FC_WORLD: Stock = Stock::inner(
    "res://game/fc_bots_world.gd",
    "World",
    &[
        "walkable_near",
        "_walkable_near",
        "waypoints",
        "projectile_speed",
        "contact",
        "contacts",
        "drops",
        "route",
        "route_detail",
        "route_detail_as",
        "surf_for_map",
        "_load_links",
        "wall_ahead",
        "line_of_sight",
        "sight_callable",
        "now",
    ],
);

/// Spawns closer than this, metres, are one place to roam to.
const SPAWN_THINNING: f64 = 25.0;
/// The behaviour of a weapon whose shot flies.
const PROJECTILE: &str = "gs_weapon_projectile.gd";

names!(Names {
    bits = "_bits",
    bot_path_searches,
    brains,
    budgets = "_budgets",
    by_id = "_by_id",
    demo_stats,
    drops_fn,
    find,
    find_smooth_path,
    game,
    graph = "_graph",
    graph_map = "_graph_map",
    guarded = "_guarded",
    is_baking,
    is_imported,
    joining = "_joining",
    kept_contacts = "_contacts",
    kept_world = "_world",
    ladders,
    links = "_ladders",
    link_busy = "_link_busy",
    load_graph = "_load_graph",
    load_links = "_load_links",
    load_nav = "_load_nav",
    map,
    nav = "_nav",
    nav_map = "_nav_map",
    pickup,
    route,
    route_detail,
    searches_per_tick,
    surf = "_surf",
    surf_looked = "_surf_looked",
    tick = "_tick",
    walkable_fn,
    config,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// An answer and the tick it stands for; no tick below 0 is kept.
type OfTick<T> = Mutex<Option<(i64, T)>>;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcBotNav {
    base: Base<RefCounted>,
    nav_now: OfTick<Gd<Object>>,
    graph_now: OfTick<Gd<Object>>,
    drops_now: OfTick<Variant>,
    places_now: OfTick<Variant>,
    probe: TickProbe,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `of`'s answer for `tick`.
fn kept<T: Clone>(of: &OfTick<T>, tick: i64) -> Option<T> {
    lock(of)
        .as_ref()
        .filter(|(at, _)| *at == tick && tick >= 0)
        .map(|(_, answer)| answer.clone())
}

fn keep<T>(of: &OfTick<T>, tick: i64, answer: T) {
    *lock(of) = Some((tick, answer));
}

fn imported(map: &Gd<Object>, method: &StringName) -> bool {
    static MAP: Stock = Stock::new("fc_map.gd", &["is_imported"]);
    if MAP.extends(map) && MAP.own(map) == 0 {
        return map
            .get("manifest_path")
            .try_to_relaxed::<GString>()
            .is_ok_and(|s| !s.is_empty());
    }
    yes(map, method)
}

fn yes(of: &Gd<Object>, method: &StringName) -> bool {
    of.clone().call(method, &[]).booleanize()
}

/// A route of no points; `later`: put off to the next think.
fn no_way(later: bool) -> VarDictionary {
    let mut out = VarDictionary::new();
    out.set("points", &PackedVector3Array::new());
    out.set("rides", &PackedInt32Array::new());
    if later {
        out.set("later", true);
    }
    out
}

#[godot_api]
impl GSSimFcBotNav {
    /// The map changed: this tick's answers are gone.
    #[func]
    fn forget(&self) {
        crate::calls::hit("GSSimFcBotNav.forget");
        *lock(&self.nav_now) = None;
        *lock(&self.graph_now) = None;
    }

    /// The mesh of an imported map, its bake started on the first ask; null on a built-in map.
    #[func]
    pub(super) fn nav(&self, world: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcBotNav.nav");
        NAMES.with(|k| self.nav_of(k, &world))
    }

    /// The map's ride edges linked into its mesh, or null; while the map loads each call steps the join.
    #[func]
    pub(super) fn surf(&self, world: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcBotNav.surf");
        NAMES.with(|k| {
            let nav = self.nav_of(k, &world)?;
            if read::<bool>(&world, &k.surf_looked) {
                let surf = held::<Object>(&world, &k.surf)?;
                return mesh_ready(&nav).then_some(surf);
            }
            if !loading(k, &world) && !mesh_ready(&nav) {
                return None;
            }
            #[cfg(all(feature = "navjoin", feature = "navpoly", feature = "navroute"))]
            {
                if FC_WORLD.keeps(&world, "_load_links")
                    && world.get("_fc_drop_source").booleanize()
                {
                    return self.links(world, nav);
                }
            }
            as_object(&world.clone().call(&k.load_links, &[nav.to_variant()]))
        })
    }

    #[cfg(all(feature = "navjoin", feature = "navpoly", feature = "navroute"))]
    #[func]
    fn load_links(&self, world: Gd<Object>, nav: Gd<Object>) -> Option<Gd<Object>> {
        self.links(world, nav)
    }

    /// Starts the bake and steps the join; true once the map's edges are all in.
    #[func]
    pub(super) fn warm(&self, world: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcBotNav.warm");
        NAMES.with(|k| {
            let Some(nav) = self.nav_of(k, &world) else {
                return true;
            };
            // held unready while the edge search is sliced, and stepped here all the same
            if !mesh_ready(&nav) && !loading(k, &world) {
                return false;
            }
            self.surf(world.clone());
            read(&world, &k.surf_looked)
        })
    }

    /// Whether an imported map's mesh is still baking or its edges still joining (each call steps that).
    #[func]
    pub(crate) fn is_route_pending(&self, world: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcBotNav.is_route_pending");
        NAMES.with(|k| {
            let Some(nav) = held::<Object>(&world, &k.nav) else {
                return false;
            };
            if held::<Object>(&world, &k.nav_map) != map_of(k, &world) {
                return false;
            }
            static BAKE: Stock = Stock::new("gs_bot_nav_core.gd", &["is_baking"]);
            let baking = if BAKE.extends(&nav) && BAKE.own(&nav) == 0 {
                nav.get("_baking").booleanize()
            } else {
                yes(&nav, &k.is_baking)
            };
            baking || ((loading(k, &world) || mesh_ready(&nav)) && !self.warm(world.clone()))
        })
    }

    /// How many ladders the bots can climb on this map.
    #[func]
    fn ladder_count(&self, world: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFcBotNav.ladder_count");
        NAMES.with(|k| {
            held::<Object>(&world, &k.links).map_or(0, |links| {
                let ladders = read_array(&links, &k.ladders);
                let joined = ladders.iter_shared().filter(|ladder| {
                    ladder
                        .try_to::<AnyDictionary>()
                        .is_ok_and(|ladder| ladder.contains_key("from"))
                });
                joined.count() as i64
            })
        })
    }

    /// GSBotWorld.route: over the mesh of an imported map, over the graph of a built-in one; empty: no way.
    #[func]
    pub(crate) fn route(
        &self,
        world: Gd<Object>,
        from: Vector3,
        to: Vector3,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimFcBotNav.route");
        let probe = self.probe.at(&world);
        let since = probe.as_ref().map_or(0, |_| Probe::now());
        let corners = NAMES.with(|k| self.corners(k, &world, from, to));
        if let Some(mut probe) = probe {
            probe.add("bot_route", since);
        }
        corners.unwrap_or_default()
    }

    /// GSBotWorld.route_detail_as: a route that may ride a ramp, climb a ladder or walk through a teleport.
    #[func]
    pub(crate) fn route_detail_as(
        &self,
        world: Gd<Object>,
        from: Vector3,
        to: Vector3,
        team: i64,
    ) -> Variant {
        crate::calls::hit("GSSimFcBotNav.route_detail_as");
        self.lapped("bot_route_detail", &world, |k| {
            self.detail(k, &world, [from.to_variant(), to.to_variant()], team)
        })
    }

    /// The nearest standable point of the mesh; INF off it.
    #[func]
    pub(crate) fn closest(&self, world: Gd<Object>, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimFcBotNav.closest");
        NAMES.with(|k| {
            self.nav_of(k, &world)
                .filter(mesh_ready)
                .map_or(Vector3::INF, |nav| {
                    #[cfg(all(feature = "navpoly", feature = "navroute"))]
                    {
                        navigation::closest(&nav, at)
                    }
                    #[cfg(not(all(feature = "navpoly", feature = "navroute")))]
                    {
                        vec3(&nav.call(&k.closest, &[at.to_variant()]))
                    }
                })
        })
    }

    /// GSBotWorld.walkable_near, through the world's `walkable_fn`.
    #[func]
    pub(crate) fn walkable_near(&self, world: Gd<Object>, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimFcBotNav.walkable_near");
        self.lapped("bot_walkable", &world, |k| {
            let Some(hook) = asked(&world, &k.walkable_fn) else {
                return Vector3::INF;
            };
            if FC_WORLD.keeps(&world, "_walkable_near")
                && hook.method_name() == Some(StringName::from("_walkable_near"))
            {
                return self.closest(world.clone(), at);
            }
            vec3(&hook.call(&[at.to_variant()]))
        })
    }

    /// GSBotWorld.drops, gathered once a tick: nothing moves a drop while the brains of a tick think.
    #[func]
    pub(crate) fn drops(&self, world: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcBotNav.drops");
        self.lapped("bot_drops", &world, |k| {
            let tick = read(&world, &k.tick);
            kept(&self.drops_now, tick).unwrap_or_else(|| {
                let lying = asked(&world, &k.drops_fn)
                    .map_or_else(|| VarArray::new().to_variant(), |ask| ask.call(&[]));
                keep(&self.drops_now, tick, lying.clone());
                lying
            })
        })
    }

    /// GSBotWorld.waypoints: spawns and landings once a tick, repeated where people stood in recorded games.
    #[func]
    pub(crate) fn waypoints(&self, world: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcBotNav.waypoints");
        self.lapped("bot_waypoints", &world, |k| {
            let tick = read(&world, &k.tick);
            let places = kept(&self.places_now, tick).unwrap_or_else(|| {
                let found = held::<super::world_bits::GSSimFcWorldBits>(&world, &k.bits)
                    .map_or_else(
                        || PackedVector3Array::new().to_variant(),
                        |bits| {
                            bits.bind()
                                .places(world.clone(), SPAWN_THINNING)
                                .to_variant()
                        },
                    );
                keep(&self.places_now, tick, found.clone());
                found
            });
            let stats = held::<Object>(&world, &k.game)
                .and_then(|game| held::<Object>(&game, &k.demo_stats));
            match stats {
                #[cfg(feature = "brain")]
                Some(mut stats) => crate::gs_bot::heatmap::places(&mut stats, places),
                #[cfg(not(feature = "brain"))]
                Some(mut stats) => stats.call(&k.weight_waypoints, &[places]),
                None => places,
            }
        })
    }

    /// GSBotWorld.projectile_speed: how fast the held weapon's shot flies, m/s; 0 for hitscan, a swing or a throw.
    #[func]
    pub(crate) fn projectile_speed(&self, world: Gd<Object>, shooter: Variant) -> f64 {
        crate::calls::hit("GSSimFcBotNav.projectile_speed");
        self.lapped("bot_proj_speed", &world, |k| {
            held::<super::world_bits::GSSimFcWorldBits>(&world, &k.bits).map_or(0.0, |bits| {
                bits.bind().projectile_speed(
                    world.clone(),
                    shooter.try_to().ok(),
                    PROJECTILE.into(),
                )
            })
        })
    }

    /// GSBotWorld.contact: through this tick's contact table when gs-sim filled one.
    #[func]
    pub(crate) fn contact(&self, world: Gd<Object>, id: i64) -> Variant {
        crate::calls::hit("GSSimFcBotNav.contact");
        NAMES.with(|k| match bot_world::table(&world) {
            Some(table) => {
                let Ok(table) = table.try_cast::<crate::bot_contact_table::GSSimBotContactTable>()
                else {
                    return Variant::nil();
                };
                crate::bot_contact_table::GSSimBotContactTable::contact_by_id(table, id)
                    .to_variant()
            }
            None => read_dict(&world, &k.by_id).get(id).unwrap_or_default(),
        })
    }

    /// GSBotWorld.contacts.
    #[func]
    pub(crate) fn contacts(&self, world: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcBotNav.contacts");
        NAMES.with(|k| match bot_world::table(&world) {
            Some(table) => {
                let Ok(table) = table.try_cast::<crate::bot_contact_table::GSSimBotContactTable>()
                else {
                    return VarArray::new().to_variant();
                };
                crate::bot_contact_table::GSSimBotContactTable::contacts(table).to_variant()
            }
            None => world.get(&k.kept_contacts),
        })
    }

    /// GSBotWorld.contact_of: the contact of `id` in `all`.
    #[func]
    fn contact_of(&self, mut world: Gd<Object>, all: AnyArray, id: i64) -> Variant {
        crate::calls::hit("GSSimFcBotNav.contact_of");
        let ours = NAMES.with(|k| {
            godot::global::is_same(&all.to_variant(), &world.get(&k.kept_contacts))
                || (all.is_empty() && bot_world::table(&world).is_some())
        });
        if ours {
            return self.contact(world, id);
        }
        NAMES.with(|k| world.call(&k.find, &[all.to_variant(), id.to_variant()]))
    }

    /// The game leaves the tree: a brain's pickup errand keeps the world that keeps the brain, so it lets go.
    #[func]
    fn release(&self, world: Gd<Object>) {
        crate::calls::hit("GSSimFcBotNav.release");
        NAMES.with(|k| {
            for brain in read_dict(&world, &k.brains).values_array().iter_shared() {
                if let Some(brain) = as_object(&brain)
                    && let Some(mut errand) = held::<Object>(&brain, &k.pickup)
                {
                    errand.set(&k.kept_world, &Variant::nil());
                }
            }
        });
    }
}

impl GSSimFcBotNav {
    /// `ask` charged to `section` while the fine sections record.
    fn lapped<R>(&self, section: &str, world: &Gd<Object>, ask: impl FnOnce(&Names) -> R) -> R {
        let probe = self.probe.at(world);
        let since = probe.as_ref().map_or(0, Probe::lap_start);
        let answer = NAMES.with(ask);
        if let Some(mut probe) = probe {
            probe.lap(section, since);
        }
        answer
    }

    fn nav_of(&self, k: &Names, world: &Gd<Object>) -> Option<Gd<Object>> {
        let tick = read(world, &k.tick);
        if let Some(nav) = kept(&self.nav_now, tick) {
            return Some(nav);
        }
        let map = map_of(k, world).filter(|map| imported(map, &k.is_imported))?;
        let nav = held::<Object>(world, &k.nav)
            .filter(|_| held::<Object>(world, &k.nav_map).as_ref() == Some(&map))
            .or_else(|| as_object(&world.clone().call(&k.load_nav, &[map.to_variant()])))?;
        keep(&self.nav_now, tick, nav.clone());
        Some(nav)
    }

    fn graph_of(&self, k: &Names, world: &Gd<Object>) -> Option<Gd<Object>> {
        let tick = read(world, &k.tick);
        if let Some(graph) = kept(&self.graph_now, tick) {
            return Some(graph);
        }
        let map = map_of(k, world).filter(|map| !imported(map, &k.is_imported))?;
        let graph = held::<Object>(world, &k.graph)
            .filter(|_| held::<Object>(world, &k.graph_map).as_ref() == Some(&map))
            .or_else(|| as_object(&world.clone().call(&k.load_graph, &[map.to_variant()])))?;
        keep(&self.graph_now, tick, graph.clone());
        Some(graph)
    }

    fn corners(
        &self,
        k: &Names,
        world: &Gd<Object>,
        from: Vector3,
        to: Vector3,
    ) -> Option<PackedVector3Array> {
        let ends = [from.to_variant(), to.to_variant()];
        let found = if let Some(nav) = self.nav_of(k, world) {
            #[cfg(all(feature = "navpoly", feature = "navroute"))]
            {
                return navigation::joined(&nav, from, to)
                    .then(|| navigation::path(&nav, from, to));
            }
            #[cfg(not(all(feature = "navpoly", feature = "navroute")))]
            {
                if !nav.call(&k.joined, &ends).booleanize() {
                    return None;
                }
                nav.call(&k.path, &ends)
            }
        } else {
            let [from, to] = ends;
            let asked = [from, to, (-1.0).to_variant(), true.to_variant()];
            let mut graph = self.graph_of(k, world)?;
            #[cfg(all(feature = "senses", feature = "npc_ai_think", feature = "navbuild"))]
            if let Some(points) = crate::gs_npc::search::single(
                &mut graph,
                vec3(&asked[0]),
                vec3(&asked[1]),
                -1.,
                true,
                true,
                0,
            ) {
                return Some(points);
            }
            graph.call(&k.find_smooth_path, &asked)
        };
        found.try_to().ok()
    }

    fn detail(&self, k: &Names, world: &Gd<Object>, ends: [Variant; 2], team: i64) -> Variant {
        let mut hooks = world.clone();
        if let Some(mut surf) = as_object(&bot_world::pilot(&mut hooks)) {
            static SURF: Stock = Stock::new("fc_surf.gd", &["route_detail"]);
            #[cfg(all(feature = "navpoly", feature = "navroute"))]
            if SURF.extends(&surf)
                && SURF.own(&surf) == 0
                && let Some(nav) = held::<Object>(&surf, &"nav".into())
            {
                return navigation::route(&nav, vec3(&ends[0]), vec3(&ends[1]), None).to_variant();
            }
            return surf.call(&k.route_detail, &ends);
        }
        if held::<Object>(world, &k.links).is_some()
            && let Some(mut nav) = held::<Object>(world, &k.nav)
            && mesh_ready(&nav)
        {
            #[cfg(all(feature = "navpoly", feature = "navroute"))]
            {
                let from = vec3(&ends[0]);
                let to = vec3(&ends[1]);
                if !navigation::joined(&nav, from, to) {
                    return no_way(false).to_variant();
                }
                if search_waits(k, world, &mut nav) {
                    return no_way(true).to_variant();
                }
                return navigation::route(
                    &nav,
                    from,
                    to,
                    read::<bool>(world, &k.guarded).then_some(team),
                )
                .to_variant();
            }
            #[cfg(not(all(feature = "navpoly", feature = "navroute")))]
            {
                if !nav.call(&k.joined, &ends).booleanize() {
                    return no_way(false).to_variant();
                }
                if search_waits(k, world, &mut nav) {
                    return no_way(true).to_variant();
                }
                if read::<bool>(world, &k.guarded) {
                    let [from, to] = ends;
                    return nav.call(&k.route_as, &[from, to, team.to_variant()]);
                }
                return nav.call(&k.route, &ends);
            }
        }
        let points = if FC_WORLD.keeps(world, "route") {
            self.corners(k, world, vec3(&ends[0]), vec3(&ends[1]))
                .unwrap_or_default()
        } else {
            hooks
                .call(&k.route, &ends)
                .try_to::<PackedVector3Array>()
                .unwrap_or_default()
        };
        let rides: PackedInt32Array = std::iter::repeat_n(-1, points.len()).collect();
        let mut out = VarDictionary::new();
        out.set("points", &points);
        out.set("rides", &rides);
        out.to_variant()
    }
}

/// Whether the edge search or a link stage is under way.
fn loading(k: &Names, world: &Gd<Object>) -> bool {
    read::<bool>(world, &k.joining) || read::<bool>(world, &k.link_busy)
}

fn map_of(k: &Names, world: &Gd<Object>) -> Option<Gd<Object>> {
    held::<Object>(&held::<Object>(world, &k.game)?, &k.map)
}

/// The world's hook `name`, when the game set one.
fn asked(world: &Gd<Object>, name: &StringName) -> Option<Callable> {
    world
        .get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// Whether the tick's path searches (`FcConfig.bot_path_searches`) are spent, so the bot asks again next think.
fn search_waits(k: &Names, world: &Gd<Object>, nav: &mut Gd<Object>) -> bool {
    if !read::<bool>(world, &k.budgets) {
        return false;
    }
    let config = held::<Object>(world, &k.game)
        .and_then(|game| held::<Object>(&game, &k.config))
        .filter(|config| CONFIG.extends(config));
    let Some(config) = config else {
        return false;
    };
    let budget = config.get(&k.bot_path_searches);
    write(nav, &k.searches_per_tick, budget);
    #[cfg(all(feature = "navpoly", feature = "navroute"))]
    {
        navigation::waits(nav)
    }
    #[cfg(not(all(feature = "navpoly", feature = "navroute")))]
    {
        nav.call(&k.route_waits, &[]).booleanize()
    }
}
