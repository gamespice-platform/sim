//! A batch of queued NPC paths. Godot objects stay on the main thread. Worker chunks read
//! the same immutable, filter-specific graph and return only point ids and counters.
use crate::navline::GSSimNavLine;
pub(crate) mod graph;
pub(crate) mod penalty;
use crate::navpoints::{GSSimNavPoints, v3};
use crate::navsearch::GSSimNavSearch;
use crate::stock::Stock;
use godot::classes::AStar3D;
use godot::prelude::*;
use gs_sim_navbuild::line::LineGraph;
use gs_sim_navbuild::search::{Scratch, SearchGraph};
use std::collections::HashMap;

type Obj = Gd<Object>;
static GRAPH: Stock = Stock::new(
    "gs_npc_nav_graph.gd",
    &[
        "find_paths",
        "is_ready",
        "can_walk_straight",
        "can_walk_flanked",
    ],
);
static ZZ: Stock = Stock::new("zz_nav_graph.gd", &["can_walk_straight"]);

/// Whether legs of this graph are tested by its own script rather than by the native walker.
fn scripted_legs(nav: &Obj) -> bool {
    let hooks = GRAPH.own(nav);
    if ZZ.extends(nav) {
        ZZ.own(nav) != 0 || hooks & 8 != 0
    } else {
        hooks & 4 != 0
    }
}

/// One leg against the bound walker: the centre line, and for Zombie Zone both flanks of the body.
fn leg(line: &LineGraph, a: Vector3, b: Vector3, corridor: f64, ratio: f64, flanks: bool) -> bool {
    if flanks {
        line.can_walk_flanked(v3(a), v3(b), corridor, ratio, 0.35, 0.5)
    } else {
        line.can_walk_straight(v3(a), v3(b), corridor, ratio)
    }
}

#[derive(Default)]
struct Answer {
    points: Vec<Vector3>,
    partial: bool,
    searches: i64,
    failures: i64,
}

struct Query {
    from: Vector3,
    to: Vector3,
    start: usize,
    goal: usize,
    partial: bool,
    short: bool,
    smooth: bool,
    horizon: usize,
}

fn snap(data: &Obj, astar: &Gd<AStar3D>, at: Vector3, radius: f64) -> Option<usize> {
    let native = data
        .get("_native_points")
        .try_to::<Gd<GSSimNavPoints>>()
        .ok()?;
    let native = native.bind();
    let limit = if radius < 0.0 {
        data.get("point_radius").to()
    } else {
        radius
    };
    native
        .point_index()?
        .nearest_by(v3(at), limit, |n| !astar.is_point_disabled(n as i64))
}

fn query(
    nav: &mut Obj,
    data: &Obj,
    astar: &Gd<AStar3D>,
    item: &Obj,
    labels: &PackedInt32Array,
) -> Option<Query> {
    let from = item.get("from").to::<Vector3>();
    let to = item.get("to").to::<Vector3>();
    let radius = item.get("snap_radius").to::<f64>();
    let start = snap(data, astar, from, radius)?;
    let mut goal = snap(data, astar, to, radius)?;
    let partial = item.get("allow_partial").booleanize();
    let mut short = false;
    if start != goal && !labels.is_empty() && labels.get(start) != labels.get(goal) {
        let connected = if nav.get("filter").is_nil() {
            super::reach::connected(nav, start as i64, goal as i64)
        } else {
            false
        };
        if !connected {
            short = true;
            if partial {
                let pieces = if nav.get("filter").is_nil() {
                    None
                } else {
                    Some(super::reach::filtered(&mut astar.clone(), labels))
                };
                goal = super::reach::GSSimNavReach {}.nearest(nav.clone(), start as i64, to, pieces)
                    as usize;
            }
        }
    }
    Some(Query {
        from,
        to,
        start,
        goal,
        short,
        partial,
        smooth: item.get("smooth").booleanize(),
        horizon: item.get("horizon").to::<i64>().max(0) as usize,
    })
}

fn smooth(
    path: &mut Vec<Vector3>,
    lookahead: usize,
    horizon: usize,
    memo: &mut Option<VarDictionary>,
    walks: &mut dyn FnMut(Vector3, Vector3) -> bool,
) {
    if path.len() < 3 {
        return;
    }
    let end = path.len() - 1;
    let stop = if horizon == 0 { end } else { horizon.min(end) };
    let mut out = vec![path[0]];
    let mut anchor = 0;
    while anchor < stop {
        let mut best = anchor + 1;
        for at in (anchor + 2..=(anchor + lookahead.max(1)).min(end)).rev() {
            let (a, b) = (path[anchor], path[at]);
            let clear = if let Some(memo) = memo {
                let mut row = memo
                    .get(a)
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                    .unwrap_or_default();
                if let Some(known) = row.get(b) {
                    known.booleanize()
                } else {
                    let walks = walks(a, b);
                    if row.is_empty() {
                        memo.set(a, &row)
                    }
                    row.set(b, walks);
                    let key = StringName::from("count");
                    let count = memo.get(&key).map_or(0, |v| v.to::<i64>());
                    memo.set(&key, count + 1);
                    walks
                }
            } else {
                walks(a, b)
            };
            if clear {
                best = at;
                break;
            }
        }
        out.push(path[best]);
        anchor = best;
    }
    out.extend_from_slice(&path[anchor + 1..]);
    *path = out;
}

fn solve(
    q: &Query,
    search: &SearchGraph,
    points: &[Vector3],
    scratch: &mut Scratch,
    ids: &mut Vec<u32>,
) -> Answer {
    let mut out = Answer {
        searches: 1,
        ..Default::default()
    };
    if q.short {
        out.failures = 1;
        if !q.partial || q.start == q.goal {
            return out;
        }
        out.searches += 1;
    } else if q.start == q.goal {
        out.points.extend([q.from, q.to]);
        return out;
    }
    search.id_path(q.start, q.goal, q.partial, scratch, ids);
    if ids.first().copied() != Some(q.start as u32) {
        out.failures += 1;
        return out;
    }
    let incomplete = ids.last().copied() != Some(q.goal as u32);
    if incomplete {
        out.failures += 1;
        if !q.partial || ids.len() < 2 {
            return out;
        }
    }
    out.partial = q.short || incomplete;
    out.points.push(q.from);
    out.points.extend(
        ids.iter()
            .filter_map(|&id| points.get(id as usize).copied()),
    );
    if !out.partial {
        out.points.push(q.to)
    }
    out
}

thread_local! {
    static WORK:std::cell::RefCell<(Scratch,Vec<u32>)>=std::cell::RefCell::new((Scratch::default(),Vec::new()));
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn chunk(
    queries: &[Option<Query>],
    out: &mut [Answer],
    search: &SearchGraph,
    points: &[Vector3],
    line: Option<&LineGraph>,
    ratio: f64,
    flanks: bool,
    memo: &mut Option<VarDictionary>,
) {
    WORK.with_borrow_mut(|(scratch, ids)| {
        for (item, result) in queries.iter().zip(out.iter_mut()) {
            let Some(q) = item else { continue };
            *result = solve(q, search, points, scratch, ids);
            if q.smooth
                && let Some(line) = line
            {
                smooth(&mut result.points, 8, q.horizon, memo, &mut |a, b| {
                    leg(line, a, b, -1.0, ratio, flanks)
                });
            }
        }
    });
}

fn leg_memo(astar: &mut Gd<AStar3D>) -> VarDictionary {
    let count = StringName::from("count");
    if astar.has_meta("gs_legs")
        && let Ok(memo) = astar.get_meta("gs_legs").try_to::<VarDictionary>()
        && memo.get(&count).is_some_and(|n| n.to::<i64>() <= 40000)
    {
        return memo;
    }
    let mut memo = VarDictionary::new();
    memo.set(&count, 0i64);
    astar.set_meta("gs_legs", &memo.to_variant());
    memo
}

fn engine(nav: &mut Obj, data: &Obj, filter: &Variant) -> Option<Gd<AStar3D>> {
    graph::engine(nav, data, filter)
}

fn group(nav: &mut Obj, data: &Obj, items: &[Obj], workers: usize) {
    let filter = items[0].get("filter");
    nav.set("filter", &filter);
    let Some(mut astar) = engine(nav, data, &filter) else {
        return;
    };
    let line = nav.get("_line").try_to::<Obj>().ok();
    let bound = line.as_ref().is_some_and(|l| {
        l.get("_native_filter") == filter
            && !l.get("_native_line").is_nil()
            && (nav.get("memo_legs").booleanize()
                || l.get("_loaded_frame").try_to::<i64>().ok()
                    == Some(godot::classes::Engine::singleton().get_process_frames() as i64))
    });
    if !bound {
        graph::bind(nav, data, &mut astar);
    }
    GSSimNavSearch::prepare(astar.clone(), VarArray::new().upcast_any_array());
    let Ok(native) = astar.get_meta("gs_search").try_to::<Gd<GSSimNavSearch>>() else {
        return;
    };
    let native = native.bind();
    let Some(search) = native.graph.as_ref() else {
        return;
    };
    let labels = if filter.is_nil() {
        nav.get("_component").to::<PackedInt32Array>()
    } else if astar.has_meta("gs_pieces") {
        astar.get_meta("gs_pieces").to::<PackedInt32Array>()
    } else {
        let labels = native.pieces();
        astar.set_meta("gs_pieces", &labels.to_variant());
        labels
    };
    let queries = items
        .iter()
        .map(|item| query(nav, data, &astar, item, &labels))
        .collect::<Vec<_>>();
    let points = data.get("points").to::<PackedVector3Array>();
    let points = points.as_slice();
    let line = nav
        .get("_line")
        .try_to::<Obj>()
        .ok()
        .and_then(|l| l.get("_native_line").try_to::<Gd<GSSimNavLine>>().ok());
    let binding = line.as_ref().map(|l| l.bind());
    let scripted = scripted_legs(nav);
    let line = binding
        .as_ref()
        .and_then(|l| l.graph.as_ref())
        .filter(|_| !scripted);
    let ratio = nav.get("straight_width_ratio").to::<f64>();
    let flanks = ZZ.extends(nav);
    let mut answers = (0..items.len())
        .map(|_| Answer::default())
        .collect::<Vec<_>>();
    if workers > 1 && items.len() > 1 {
        let size = items.len().div_ceil(workers);
        std::thread::scope(|scope| {
            for (queries, out) in queries.chunks(size).zip(answers.chunks_mut(size)) {
                scope.spawn(move || {
                    chunk(queries, out, search, points, line, ratio, flanks, &mut None)
                });
            }
        });
    } else {
        let mut memo = if workers == 0 && nav.get("memo_legs").booleanize() {
            Some(leg_memo(&mut astar))
        } else {
            None
        };
        chunk(
            &queries,
            &mut answers,
            search,
            points,
            line,
            ratio,
            flanks,
            &mut memo,
        );
    }
    // A subclass's own leg test may prepare the search or the line again.
    drop(binding);
    drop(native);
    if scripted {
        // A subclass answers its own legs: on this thread, after the searches.
        let mut memo = nav
            .get("memo_legs")
            .booleanize()
            .then(|| leg_memo(&mut astar));
        for (item, answer) in queries.iter().zip(answers.iter_mut()) {
            if let Some(q) = item.as_ref().filter(|q| q.smooth) {
                smooth(&mut answer.points, 8, q.horizon, &mut memo, &mut |a, b| {
                    nav.call("can_walk_straight", vslice![a, b, -1.0f64])
                        .booleanize()
                });
            }
        }
    }
    let mut searches = nav.get("searches").to::<i64>();
    let mut failures = nav.get("failures").to::<i64>();
    for (item, answer) in items.iter().zip(answers) {
        let mut item = item.clone();
        item.set(
            "points",
            &PackedVector3Array::from(answer.points.as_slice()).to_variant(),
        );
        item.set("partial", &answer.partial.to_variant());
        searches += answer.searches;
        failures += answer.failures;
    }
    nav.set("searches", &searches.to_variant());
    nav.set("failures", &failures.to_variant());
}

fn pass(nav: &mut Obj, data: &Obj, items: &[Obj], workers: usize) {
    let mut groups: Vec<Vec<Obj>> = Vec::new();
    let mut where_at = HashMap::new();
    for item in items {
        let key = item
            .get("filter")
            .try_to::<Obj>()
            .ok()
            .map(|f| f.instance_id());
        let at = *where_at.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[at].push(item.clone());
    }
    for group_items in groups {
        group(nav, data, &group_items, workers)
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNavPathQuery {
    #[var]
    from: Vector3,
    #[var]
    to: Vector3,
    #[var]
    filter: Option<Obj>,
    #[var]
    #[init(val=-1.0)]
    snap_radius: f64,
    #[var]
    allow_partial: bool,
    #[var]
    smooth: bool,
    #[var]
    horizon: i64,
    #[var]
    points: PackedVector3Array,
    #[var]
    partial: bool,
}

fn ask(
    nav: &Obj,
    from: Vector3,
    to: Vector3,
    radius: f64,
    partial: bool,
    smooth: bool,
    horizon: i64,
) -> Gd<GSSimNavPathQuery> {
    let mut q = GSSimNavPathQuery::new_gd();
    {
        let mut row = q.bind_mut();
        row.from = from;
        row.to = to;
        row.filter = nav.get("filter").try_to().ok();
        row.snap_radius = radius;
        row.allow_partial = partial;
        row.smooth = smooth;
        row.horizon = horizon;
    }
    q
}

/// `GSNpcNavGraph.find_path` itself: one search under the graph's filter, never through an override.
pub(crate) fn find(
    nav: &mut Obj,
    from: Vector3,
    to: Vector3,
    radius: f64,
    partial: bool,
) -> PackedVector3Array {
    let q = ask(nav, from, to, radius, partial, false, 0);
    run(nav, vec![q.clone().upcast()], 0, false, false);
    let row = q.bind();
    nav.set("last_partial", &row.partial.to_variant());
    row.points.clone()
}

/// `GSNpcNavGraph.smooth_path` itself.
pub(crate) fn smooth_path(
    nav: &mut Obj,
    path: PackedVector3Array,
    corridor: f64,
    lookahead: i64,
    horizon: i64,
) -> PackedVector3Array {
    if path.len() < 3 {
        return path;
    }
    // Binds the walker for the current filter on its way.
    let mut memo = GSSimNavLine::leg_memo(nav.clone(), corridor, 40000)
        .try_to::<VarDictionary>()
        .ok();
    let mut points = path.as_slice().to_vec();
    let lookahead = lookahead.max(1) as usize;
    let horizon = horizon.max(0) as usize;
    if scripted_legs(nav) {
        smooth(&mut points, lookahead, horizon, &mut memo, &mut |a, b| {
            nav.call("can_walk_straight", vslice![a, b, corridor])
                .booleanize()
        });
    } else {
        let walker = crate::game_frame::obj(nav, "_line")
            .and_then(|l| l.get("_native_line").try_to::<Gd<GSSimNavLine>>().ok());
        let walker = walker.as_ref().map(|w| w.bind());
        let line = walker.as_ref().and_then(|w| w.graph.as_ref());
        let ratio = nav.get("straight_width_ratio").to::<f64>();
        let flanks = ZZ.extends(nav);
        smooth(&mut points, lookahead, horizon, &mut memo, &mut |a, b| {
            line.is_some_and(|line| leg(line, a, b, corridor, ratio, flanks))
        });
    }
    PackedVector3Array::from(points.as_slice())
}

/// `GSNpcNavGraph.find_smooth_path` itself: a subclass's own `find_path` or `smooth_path` still runs.
pub(crate) fn find_smooth(
    nav: &mut Obj,
    from: Vector3,
    to: Vector3,
    radius: f64,
    partial: bool,
    horizon: i64,
) -> PackedVector3Array {
    if let Some(points) = stock_single(nav, 2, from, to, radius, partial, true, horizon) {
        return points;
    }
    let path = nav
        .call("find_path", vslice![from, to, radius, partial])
        .to::<PackedVector3Array>();
    if path.len() < 3 {
        return path;
    }
    nav.call("smooth_path", vslice![path, -1.0f64, 8i64, horizon])
        .to()
}

pub(crate) fn single(
    nav: &mut Obj,
    from: Vector3,
    to: Vector3,
    radius: f64,
    partial: bool,
    smooth: bool,
    horizon: i64,
) -> Option<PackedVector3Array> {
    stock_single(nav, 0, from, to, radius, partial, smooth, horizon)
}

/// [`single`], not minding an override of the hooks in `past` (the caller is that hook's own stock body).
#[allow(clippy::too_many_arguments)]
fn stock_single(
    nav: &mut Obj,
    past: u32,
    from: Vector3,
    to: Vector3,
    radius: f64,
    partial: bool,
    smooth: bool,
    horizon: i64,
) -> Option<PackedVector3Array> {
    static SINGLE: Stock = Stock::new(
        "gs_npc_nav_graph.gd",
        &["find_path", "find_smooth_path", "smooth_path"],
    );
    static HOST: Stock = Stock::new("zz_nav_graph.gd", &["find_path"]);
    let zz = HOST.extends(nav) && HOST.own(nav) == 0;
    let own = SINGLE.own(nav) & !past;
    if !SINGLE.extends(nav) || (own != 0 && !(zz && own == 1)) {
        return None;
    }
    let q = ask(nav, from, to, radius, partial, smooth, horizon);
    run(nav, vec![q.clone().upcast()], 0, true, zz);
    let row = q.bind();
    nav.set("last_partial", &row.partial.to_variant());
    Some(row.points.clone())
}

pub(crate) fn paths(nav: &mut Obj, queries: &AnyArray, workers: i64) {
    if !GRAPH.extends(nav) || GRAPH.own(nav) & 1 != 0 {
        nav.call("find_paths", vslice![*queries, workers]);
        return;
    }
    stock_paths(nav, queries, workers);
}

/// `GSNpcNavGraph.find_paths` itself.
pub(crate) fn stock_paths(nav: &mut Obj, queries: &AnyArray, workers: i64) {
    let items = queries
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .collect::<Vec<_>>();
    let zz = ZZ.extends(nav);
    run(nav, items, workers, false, zz);
}

/// Searches `items`. `retry` asks again without the narrow exclusion (Zombie Zone's brutes) where nothing was found;
/// `single` also where only part of the way was.
fn run(nav: &mut Obj, items: Vec<Obj>, workers: i64, single: bool, retry: bool) {
    if items.is_empty() {
        return;
    }
    let data = nav.get("data").try_to::<Obj>().ok();
    let ready = if GRAPH.own(nav) & 2 != 0 {
        nav.call("is_ready", &[]).booleanize()
    } else {
        nav.get("_adjacency")
            .try_to::<AnyDictionary>()
            .is_ok_and(|a| !a.is_empty())
    };
    let Some(mut data) = data.filter(|_| ready) else {
        for mut item in items {
            item.set("points", &PackedVector3Array::new().to_variant());
            item.set("partial", &false.to_variant());
        }
        return;
    };
    crate::navpoints::ensure(&mut data);
    let original = nav.get("filter");
    let workers = crate::workers::resolve(workers).max(0) as usize;
    pass(nav, &data, &items, workers);
    if retry {
        let mut retry = Vec::new();
        for mut item in items {
            let first = item.get("points").to::<PackedVector3Array>();
            let partial = item.get("partial").booleanize();
            if !first.is_empty() && !(single && partial) {
                continue;
            }
            let Ok(filter) = item.get("filter").try_to::<Obj>() else {
                continue;
            };
            if filter.get("exclude_flags").to::<i64>() & (1 << 12) == 0 {
                continue;
            }
            let relaxed = graph::relaxed(nav, &filter);
            item.set("filter", &relaxed);
            retry.push((item, filter, first, partial));
        }
        if !retry.is_empty() {
            let queries = retry
                .iter()
                .map(|(q, _, _, _)| q.clone())
                .collect::<Vec<_>>();
            pass(nav, &data, &queries, workers);
            for (mut q, filter, first, partial) in retry {
                q.set("filter", &filter.to_variant());
                if single
                    && !first.is_empty()
                    && (q.get("points").to::<PackedVector3Array>().is_empty()
                        || q.get("partial").booleanize())
                {
                    q.set("points", &first.to_variant());
                    q.set("partial", &partial.to_variant());
                }
            }
        }
    }
    nav.set("filter", &original);
}
