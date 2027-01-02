//! Frame-budgeted navigation joins. Keep the mesh held until the server has
//! incorporated all edges, and publish the same links to the native search.
use super::{nav_edges::GSSimBotNavEdges, nav_prep::GSSimBotNavPrep, navigation};
use crate::{
    game_frame::{float, obj},
    navroute::GSSimNavRoute,
    stock::Stock,
};
use godot::classes::{NavigationMesh, NavigationServer3D, Time};
use godot::prelude::*;
type Obj = Gd<Object>;
type Rows = Array<VarDictionary>;
fn int(o: &Obj, field: &str) -> i64 {
    o.get(field).try_to().unwrap_or_default()
}
fn flag(o: &Obj, field: &str) -> bool {
    o.get(field).booleanize()
}
fn set(o: &mut Obj, field: &str, value: impl ToGodot) {
    o.set(field, &value.to_variant())
}
fn rows(o: &Obj, name: &str) -> Rows {
    o.get(name).try_to().unwrap_or_default()
}
fn past(until: i64) -> bool {
    until > 0 && Time::singleton().get_ticks_usec() as i64 >= until
}
fn map(nav: &Obj) -> Rid {
    nav.get("_map").try_to().unwrap_or(Rid::Invalid)
}
fn point(row: &VarDictionary, field: &str) -> Vector3 {
    row.get_or_nil(field).try_to().unwrap_or_default()
}
fn number(row: &VarDictionary, field: &str) -> i64 {
    row.get_or_nil(field).try_to_relaxed().unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBotJoin {}

#[godot_api]
impl GSSimBotJoin {
    #[func]
    fn entry(nav: Obj, bounds: Aabb, slack: f64) -> Vector3 {
        entry(&nav, bounds, slack as f32)
    }
    #[func]
    fn step(mut links: Obj, mut nav: Obj, until_usec: i64) -> bool {
        step(&mut links, &mut nav, until_usec)
    }
    #[func]
    fn pending(mut nav: Obj, background: bool) {
        pending(&mut nav, background)
    }
    #[func]
    fn sync(mut nav: Obj, background: bool) {
        sync(&mut nav, background)
    }
    #[func]
    fn resolve(mut nav: Obj, until_usec: i64) -> bool {
        resolve(&mut nav, until_usec)
    }
    #[func]
    fn landed(mut nav: Obj) {
        landed(&mut nav)
    }
    #[func]
    fn settled(mut nav: Obj) -> bool {
        settled(&mut nav)
    }
    #[func]
    fn step_edges(mut nav: Obj, mut job: VarDictionary, until_usec: i64) -> bool {
        step_edges(&mut nav, &mut job, until_usec)
    }
    #[func]
    fn prepare(mut nav: Obj, mut prep: Obj, until_usec: i64) -> bool {
        prepare(&mut nav, &mut prep, until_usec)
    }
}

fn prepare(nav: &mut Obj, prep: &mut Obj, until: i64) -> bool {
    if flag(prep, "_done") {
        return true;
    }
    let native = prep.get("_prep").try_to::<Gd<GSSimBotNavPrep>>().ok();
    if let Some(mut native) = native.clone()
        && !native.bind_mut().step(256, until)
    {
        return false;
    }
    set(prep, "_done", true);
    nav.set("_poly_grid_for", &prep.get("_size"));
    let Some(native) = native else {
        return true;
    };
    let prep_rows = native.bind();
    let polys = prep_rows.polys();
    let offsets = prep_rows.offsets();
    set(prep, "polys", polys.clone());
    set(prep, "offsets", offsets.clone());
    set(prep, "uses", prep_rows.uses());
    set(prep, "roots", prep_rows.roots());
    set(nav, "_islands", prep_rows.islands());
    set(nav, "_island_of", prep_rows.island_of());
    set(nav, "_poly_index", prep_rows.index());
    let vertices = prep_rows.vertices();
    drop(prep_rows);
    prep.set("_prep", &Variant::nil());
    build_routes(nav, vertices, polys, offsets);
    true
}

fn build_routes(
    nav: &mut Obj,
    vertices: PackedVector3Array,
    polys: PackedInt32Array,
    offsets: PackedInt32Array,
) {
    static ROUTES: Stock = Stock::new(
        "gs_bot_nav.gd",
        &[
            "_link",
            "_unlink_all",
            "_sync_map",
            "_take_in",
            "_native_routes_build",
            "closest",
            "snap",
            "joined",
            "islands",
            "island_at",
        ],
    );
    nav.set("_routes", &Variant::nil());
    let map = map(nav);
    if !map.is_valid() || ROUTES.own(nav) != 0 {
        return;
    }
    let server = NavigationServer3D::singleton();
    let mut search = GSSimNavRoute::new_gd();
    if !search.bind_mut().begin(
        vertices,
        polys,
        offsets,
        server.map_get_cell_size(map) as f64,
        server.map_get_cell_height(map) as f64,
        server.map_get_merge_rasterizer_cell_scale(map) as f64,
    ) {
        return;
    }
    set(nav, "_routes", search.clone());
    set(nav, "_links_changed", true);
    landed(nav);
    for (side, boxes) in crate::any_dict::element(&nav.get("_kept")).iter_shared() {
        let mut lows = PackedVector3Array::new();
        let mut highs = PackedVector3Array::new();
        for bounds in boxes
            .try_to::<Array<Aabb>>()
            .unwrap_or_default()
            .iter_shared()
        {
            lows.push(bounds.position);
            highs.push(bounds.position + bounds.size);
        }
        search
            .bind_mut()
            .avoid(side.try_to().unwrap_or_default(), lows, highs);
    }
}

fn landed(nav: &mut Obj) {
    if !flag(nav, "_links_changed") {
        return;
    }
    let Ok(mut search) = nav.get("_routes").try_to::<Gd<GSSimNavRoute>>() else {
        return;
    };
    let mut starts = PackedVector3Array::new();
    let mut ends = PackedVector3Array::new();
    let mut ids = PackedInt32Array::new();
    let mut costs = PackedFloat32Array::new();
    for ride in rows(nav, "_rides").iter_shared() {
        if !ride
            .get_or_nil("rid")
            .try_to::<Rid>()
            .is_ok_and(|rid| rid.is_valid())
        {
            continue;
        }
        starts.push(point(&ride, "from"));
        ends.push(point(&ride, "to"));
        ids.push(number(&ride, "id") as i32);
        costs.push(float(&ride.get_or_nil("cost")) as f32);
    }
    if search.bind_mut().links(starts, ends, ids, costs) {
        set(nav, "_links_changed", false);
    } else {
        nav.set("_routes", &Variant::nil());
    }
}
pub(crate) fn settled(nav: &mut Obj) -> bool {
    if !flag(nav, "_settling") {
        return true;
    }
    let map = map(nav);
    if !map.is_valid() {
        set(nav, "_settling", false);
        return true;
    }
    let mut server = NavigationServer3D::singleton();
    let before = server.map_get_iteration_id(map);
    server.map_set_use_async_iterations(map, true);
    server.map_force_update(map);
    let now = server.map_get_iteration_id(map);
    if now == before && now as i64 == int(nav, "_settle_from") {
        if float(&nav.get("settle_give_up_sec")) <= 0.
            || (Time::singleton().get_ticks_msec() as i64) < int(nav, "_settle_until_msec")
        {
            return false;
        }
        godot_warn!("Bot navigation map update timed out at iteration {}", now);
    }
    set(nav, "_settling", false);
    set(nav, "_threads_on", now == before);
    if now != before {
        server.map_set_use_async_iterations(map, false);
        server.map_force_update(map);
    }
    static HOOK: Stock = Stock::new("gs_bot_nav.gd", &["_links_landed"]);
    if HOOK.own(nav) != 0 {
        nav.call("_links_landed", &[]);
    } else {
        landed(nav);
    }
    true
}

fn resolve(nav: &mut Obj, until: i64) -> bool {
    let mesh = nav.get("mesh");
    if mesh.is_nil() {
        return true;
    }
    let generation = int(nav, "_generation");
    let rides = rows(nav, "_rides");
    if mesh != nav.get("_ends_mesh") || generation != int(nav, "_ends_generation") {
        nav.set("_ends_mesh", &mesh);
        set(nav, "_ends_generation", generation);
        for mut ride in rides.iter_shared() {
            ride.remove("islands");
        }
    }
    let mut found = 0;
    for mut ride in rides.iter_shared() {
        if ride.contains_key("islands") {
            continue;
        }
        if found % 16 == 15 && past(until) {
            return false;
        }
        let island = |field| navigation::island(nav, point(&ride, field)) as i32;
        let pair = Vector2i::new(island("from"), island("to"));
        ride.set("islands", pair);
        found += 1;
    }
    true
}

pub(crate) fn add_ride(nav: &mut Obj, from: Vector3, to: Vector3, id: i64, cost: f64) {
    static HOOK: Stock = Stock::new("gs_bot_nav.gd", &["add_ride", "_link"]);
    if HOOK.own(nav) != 0 || !flag(nav, "held") && !flag(nav, "_batching") {
        nav.call(
            "add_ride",
            &[
                from.to_variant(),
                to.to_variant(),
                id.to_variant(),
                cost.to_variant(),
            ],
        );
        return;
    }
    let mut ride =
        vdict! {"id" => id,"from" => from,"to" => to,"cost" => cost,"rid" => Rid::Invalid};
    rows(nav, "_rides").push(&ride);
    nav.set("_ride_graph", &Variant::nil());
    let map = map(nav);
    if !map.is_valid() || flag(nav, "held") {
        return;
    }
    link(nav, &mut ride, map);
    set(nav, "_batch_dirty", true);
}

fn link(nav: &mut Obj, ride: &mut VarDictionary, map: Rid) {
    let from = point(ride, "from");
    let to = point(ride, "to");
    let cost = float(&ride.get_or_nil("cost"));
    let id = number(ride, "id");
    let mut server = NavigationServer3D::singleton();
    let link = server.link_create();
    server.link_set_map(link, map);
    server.link_set_bidirectional(link, false);
    server.link_set_start_position(link, from);
    server.link_set_end_position(link, to);
    server.link_set_travel_cost(link, cost as f32);
    ride.set("rid", link);
    crate::any_dict::element(&nav.get("_ride_of_link")).set(link, id);
    set(nav, "_links_changed", true);
}

pub(crate) fn ensure_polys(nav: &mut Obj) {
    if let Ok(mesh) = nav.get("mesh").try_to::<Gd<NavigationMesh>>() {
        prep_for(nav, &mesh, 0);
    }
}

fn prep_for(nav: &mut Obj, mesh: &Gd<NavigationMesh>, until: i64) -> Option<Obj> {
    let generation = int(nav, "_generation");
    let size = Vector2i::new(mesh.get_vertices().len() as i32, mesh.get_polygon_count());
    let prep = obj(nav, "_prep").filter(|p| {
        p.get("mesh") == mesh.to_variant()
            && int(p, "generation") == generation
            && p.get("_size") == size.to_variant()
    });
    let mut prep = prep.or_else(|| {
        let mut class = obj(nav, "_prep_type")?;
        let made = class
            .call("new", &[mesh.to_variant(), generation.to_variant()])
            .try_to::<Obj>()
            .ok()?;
        set(nav, "_prep", made.clone());
        Some(made)
    })?;
    prepare(nav, &mut prep, until).then_some(prep)
}

fn search(nav: &mut Obj, job: &mut VarDictionary, until: i64) -> Option<Gd<GSSimBotNavEdges>> {
    if let Some(search) = job.get("search") {
        return search.try_to().ok();
    }
    let mesh = nav.get("mesh").try_to::<Gd<NavigationMesh>>().ok()?;
    let prep = prep_for(nav, &mesh, until)?;
    let mut made = GSSimBotNavEdges::new_gd();
    let mut edges = made.bind_mut();
    edges.over(
        map(nav),
        nav.get("_poly_index").try_to().ok(),
        mesh.get_vertices(),
        prep.get("polys").try_to().ok()?,
        prep.get("offsets").try_to().ok()?,
        prep.get("uses").try_to().ok()?,
        nav.get("_island_of").try_to().ok()?,
    );
    let value = |field| float(&job.get_or_nil(field));
    let kind = job.get_or_nil("kind").stringify().to_string();
    let limit = number(job, "limit");
    match kind.as_str() {
        "stitches" => edges.begin_stitches(
            value("max_gap"),
            value("max_rise"),
            mesh.get_cell_height() as f64,
            limit,
        ),
        "lifts" => edges.begin_lifts(job.get_or_nil("rows").try_to().ok()?),
        _ => {
            let reaches = job
                .get_or_nil("reaches")
                .try_to::<VarArray>()
                .ok()?
                .iter_shared()
                .map(|v| float(&v))
                .collect();
            edges.begin_falls(
                reaches,
                value("min_drop"),
                value("max_drop"),
                value("spacing"),
                job.get_or_nil("other_island").booleanize(),
                limit,
            );
        }
    }
    drop(edges);
    job.set("search", &made);
    (!past(until)).then_some(made)
}
fn step_edges(nav: &mut Obj, job: &mut VarDictionary, until: i64) -> bool {
    if job.get_or_nil("done").booleanize() || number(job, "generation") != int(nav, "_generation") {
        job.set("done", true);
        return true;
    }
    let Some(mut search) = search(nav, job, until) else {
        return false;
    };
    let was = flag(nav, "_batching");
    set(nav, "_batching", true);
    let mut search = search.bind_mut();
    let finished = search.step(
        nav.get("_space_state").try_to().ok(),
        nav.get("see_through").try_to().unwrap_or_default(),
        until,
    );
    let edges = search.take();
    let first = number(job, "first_id");
    let mut id = first + number(job, "added");
    let cost = float(&job.get_or_nil("cost"));
    for endpoints in edges.as_slice().as_chunks::<2>().0 {
        add_ride(nav, endpoints[0], endpoints[1], id, cost);
        id += 1;
    }
    job.set("added", id - first);
    set(nav, "_batching", was);
    if finished {
        job.set("done", true);
        if !was {
            let map = map(nav);
            if flag(nav, "_batch_dirty") && map.is_valid() {
                NavigationServer3D::singleton().map_force_update(map);
            }
            set(nav, "_batch_dirty", false);
        }
    }
    finished
}

fn ladder_end(nav: &Obj, bounds: Aabb, y: f32, offsets: &[f32]) -> Vector3 {
    let center = bounds.position + bounds.size * 0.5;
    let along_x = bounds.size.x < bounds.size.z;
    let half = if along_x {
        bounds.size.x
    } else {
        bounds.size.z
    } * 0.5;
    let mut best = Vector3::INF;
    let mut distance = 0.5;
    for side in [-1., 1.] {
        for offset in offsets {
            let reach = side * (half + offset);
            let at = if along_x {
                Vector3::new(center.x + reach, y, center.z)
            } else {
                Vector3::new(center.x, y, center.z + reach)
            };
            let near = navigation::closest(nav, at);
            let d = Vector2::new(near.x - at.x, near.z - at.z).length();
            if d < distance && (near.y - y).abs() < 0.8 {
                best = near;
                distance = d;
            }
        }
    }
    best
}

fn ladder(nav: &mut Obj, mut row: VarDictionary, i: usize) -> bool {
    if row.contains_key("from") {
        return false;
    }
    let Ok(bounds) = row.get_or_nil("box").try_to::<Aabb>() else {
        return false;
    };
    let from = ladder_end(nav, bounds, bounds.position.y, &[0.5, 0.9]);
    let to = ladder_end(
        nav,
        bounds,
        bounds.position.y + bounds.size.y,
        &[0.4, 0.8, 1.2, 1.6],
    );
    if !from.is_finite() || !to.is_finite() || to.y - from.y < 1. {
        return false;
    }
    row.set("from", from);
    row.set("to", to);
    add_ride(nav, from, to, 5_000_000 + i as i64, 1.5);
    true
}

fn jobs(nav: &Obj, links: &Obj) -> Rows {
    let mut lifts = PackedVector3Array::new();
    for row in rows(links, "lifts").iter_shared() {
        lifts.push(point(&row, "top"));
        lifts.push(point(&row, "half"));
        lifts.push(Vector3::UP * float(&row.get_or_nil("rise")) as f32);
    }
    let mut jobs = Rows::new();
    let generation = int(nav, "_generation");
    for (name, id, limit, cost) in [
        ("lifts", 3500000, 600, 8.),
        ("drops", 2000000, 400, 2.),
        ("hops", 4000000, 800, 3.),
        ("stitches", 6000000, 600, 3.),
    ] {
        let mut job = vdict! {"kind" => &StringName::from(name),"first_id" => id,"generation" => generation,"added" => 0,"done" => !navigation::live(nav),"limit" => limit,"cost" => cost};
        match name {
            "lifts" => job.set("rows", &lifts),
            "stitches" => {
                job.set("max_gap", 3.);
                job.set("max_rise", 0.95);
            }
            _ => {
                let drops = name == "drops";
                job.set(
                    "reaches",
                    &if drops {
                        varray![0.9, 1.6]
                    } else {
                        varray![2., 2.75, 3.5]
                    },
                );
                job.set("min_drop", if drops { 0.6 } else { -0.9 });
                job.set("max_drop", 24.);
                job.set("spacing", if drops { 4. } else { 1.5 });
                job.set("other_island", !drops);
            }
        }
        jobs.push(&job);
    }
    jobs
}

pub(crate) fn step(links: &mut Obj, nav: &mut Obj, mut until: i64) -> bool {
    if until == 0 && int(links, "slice_usec") > 0 {
        until = Time::singleton().get_ticks_usec() as i64 + int(links, "slice_usec");
    }
    let mut stage = int(links, "_stage");
    let mut cursor = int(links, "_cursor") as usize;
    if stage == 0 {
        set(
            links,
            "_stepping",
            vdict! {"joined" => 0,"off_mesh" => 0,"stranded" => 0},
        );
        links.get("off_mesh").call("clear", &[]);
        cursor = 0;
        stage = 1;
        set(links, "_cursor", 0i64);
        set(links, "_stage", stage);
        set(nav, "_batching", true);
    }
    let mut stats = crate::any_dict::element(&links.get("_stepping"));
    if stage == 1 {
        let count = rows(links, "teleports").len();
        while cursor < count {
            teleport(nav, links, &mut stats, cursor);
            cursor += 1;
            set(links, "_cursor", cursor as i64);
            if past(until) {
                return false;
            }
        }
        cursor = 0;
        stage = 2;
        set(links, "_cursor", 0i64);
        set(links, "_stage", stage);
    }
    if stage == 2 {
        let ladders = rows(links, "ladders");
        if !ladders.is_empty() {
            let mut count = number(&stats, "ladders");
            while cursor < ladders.len() {
                if ladder(nav, ladders.at(cursor), cursor) {
                    count += 1;
                    stats.set("ladders", count);
                }
                cursor += 1;
                set(links, "_cursor", cursor as i64);
                if past(until) {
                    return false;
                }
            }
            stats.set("ladders", count);
        }
        cursor = 0;
        stage = 3;
        set(links, "_cursor", 0i64);
        set(links, "_stage", stage);
    }
    if stage == 3 {
        if !flag(links, "_platforms_joined") {
            let platforms = rows(links, "platforms");
            let mut count = number(&stats, "platforms");
            while cursor < platforms.len() {
                count += platform(nav, links, cursor);
                stats.set("platforms", count);
                cursor += 1;
                set(links, "_cursor", cursor as i64);
                if past(until) {
                    return false;
                }
            }
            set(links, "_platforms_joined", true);
            stats.set("platforms", count);
        }
        stage = 4;
        set(links, "_stage", stage);
        if flag(links, "drops") && !flag(links, "_dropped_once") {
            set(links, "_dropped_once", true);
            set(links, "_jobs", jobs(nav, links));
            set(nav, "held", true);
        }
    }
    if stage == 4 {
        let mut pending = rows(links, "_jobs");
        while !pending.is_empty() {
            let mut job = pending.at(0);
            if !step_edges(nav, &mut job, until) {
                return false;
            }
            pending.remove(0);
            let added = number(&job, "added");
            let kind = job.get_or_nil("kind").stringify();
            stats.set(&kind, added);
            if kind == "drops" {
                set(links, "dropped", added);
            }
            if kind == "hops" {
                set(links, "hopped", added);
            }
            if !pending.is_empty() && past(until) {
                return false;
            }
        }
        if !resolve(nav, until) {
            return false;
        }
        set(links, "_stage", 5i64);
        release(nav, until > 0);
    }
    if !settled(nav) {
        return false;
    }
    set(links, "_stage", 0i64);
    set(links, "joined", stats);
    true
}

pub(crate) fn entry(nav: &Obj, bounds: Aabb, slack: f32) -> Vector3 {
    let mut best = Vector3::INF;
    let mut distance = f32::INFINITY;
    let middle = bounds.position + bounds.size * 0.5;
    let end = bounds.position + bounds.size;
    let nx = ((bounds.size.x / 0.5).ceil() as i32).clamp(1, 8);
    let nz = ((bounds.size.z / 0.5).ceil() as i32).clamp(1, 8);
    for x in 0..=nx {
        for z in 0..=nz {
            let sample = bounds.position
                + Vector3::new(
                    bounds.size.x * x as f32 / nx as f32,
                    0.3,
                    bounds.size.z * z as f32 / nz as f32,
                );
            let at = navigation::closest(nav, sample);
            if at.x < bounds.position.x - slack
                || at.x > end.x + slack
                || at.z < bounds.position.z - slack
                || at.z > end.z + slack
                || at.y > end.y + 0.35
                || at.y + 1.7 < bounds.position.y
            {
                continue;
            }
            let d = at.distance_to(middle);
            if d < distance {
                distance = d;
                best = at;
            }
        }
    }
    best
}

fn teleport(nav: &mut Obj, links: &Obj, stats: &mut VarDictionary, index: usize) {
    let mut attached = crate::any_dict::element(&links.get("_attached"));
    let id = index as i64;
    if attached.contains_key(id) {
        return;
    }
    let mut row = rows(links, "teleports").at(index);
    let Ok(bounds) = row.get_or_nil("box").try_to::<Aabb>() else {
        return;
    };
    let from = entry(nav, bounds, 1.);
    if !from.is_finite() {
        stats.set("off_mesh", number(stats, "off_mesh") + 1);
        let center = bounds.position + bounds.size * 0.5;
        rows(links,"off_mesh").push(&vdict!{"entity" => &row.get_or_nil("entity"),"box" => bounds,"gap" => navigation::closest(nav,center).distance_to(center)});
        return;
    }
    let to = point(&row, "to");
    if navigation::closest(nav, to).distance_to(to) > 1.5 {
        stats.set("stranded", number(stats, "stranded") + 1);
        return;
    }
    add_ride(nav, from, to, 1_000_000 + id, 0.01);
    attached.set(id, true);
    row.set("from", from);
    stats.set("joined", number(stats, "joined") + 1);
}

fn platform(nav: &mut Obj, links: &Obj, index: usize) -> i64 {
    let row = rows(links, "platforms").at(index);
    let top = float(&row.get_or_nil("top")) as f32;
    let stops = row
        .get_or_nil("stops")
        .try_to::<godot::builtin::AnyArray>()
        .unwrap_or_else(|_| crate::any_dict::no_array());
    let points: Vec<_> = stops
        .iter_shared()
        .map(|stop| {
            let stop = stop.try_to::<Vector3>().unwrap_or_default();
            let near = navigation::closest(nav, Vector3::new(stop.x, top, stop.z));
            if Vector2::new(near.x - stop.x, near.z - stop.z).length() < 0.9
                && (near.y - top).abs() < 0.8
            {
                near
            } else {
                Vector3::INF
            }
        })
        .collect();
    let mut legs = rows(links, "platform_links");
    let before = legs.len();
    for (i, pair) in points.windows(2).enumerate() {
        if !pair[0].is_finite() || !pair[1].is_finite() {
            continue;
        }
        for (a, b) in [(i, i + 1), (i + 1, i)] {
            let id = 3_000_000 + legs.len() as i64;
            let (from, to) = (points[a], points[b]);
            add_ride(nav, from, to, id, 0.01);
            legs.push(&vdict!{"from" => from,"to" => to,"platform" => index as i64,"stop_from" => a as i64,"stop_to" => b as i64,"id" => id});
        }
    }
    (legs.len() - before) as i64
}

pub(crate) fn release(nav: &mut Obj, background: bool) {
    static HOOK: Stock = Stock::new("gs_bot_nav.gd", &["release"]);
    if HOOK.own(nav) != 0 {
        nav.call("release", &[background.to_variant()]);
        return;
    }
    set(nav, "_batching", false);
    set(nav, "_release_background", background);
    if flag(nav, "held") {
        set(nav, "held", false);
    } else {
        pending(nav, background);
    }
    set(nav, "_release_background", false);
}

fn pending(nav: &mut Obj, background: bool) {
    let map = map(nav);
    if !map.is_valid() {
        return;
    }
    let mut any = flag(nav, "_batch_dirty");
    for mut ride in rows(nav, "_rides").iter_shared() {
        if !ride
            .get_or_nil("rid")
            .try_to::<Rid>()
            .is_ok_and(|rid| rid.is_valid())
        {
            link(nav, &mut ride, map);
            any = true;
        }
    }
    set(nav, "_batch_dirty", false);
    if any {
        sync(nav, background);
    }
}

fn sync(nav: &mut Obj, background: bool) {
    let map = map(nav);
    if !map.is_valid() {
        return;
    }
    let mut server = NavigationServer3D::singleton();
    let from = server.map_get_iteration_id(map);
    while !settled(nav) {
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
    if !background && !flag(nav, "_threads_on") {
        server.map_force_update(map);
        landed(nav);
        return;
    }
    set(nav, "_settle_from", from as i64);
    let deadline = Time::singleton().get_ticks_msec() as i64
        + (float(&nav.get("settle_give_up_sec")) * 1000.) as i64;
    set(nav, "_settle_until_msec", deadline);
    server.map_set_use_async_iterations(map, true);
    server.map_force_update(map);
    set(nav, "_settling", true);
    if background {
        settled(nav);
        return;
    }
    while !settled(nav) {
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
}
