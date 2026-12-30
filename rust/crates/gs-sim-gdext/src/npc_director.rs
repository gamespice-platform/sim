//! `GSSimNpcDirector`: `GSNpcDirector`'s spawn point ranking and route distances ([`gs_sim_npcai::director`]).
//!
//! It holds nothing. The route is passed as the points `GSNpcDirectorFlow` was given, and an authored
//! site as a row of columns. It casts the sight rays itself; script keeps the rules and the spawning.

use godot::builtin::{AnyArray, AnyDictionary, Callable, VarArray};
use godot::classes::{PhysicsRayQueryParameters3D, World3D};
use godot::prelude::*;

use crate::names::{held, names, read};
use crate::stock::Stock;
use gs_sim_math::Vec3;
use gs_sim_npcai::director::{self, Route, Sight, Site, Want};

fn vecs(points: &PackedVector3Array) -> Vec<Vec3> {
    let points = points.as_slice().iter();
    points.map(|p| Vec3::new(p.x, p.y, p.z)).collect()
}

names! {
    Keys {
        npcs = "_npcs", owner_id, target_id, instance_id, alive, node, director
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The director's own living NPCs that chase nobody: their ids and where they stand.
pub(crate) fn resting(spawner: &Gd<Object>) -> (Vec<i64>, Vec<Vector3>) {
    KEYS.with(|keys| {
        let npcs = crate::any_dict::element(&spawner.get(&keys.npcs));
        let mut ids = Vec::new();
        let mut places = Vec::new();
        for (_, npc) in npcs.iter_shared() {
            let Ok(npc) = npc.try_to::<Gd<Object>>() else {
                continue;
            };
            if !read::<bool>(&npc, &keys.alive)
                || read::<StringName>(&npc, &keys.owner_id) != keys.director
                || !read::<StringName>(&npc, &keys.target_id).is_empty()
            {
                continue;
            }
            ids.push(read::<i64>(&npc, &keys.instance_id));
            places.push(place_of(&npc, keys));
        }
        (ids, places)
    })
}

/// `flow_of` for each of `points` along `route`.
pub(crate) fn route_flow(route: &PackedVector3Array, points: &[Vector3]) -> PackedFloat64Array {
    let route = vecs(route);
    let route = Route::new(&route);
    let flow = |p: &Vector3| route.flow_of(Vec3::new(p.x, p.y, p.z));
    points.iter().map(flow).collect()
}

/// The largest flow among `points`, 0 with none.
pub(crate) fn route_furthest(route: &PackedVector3Array, points: &PackedVector3Array) -> f64 {
    Route::new(&vecs(route)).furthest(vecs(points))
}

const EYES: Vector3 = Vector3::new(0.0, 1.6, 0.0);

/// Whether anybody standing at `players` has a clear line to somebody standing at `point`.
/// False without a world to ask.
fn seen(world: Option<&Gd<World3D>>, players: &[Vector3], point: Vector3) -> bool {
    let Some(mut space) = world.and_then(|w| w.clone().get_direct_space_state()) else {
        return false;
    };
    players.iter().any(|&eye| {
        PhysicsRayQueryParameters3D::create(eye + EYES, point + EYES)
            .is_some_and(|ray| space.intersect_ray(&ray).is_empty())
    })
}

/// The sites' columns, [allowed (bytes), least, most (doubles), sight (0 any, 1 hidden, 2 visible), weight].
fn sites_of(columns: &VarArray) -> Option<Vec<Site>> {
    if columns.is_empty() {
        return Some(Vec::new());
    }
    let numbers = |i: usize| columns.get(i)?.try_to::<PackedFloat64Array>().ok();
    let allowed = columns.get(0)?.try_to::<PackedByteArray>().ok()?;
    let (least, most, weight) = (numbers(1)?, numbers(2)?, numbers(4)?);
    let sight = columns.get(3)?.try_to::<PackedByteArray>().ok()?;
    let row = |i: usize| {
        Some(Site {
            allowed: allowed.get(i)? != 0,
            min_distance: least.get(i)?,
            max_distance: most.get(i)?,
            sight: match sight.get(i)? {
                0 => Sight::Any,
                2 => Sight::Visible,
                _ => Sight::Hidden,
            },
            weight: weight.get(i)?,
        })
    };
    (0..allowed.len()).map(row).collect()
}

/// Where an NPC of gs-npc's is, in the plane gs-npc measures in.
fn place_of(npc: &Gd<Object>, keys: &Keys) -> Vector3 {
    let Some(node) = held::<Node>(npc, &keys.node) else {
        return Vector3::ZERO;
    };
    match node.try_cast::<Node3D>() {
        Ok(body) => body.get_global_position(),
        Err(node) => node.try_cast::<Node2D>().map_or(Vector3::ZERO, |body| {
            let at = body.get_global_position();
            Vector3::new(at.x, 0.0, at.y)
        }),
    }
}

static SCORING: Stock = Stock::new(
    "gs_npc_director.gd",
    &[
        "_spawn_score",
        "_distance_to_nearest_player",
        "_best_scored",
        "_is_visible_to_any_player",
    ],
);

pub(crate) static FLOW: Stock = Stock::new(
    "gs_npc_director_flow.gd",
    &["flow_of", "has_route", "set_route"],
);

/// The first of `rank`'s points whose sight rule passes, or -1.
fn pick(
    route: &PackedVector3Array,
    points: &PackedVector3Array,
    players: &PackedVector3Array,
    want: &Want,
    hidden: bool,
    sites: &[Site],
    world: Option<&Gd<World3D>>,
) -> i64 {
    let route = vecs(route);
    let route = Route::new(&route);
    let spots = points.as_slice();
    let eyes = players.as_slice();
    let passes = |&i: &usize| match sites.get(i).map_or(Sight::Any, |s| s.sight) {
        Sight::Any => !hidden || !seen(world, eyes, spots[i]),
        Sight::Hidden => !seen(world, eyes, spots[i]),
        Sight::Visible => seen(world, eyes, spots[i]),
    };
    director::rank(&route, &vecs(points), &vecs(players), want, sites)
        .into_iter()
        .find(passes)
        .map_or(-1, |i| i as i64)
}

fn object(value: &Variant) -> Option<Gd<Object>> {
    value.try_to::<Option<Gd<Object>>>().ok().flatten()
}

fn points_of(value: &Variant) -> PackedVector3Array {
    value.try_to().unwrap_or_default()
}

/// A GDScript int or float.
fn number(value: &Variant, fallback: f64) -> f64 {
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(fallback)
}

fn world_of(spawner: &Variant) -> Option<Gd<World3D>> {
    let spawner = spawner.try_to::<Option<Gd<Node>>>().ok().flatten()?;
    spawner.get_viewport()?.get_world_3d()
}

/// A site is a dictionary or any object with these properties.
fn site_get(site: &Variant, key: &str, fallback: Variant) -> Variant {
    if let Ok(site) = site.try_to::<AnyDictionary>() {
        return crate::any_dict::read(site).get(key).unwrap_or(fallback);
    }
    match object(site) {
        Some(site) => {
            let value = site.get(key);
            if value.is_nil() { fallback } else { value }
        }
        None => fallback,
    }
}

/// What a site is judged against, read off the director once per choice.
struct Gate {
    phase: &'static str,
    alive: Option<Callable>,
    filter: Option<Callable>,
}

impl Gate {
    fn of(director: &Gd<Object>) -> Self {
        let callable = |name: &str| {
            let value = director.get(name).try_to::<Callable>().ok();
            value.filter(Callable::is_valid)
        };
        Self {
            // `GSNpcDirector.Phase`, in its order.
            phase: match director.get("_phase").try_to::<i64>().unwrap_or(0) {
                0 => "build_up",
                1 => "sustain",
                2 => "fade",
                _ => "relax",
            },
            alive: callable("site_alive_fn"),
            filter: callable("site_filter"),
        }
    }
}

fn allowed(gate: &Gate, site: &Variant) -> bool {
    if !site_get(site, "enabled", true.to_variant()).booleanize()
        || number(&site_get(site, "weight", 1.0.to_variant()), 1.0) <= 0.0
    {
        return false;
    }
    if let Ok(phases) = site_get(site, "phases", Variant::nil()).try_to::<AnyArray>()
        && !phases.is_empty()
        && !phases
            .iter_shared()
            .any(|p| p.stringify().to_string().to_lowercase() == gate.phase)
    {
        return false;
    }
    let cap = number(&site_get(site, "max_alive", 0.to_variant()), 0.0) as i64;
    if cap > 0
        && let Some(alive) = &gate.alive
        && number(&alive.call(std::slice::from_ref(site)), 0.0) as i64 >= cap
    {
        return false;
    }
    gate.filter.as_ref().is_none_or(|filter| {
        let at = site_get(site, "position", Vector3::ZERO.to_variant());
        filter.call(&[site.clone(), at]).booleanize()
    })
}

/// The director's authored sites, as `rank` takes them.
fn authored(director: &Gd<Object>) -> Vec<Site> {
    let Ok(sites) = director.get("_sites").try_to::<AnyArray>() else {
        return Vec::new();
    };
    let gate = Gate::of(director);
    let row = |site: Variant| {
        let metres = |key: &str| number(&site_get(&site, key, 0.0.to_variant()), 0.0);
        let sight = site_get(&site, "sight", "any".to_variant());
        Site {
            allowed: allowed(&gate, &site),
            min_distance: metres("min_player_distance"),
            max_distance: metres("max_player_distance"),
            sight: match sight.stringify().to_string().as_str() {
                "any" => Sight::Any,
                "visible_to_players" => Sight::Visible,
                _ => Sight::Hidden,
            },
            weight: number(&site_get(&site, "weight", 1.0.to_variant()), 1.0),
        }
    };
    sites.iter_shared().map(row).collect()
}

/// The point `director` spawns at, or -1: the route, the rules and the sites read off it.
pub(crate) fn choose_from(
    director: &Gd<Object>,
    players: &PackedVector3Array,
    party: f64,
    use_sites: bool,
    allow_behind: bool,
    ahead_of: f64,
) -> i64 {
    let Some(rules) = object(&director.get("rules")) else {
        return -1;
    };
    let want = Want {
        min_distance: number(&rules.get("spawn_min_distance"), 0.0),
        max_distance: number(&rules.get("spawn_max_distance"), 0.0),
        party,
        allow_behind,
        ahead_of,
    };
    let route = object(&director.get("flow")).map_or_else(PackedVector3Array::new, |flow| {
        points_of(&flow.get("points"))
    });
    let sites = if use_sites {
        authored(director)
    } else {
        Vec::new()
    };
    pick(
        &route,
        &points_of(&director.get("spawn_points")),
        players,
        &want,
        rules.get("spawn_out_of_sight").booleanize(),
        &sites,
        world_of(&director.get("spawner")).as_ref(),
    )
}

impl GSSimNpcDirector {
    /// Whether `director` or its flow overrides a scoring hook.
    pub(crate) fn scripted(director: &Gd<Object>) -> bool {
        SCORING.own(director) != 0
            || object(&director.get("flow")).is_some_and(|flow| FLOW.own(&flow) != 0)
    }
}

/// The director's geometry over whole lists of points.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcDirector {}

#[godot_api]
impl GSSimNpcDirector {
    /// The point to spawn at, or -1: `rank` with the level's sites, then sight from every player down the
    /// list until one passes. `want` is `rank`'s five and whether a point must be out of sight; `sites` is
    /// `sites_of`'s columns, or empty.
    #[func]
    fn choose(
        &self,
        route: PackedVector3Array,
        points: PackedVector3Array,
        players: PackedVector3Array,
        want: PackedFloat64Array,
        sites: VarArray,
        world: Option<Gd<World3D>>,
    ) -> i64 {
        crate::calls::hit("GSSimNpcDirector.choose");
        let &[min_distance, max_distance, party, ahead_of, behind, hidden] = want.as_slice() else {
            godot_error!(
                "GSSimNpcDirector.choose: want holds {} numbers, not 6",
                want.len()
            );
            return -1;
        };
        let Some(sites) = sites_of(&sites) else {
            godot_error!("GSSimNpcDirector.choose: the sites' columns do not fit");
            return -1;
        };
        let want = Want {
            min_distance,
            max_distance,
            party,
            allow_behind: behind > 0.0,
            ahead_of,
        };
        pick(
            &route,
            &points,
            &players,
            &want,
            hidden > 0.0,
            &sites,
            world.as_ref(),
        )
    }

    /// The point `director` (a `GSNpcDirector`) spawns at, or -1: [method choose] with the route, the rules, the
    /// scan and the sites read off the director itself.
    #[func]
    fn choose_for(
        &self,
        director: Gd<Object>,
        use_sites: bool,
        allow_behind: bool,
        ahead_of: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNpcDirector.choose_for");
        choose_from(
            &director,
            &points_of(&director.get("_scan_positions")),
            number(&director.get("_scan_party"), 0.0),
            use_sites,
            allow_behind,
            ahead_of,
        )
    }

    /// Whether `site` is allowed in `director`'s current phase and by its cap and filter. Distance and sight are
    /// the caller's, because sight costs a ray.
    #[func]
    fn allows(&self, director: Gd<Object>, site: Variant) -> bool {
        crate::calls::hit("GSSimNpcDirector.allows");
        allowed(&Gate::of(&director), &site)
    }

    /// Whether `flow`'s class overrides a hook of `GSNpcDirectorFlow`, so it must be asked in script.
    #[func]
    fn flow_overridden(&self, flow: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimNpcDirector.flow_overridden");
        flow.is_some_and(|flow| FLOW.own(&flow) != 0)
    }

    /// Whether the director or its flow overrides a scoring hook, so the spawn choice stays in script.
    #[func]
    fn scoring_overridden(&self, director: Gd<Object>) -> bool {
        crate::calls::hit("GSSimNpcDirector.scoring_overridden");
        Self::scripted(&director)
    }

    /// `sees` in the world `spawner` is in.
    #[func]
    fn sees_from(
        &self,
        spawner: Option<Gd<Node>>,
        players: PackedVector3Array,
        point: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimNpcDirector.sees_from");
        let world = spawner
            .and_then(|s| s.get_viewport())
            .and_then(|v| v.get_world_3d());
        seen(world.as_ref(), players.as_slice(), point)
    }

    /// `flow_of` for one point.
    #[func]
    fn flow(&self, route: PackedVector3Array, point: Vector3) -> f64 {
        crate::calls::hit("GSSimNpcDirector.flow");
        Route::new(&vecs(&route)).flow_of(Vec3::new(point.x, point.y, point.z))
    }

    /// Whether any player has a clear line to `point`, eye to eye.
    #[func]
    fn sees(
        &self,
        world: Option<Gd<World3D>>,
        players: PackedVector3Array,
        point: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimNpcDirector.sees");
        seen(world.as_ref(), players.as_slice(), point)
    }

    /// The director's own living NPCs that chase nobody, as [ids, positions].
    #[func]
    fn idle(&self, spawner: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimNpcDirector.idle");
        let (ids, places) = resting(&spawner);
        let ids = PackedInt64Array::from(ids);
        let places = PackedVector3Array::from(places);
        varray![&ids, &places]
    }

    /// The ids of [method idle]'s NPCs whose flow along [param route] is below [param behind_of].
    #[func]
    fn left_behind(
        &self,
        spawner: Gd<Object>,
        route: PackedVector3Array,
        behind_of: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimNpcDirector.left_behind");
        let (ids, places) = resting(&spawner);
        let points = vecs(&route);
        let route = Route::new(&points);
        let behind = |p: &Vector3| route.flow_of(Vec3::new(p.x, p.y, p.z)) < behind_of;
        let kept = ids.into_iter().zip(places).filter(|(_, p)| behind(p));
        kept.map(|(id, _)| id).collect()
    }

    /// `flow_of` for each of [param points] along [param route].
    #[func]
    fn flows(&self, route: PackedVector3Array, points: PackedVector3Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimNpcDirector.flows");
        route_flow(&route, points.as_slice())
    }

    /// The largest flow among [param points], 0 with none.
    #[func]
    fn furthest(&self, route: PackedVector3Array, points: PackedVector3Array) -> f64 {
        crate::calls::hit("GSSimNpcDirector.furthest");
        route_furthest(&route, &points)
    }

    /// The indices of the [param points] a spawn may use before sight is asked, best first.
    /// [param want] is the least and greatest player distance, the party's flow, the flow wanted
    /// most, and above 0 to allow points behind the party.
    #[func]
    fn rank(
        &self,
        route: PackedVector3Array,
        points: PackedVector3Array,
        players: PackedVector3Array,
        want: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcDirector.rank");
        let &[min_distance, max_distance, party, ahead_of, behind] = want.as_slice() else {
            godot_error!(
                "GSSimNpcDirector.rank: want holds {} numbers, not 5",
                want.len()
            );
            return PackedInt32Array::new();
        };
        let want = Want {
            min_distance,
            max_distance,
            party,
            allow_behind: behind > 0.0,
            ahead_of,
        };
        let route = vecs(&route);
        director::rank(
            &Route::new(&route),
            &vecs(&points),
            &vecs(&players),
            &want,
            &[],
        )
        .into_iter()
        .map(|i| i as i32)
        .collect()
    }

    /// [param points] without those nearer than [param spacing] to one already kept.
    #[func]
    fn thin(&self, points: PackedVector3Array, spacing: f64) -> PackedVector3Array {
        crate::calls::hit("GSSimNpcDirector.thin");
        director::thin(&vecs(&points), spacing * spacing)
            .into_iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }
}
