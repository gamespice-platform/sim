//! A batch of queued NPC paths. Godot objects stay on the main thread. Worker chunks read
//! the same immutable, filter-specific graph and return only point ids and counters.
use crate::navline::GSSimNavLine;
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
        "_plan",
        "_nearest_passable",
        "_find_native",
        "can_walk_straight",
    ],
);
static ZZ: Stock = Stock::new("zz_nav_graph.gd", &["find_paths", "_relaxed"]);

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
    line: &LineGraph,
    ratio: f64,
    horizon: usize,
    flanks: bool,
    memo: &mut Option<VarDictionary>,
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
        for at in (anchor + 2..=(anchor + 8).min(end)).rev() {
            let (a, b) = (path[anchor], path[at]);
            let clear = if let Some(memo) = memo {
                let mut row = memo
                    .get(a)
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                    .unwrap_or_default();
                if let Some(known) = row.get(b) {
                    known.booleanize()
                } else {
                    let walks = if flanks {
                        line.can_walk_flanked(v3(a), v3(b), -1.0, ratio, 0.35, 0.5)
                    } else {
                        line.can_walk_straight(v3(a), v3(b), -1.0, ratio)
                    };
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
                if flanks {
                    line.can_walk_flanked(v3(a), v3(b), -1.0, ratio, 0.35, 0.5)
                } else {
                    line.can_walk_straight(v3(a), v3(b), -1.0, ratio)
                }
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
                smooth(&mut result.points, line, ratio, q.horizon, flanks, memo);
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
    let cache = nav.get("_native").to::<VarDictionary>();
    let counts = (
        data.get("points").to::<PackedVector3Array>().len(),
        data.get("edges").to::<PackedInt32Array>().len(),
    );
    let prefix = if let Ok(f) = filter.try_to::<Obj>() {
        format!(
            "{}|{}|{}|{}",
            f.get("include_flags"),
            f.get("exclude_flags"),
            f.get("avoid_cost"),
            f.get("area_costs")
        )
    } else {
        "-".to_owned()
    };
    let key = GString::from(&format!("{prefix}|{}|{}", counts.0, counts.1));
    if let Some(astar) = cache.get(&key).and_then(|v| v.try_to::<Gd<AStar3D>>().ok()) {
        if !ZZ.extends(nav)
            || nav
                .get("_patched")
                .to::<VarDictionary>()
                .contains_key(astar.instance_id().to_i64())
        {
            return Some(astar);
        }
    }
    nav.call("_native_for", std::slice::from_ref(filter))
        .try_to()
        .ok()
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
        nav.call("_bind_line", &vslice![astar]);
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
    let line = binding.as_ref().and_then(|l| l.graph.as_ref());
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

pub(super) fn single(
    nav: &mut Obj,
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
    if !SINGLE.extends(nav) || (SINGLE.own(nav) != 0 && !(zz && SINGLE.own(nav) == 1)) {
        return None;
    }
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
    let queries = varray![q].upcast_any_array();
    batch(nav, &queries, 0, true);
    let row = q.bind();
    nav.set("last_partial", &row.partial.to_variant());
    Some(row.points.clone())
}

pub(crate) fn paths(nav: &mut Obj, queries: &AnyArray, workers: i64) {
    batch(nav, queries, workers, false);
}

fn batch(nav: &mut Obj, queries: &AnyArray, workers: i64, single: bool) {
    let zz = ZZ.extends(nav) && ZZ.own(nav) == 0;
    let hooks = GRAPH.own(nav);
    if !GRAPH.extends(nav) || (hooks != 0 && !(zz && hooks == 32)) {
        nav.call("find_paths", &vslice![queries, workers]);
        return;
    }
    let items = queries
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .collect::<Vec<_>>();
    if items.is_empty() {
        return;
    }
    let data = nav.get("data").try_to::<Obj>().ok();
    let ready = nav
        .get("_adjacency")
        .try_to::<AnyDictionary>()
        .is_ok_and(|a| !a.is_empty());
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
    if zz {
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
            let relaxed = nav.call("_relaxed", &vslice![filter]);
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
