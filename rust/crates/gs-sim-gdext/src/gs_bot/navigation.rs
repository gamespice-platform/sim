//! Stock bot navigation queries. The bake supplies the polygon index and route mesh; the engine
//! answers queries on a mesh with custom links or without a completed native route index.
use crate::names::{held, read, read_dict, write};
use crate::navpoly::GSSimNavPoly;
use crate::navroute::GSSimNavRoute;
use crate::stock::Stock;
use godot::classes::{
    Engine, NavigationMesh, NavigationPathQueryParameters3D, NavigationPathQueryResult3D,
    NavigationServer3D,
};
use godot::prelude::*;

type Nav = Gd<Object>;
static CORE: Stock = Stock::new(
    "gs_bot_nav_core.gd",
    &[
        "path",
        "route",
        "route_as",
        "joined",
        "closest",
        "is_ready",
        "_ask_server",
        "_island_near",
        "island_at",
        "random_point",
    ],
);
static POLYS: Stock = Stock::new(
    "gs_bot_nav_polys.gd",
    &["snap", "snap_within_metre", "polygon_at"],
);
static ROUTES: Stock = Stock::new(
    "gs_bot_nav_routes.gd",
    &["route_waits", "_count_search", "_route_search"],
);

static BAKED: Stock = Stock::new("gs_bot_nav_core.gd", &["is_baked"]);
static PREPARING: Stock = Stock::new("gs_bot_nav.gd", &["_preparing"]);

fn custom(nav: &Nav, mask: u32) -> bool {
    !CORE.extends(nav) || CORE.own(nav) & mask != 0
}

pub(super) fn mesh(nav: &Nav) -> Option<Gd<NavigationMesh>> {
    held(nav, &"mesh".into())
}
pub(super) fn map(nav: &Nav) -> Option<Rid> {
    nav.get("_map").try_to().ok()
}

pub(crate) fn ready(nav: &Nav) -> bool {
    if custom(nav, 32) {
        return nav.clone().call("is_ready", &[]).booleanize();
    }
    if nav.get("held").booleanize() || nav.get("_settling").booleanize() {
        return false;
    }
    live(nav)
}

/// `GSBotNav.is_baked`: a mesh with ground on it, on a map.
pub(crate) fn baked(nav: &Nav) -> bool {
    if !BAKED.extends(nav) || BAKED.own(nav) != 0 {
        return nav.clone().call("is_baked", &[]).booleanize();
    }
    map(nav).is_some_and(|map| map.is_valid())
        && mesh(nav).is_some()
        && read::<f64>(nav, &"_total_area".into()) > 0.0
}

/// `GSBotNav._preparing`: this bake's islands and polygon grid are still being worked out.
pub(crate) fn preparing(nav: &Nav) -> bool {
    if !PREPARING.extends(nav) || PREPARING.own(nav) != 0 {
        return nav.clone().call("_preparing", &[]).booleanize();
    }
    let Some(prep) = held::<Object>(nav, &"_prep".into()) else {
        return false;
    };
    if prep.get("_done").booleanize() {
        return false;
    }
    let Some(mesh) = mesh(nav) else {
        return false;
    };
    let size = Vector2i::new(mesh.get_vertices().len() as i32, mesh.get_polygon_count());
    prep.get("mesh") == mesh.to_variant()
        && prep.get("generation") == nav.get("_generation")
        && read::<Vector2i>(&prep, &"_size".into()) == size
}

pub(super) fn live(nav: &Nav) -> bool {
    if nav.get("_synced").booleanize() {
        return true;
    }
    let (Some(mesh), Some(map)) = (mesh(nav), map(nav)) else {
        return false;
    };
    if !map.is_valid() || read::<f64>(nav, &"_total_area".into()) <= 0.0 {
        return false;
    }
    let mut server = NavigationServer3D::singleton();
    if server.map_get_iteration_id(map) == 0 || mesh.get_polygon_count() == 0 {
        return false;
    }
    let Some(index) = mesh.get_polygon(0).get(0) else {
        return false;
    };
    let Some(at) = mesh.get_vertices().get(index as usize) else {
        return false;
    };
    let synced = server.map_get_closest_point_owner(map, at).to_variant() == nav.get("_region");
    if synced {
        write(&mut nav.clone(), &"_synced".into(), true);
        // a bake taken in on the server's threads goes back to synchronous updates once it is in
        server.map_set_use_async_iterations(map, false);
        if let Ok(region) = nav.get("_region").try_to::<Rid>() {
            server.region_set_use_async_iterations(region, false);
        }
    }
    synced
}

pub(crate) fn route_mesh(nav: &Nav) -> Option<Gd<GSSimNavRoute>> {
    if ROUTES.own(nav) & 4 != 0 {
        return nav.clone().call("_route_search", &[]).try_to().ok();
    }
    if nav.get("_links_changed").booleanize() {
        return None;
    }
    held(nav, &"_routes".into())
}

pub(super) fn index(nav: &Nav) -> Option<Gd<GSSimNavPoly>> {
    let mesh = mesh(nav)?;
    let grid = read::<Vector2i>(nav, &"_poly_grid_for".into());
    if grid.y != mesh.get_polygon_count() || grid.x != mesh.get_vertices().len() as i32 {
        return None;
    }
    held(nav, &"_poly_index".into())
}

pub(crate) fn waits(nav: &Nav) -> bool {
    if !ROUTES.extends(nav) || ROUTES.own(nav) & 1 != 0 {
        return nav.clone().call("route_waits", &[]).booleanize();
    }
    let limit = read::<i64>(nav, &"searches_per_tick".into());
    limit > 0
        && read::<i64>(nav, &"_searches".into()) >= limit
        && read::<i64>(nav, &"_search_tick".into())
            == Engine::singleton().get_physics_frames() as i64
}

fn count(nav: &Nav) {
    if ROUTES.own(nav) & 2 != 0 {
        nav.clone().call("_count_search", &[]);
        return;
    }
    let frame = Engine::singleton().get_physics_frames() as i64;
    let mut node = nav.clone();
    let n = if read::<i64>(nav, &"_search_tick".into()) == frame {
        read::<i64>(nav, &"_searches".into())
    } else {
        write(&mut node, &"_search_tick".into(), frame);
        0
    };
    write(&mut node, &"_searches".into(), n + 1);
}

pub(crate) fn closest(nav: &Nav, at: Vector3) -> Vector3 {
    if custom(nav, 16) {
        return nav
            .clone()
            .call("closest", &[at.to_variant()])
            .try_to()
            .unwrap_or(at);
    }
    if !ready(nav) {
        return at;
    }
    snap(nav, at)
}

pub(super) fn snap(nav: &Nav, at: Vector3) -> Vector3 {
    if POLYS.own(nav) & 3 != 0 {
        return nav
            .clone()
            .call("snap", &[at.to_variant()])
            .try_to()
            .unwrap_or(at);
    }
    if nav.get("grid_snap").booleanize()
        && let Some(index) = index(nav)
    {
        let near = index.bind().closest(at);
        if near.is_finite() {
            return near;
        }
    }
    map(nav).map_or(at, |map| {
        NavigationServer3D::singleton().map_get_closest_point(map, at)
    })
}

pub(super) fn island(nav: &Nav, at: Vector3) -> i64 {
    island_of(nav, snap(nav, at), at)
}

/// The island under `near`; an overriding script is asked about `at`, the point before it was snapped.
fn island_of(nav: &Nav, near: Vector3, at: Vector3) -> i64 {
    if custom(nav, 128) && nav.has_method("_island_near") {
        return nav
            .clone()
            .call("_island_near", &[at.to_variant()])
            .try_to_relaxed()
            .unwrap_or(-1);
    }
    let at = near;
    // An overridden `island_at` or `polygon_at` answers through the script's `island_at`.
    let overridden = custom(nav, 256) || POLYS.own(nav) & 4 != 0;
    let Some(index) = index(nav).filter(|_| !overridden) else {
        return nav
            .clone()
            .call("island_at", &[at.to_variant(), 1.0f64.to_variant()])
            .try_to_relaxed()
            .unwrap_or(-1);
    };
    let polygon = index.bind().polygon_at(at, 1.0);
    if polygon < 0 {
        return -1;
    }
    let islands: PackedInt32Array = read(nav, &"_island_of".into());
    islands.get(polygon as usize).map_or(-1, i64::from)
}

pub(crate) fn joined(nav: &Nav, from: Vector3, to: Vector3) -> bool {
    if custom(nav, 8) {
        return nav
            .clone()
            .call("joined", &[from.to_variant(), to.to_variant()])
            .booleanize();
    }
    if mesh(nav).is_none() {
        return true;
    }
    if let Some(prep) = held::<Object>(nav, &"_prep".into())
        && !prep.get("_done").booleanize()
        && prep.get("mesh") == nav.get("mesh")
        && prep.get("generation") == nav.get("_generation")
    {
        return false;
    }
    if let Some(routes) = route_mesh(nav)
        && ready(nav)
    {
        return routes.bind().joined(from, to);
    }
    // snapped only when ready: a map still held answers for the points as they are
    let ends = if ready(nav) {
        [snap(nav, from), snap(nav, to)]
    } else {
        [from, to]
    };
    let a = island_of(nav, ends[0], from);
    let b = island_of(nav, ends[1], to);
    if a < 0 || b < 0 {
        return false;
    }
    if a == b {
        return true;
    }
    if nav.get("_ride_graph").is_nil() {
        nav.clone().call("_rides_between_islands", &[]);
    }
    read_dict(nav, &"_ride_reach".into())
        .get(&a.to_variant())
        .and_then(|v| v.try_to::<PackedByteArray>().ok())
        .is_some_and(|reach| reach.get(b as usize) == Some(1))
}

fn server(nav: &Nav, from: Vector3, to: Vector3, flags: i64) -> Gd<NavigationPathQueryResult3D> {
    if custom(nav, 64)
        && nav.has_method("_ask_server")
        && let Ok(result) = nav
            .clone()
            .call(
                "_ask_server",
                &[from.to_variant(), to.to_variant(), flags.to_variant()],
            )
            .try_to()
    {
        return result;
    }
    let result = NavigationPathQueryResult3D::new_gd();
    let Some(map) = map(nav) else { return result };
    let mut query = NavigationPathQueryParameters3D::new_gd();
    query.set_map(map);
    query.set_start_position(from);
    query.set_target_position(to);
    query.set("metadata_flags", &flags.to_variant());
    if mesh(nav).is_some_and(|m| m.get_polygon_count() > 4096) && joined(nav, from, to) {
        query.set("path_search_max_polygons", &0i64.to_variant());
    }
    NavigationServer3D::singleton().query_path(&query, &result);
    result
}

pub(crate) fn path(nav: &Nav, from: Vector3, to: Vector3) -> PackedVector3Array {
    if custom(nav, 1) {
        return nav
            .clone()
            .call("path", &[from.to_variant(), to.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    if !ready(nav) {
        return PackedVector3Array::new();
    }
    count(nav);
    if let Some(routes) = route_mesh(nav) {
        let points = routes.bind().path(from, to);
        if !points.is_empty() {
            return points;
        }
    }
    server(nav, from, to, 0).get_path()
}

pub(crate) fn route(nav: &Nav, from: Vector3, to: Vector3, side: Option<i64>) -> VarDictionary {
    let ends = [from.to_variant(), to.to_variant()];
    if let Some(side) = side {
        if custom(nav, 4) {
            return nav
                .clone()
                .call(
                    "route_as",
                    &[ends[0].clone(), ends[1].clone(), side.to_variant()],
                )
                .try_to()
                .unwrap_or_default();
        }
        if read_dict(nav, &"_kept".into()).contains_key(&side.to_variant())
            && ready(nav)
            && let Some(routes) = route_mesh(nav)
        {
            count(nav);
            let way = routes.bind().way_from(from, to, side as i32);
            if !way.is_empty() {
                return way;
            }
        }
    }
    if custom(nav, 2) {
        return nav
            .clone()
            .call("route", &ends)
            .try_to()
            .unwrap_or_default();
    }
    let mut points = PackedVector3Array::new();
    let mut rides = PackedInt32Array::new();
    if ready(nav) {
        count(nav);
        if let Some(routes) = route_mesh(nav) {
            let way = routes.bind().way_from(from, to, i32::MIN);
            if !way.is_empty() {
                return way;
            }
        }
        let result = server(nav, closest(nav, from), to, 3);
        points = result.get_path();
        let types = result.get_path_types();
        let rids = result.get_path_rids();
        let links = read_dict(nav, &"_ride_of_link".into());
        let mut last = -1;
        for i in 0..points.len() {
            let mark = if types.get(i) == Some(1) {
                rids.get(i)
                    .and_then(|rid| links.get(&rid.to_variant()))
                    .and_then(|v| v.try_to_relaxed::<i32>().ok())
                    .unwrap_or(-1)
            } else {
                -1
            };
            rides.push(if mark == last { -1 } else { mark });
            last = mark;
        }
    }
    let mut result = VarDictionary::new();
    result.set("points", &points);
    result.set("rides", &rides);
    result
}

/// A point on the mesh drawn from `stream`, by name when the nav has its own.
pub(crate) fn random_point(nav: &mut Nav, stream: &Variant) -> Option<Vector3> {
    if custom(nav, 512) {
        return nav
            .call("random_point", std::slice::from_ref(stream))
            .try_to()
            .ok();
    }
    Some(drawn(nav, &mut stream.try_to::<Nav>().ok()?))
}

/// A triangle by area, then a point in it; ZERO before a bake.
fn drawn(nav: &Nav, stream: &mut Nav) -> Vector3 {
    use crate::random::next_unit;
    let area = crate::game_frame::num(nav, "_total_area");
    let areas = nav
        .get("_areas")
        .try_to::<PackedFloat32Array>()
        .unwrap_or_default();
    let mapped = map(nav).is_some_and(|map| map.is_valid());
    let (Some(mesh), true) = (mesh(nav), mapped && area > 0. && !areas.is_empty()) else {
        return Vector3::ZERO;
    };
    let pick = next_unit(stream) * area;
    let polygon = areas
        .as_slice()
        .partition_point(|&a| f64::from(a) < pick)
        .min(areas.len() - 1);
    let poly = mesh.get_polygon(polygon as i32);
    let vertices = mesh.get_vertices();
    let fans = poly.len().saturating_sub(2).max(1);
    let fan = 1 + ((next_unit(stream) * fans as f64) as usize).min(fans - 1);
    let corner = |i: usize| {
        poly.get(i.min(poly.len().saturating_sub(1)))
            .and_then(|v| vertices.get(v as usize))
            .unwrap_or_default()
    };
    let (a, b, c) = (corner(0), corner(fan), corner(fan + 1));
    let (mut u, mut v) = (next_unit(stream), next_unit(stream));
    if u + v > 1. {
        u = 1. - u;
        v = 1. - v;
    }
    a + (b - a) * u as f32 + (c - a) * v as f32
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBotNavigation {}

#[godot_api]
impl GSSimBotNavigation {
    #[func]
    fn spread_points(nav: Nav, count: i64, mut stream: Nav, min_gap: f64) -> PackedVector3Array {
        super::spread::spread(&nav, count.max(0) as usize, min_gap as f32, || {
            crate::random::next_unit(&mut stream)
        })
    }
    #[func]
    fn random_point(nav: Nav, mut stream: Nav) -> Vector3 {
        drawn(&nav, &mut stream)
    }
    #[func]
    fn waits(nav: Nav) -> bool {
        let _entered = crate::stock::entered(&nav, "route_waits");
        waits(&nav)
    }
    #[func]
    fn live(nav: Nav) -> bool {
        live(&nav)
    }
    #[func]
    fn ready(nav: Nav) -> bool {
        let _entered = crate::stock::entered(&nav, "is_ready");
        ready(&nav)
    }
    #[func]
    fn closest(nav: Nav, at: Vector3) -> Vector3 {
        let _entered = crate::stock::entered(&nav, "closest");
        closest(&nav, at)
    }
    #[func]
    fn joined(nav: Nav, from: Vector3, to: Vector3) -> bool {
        let _entered = crate::stock::entered(&nav, "joined");
        joined(&nav, from, to)
    }
    #[func]
    fn path(nav: Nav, from: Vector3, to: Vector3) -> PackedVector3Array {
        let _entered = crate::stock::entered(&nav, "path");
        path(&nav, from, to)
    }
    #[func]
    fn route(nav: Nav, from: Vector3, to: Vector3, side: Variant) -> VarDictionary {
        let hook = if side.is_nil() {
            "route"
        } else {
            "route_as"
        };
        let _entered = crate::stock::entered(&nav, hook);
        route(&nav, from, to, side.try_to().ok())
    }
}
