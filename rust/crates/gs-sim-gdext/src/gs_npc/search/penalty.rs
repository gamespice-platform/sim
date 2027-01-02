//! A stalled NPC penalizes the current and next waypoint. Each filter
//! has one AStar3D, whose native copy carries the same weight.
use super::{AStar3D, GSSimNavPoints, Obj, Stock};
use godot::prelude::*;
use std::collections::HashSet;
static GRAPH: Stock = Stock::new("gs_npc_nav_graph.gd", &["expire_bad", "mark_bad"]);
static DATA: Stock = Stock::new("gs_npc_nav_data.gd", &["nearest_point"]);

fn adjust(graph: &mut Obj, index: i64, old: f64, factor: f64) {
    let nodes = graph
        .get("_native")
        .to::<godot::builtin::AnyDictionary>()
        .values_array()
        .iter_shared()
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    for value in nodes {
        let Ok(mut astar) = value.try_to::<Gd<AStar3D>>() else {
            continue;
        };
        if !seen.insert(astar.instance_id().to_i64()) || !astar.has_point(index) {
            continue;
        }
        // In f64 as the script did, so marking a point again leaves its weight exact.
        let weight = (f64::from(astar.get_point_weight_scale(index)) / old * factor) as f32;
        astar.set_point_weight_scale(index, weight);
        if astar.has_meta("gs_search")
            && let Ok(mut sim) = astar.get_meta("gs_search").try_to::<Obj>()
        {
            sim.call("set_weight", vslice![index, weight]);
        }
    }
}

fn expire(graph: &mut Obj, now: f64) {
    if GRAPH.own(graph) & 1 != 0 {
        graph.call("expire_bad", vslice![now]);
        return;
    }
    expire_stock(graph, now);
}

/// `GSNpcNavGraph.expire_bad` itself.
pub(crate) fn expire_stock(graph: &mut Obj, now: f64) {
    let mut bad = graph.get("_bad").to::<godot::builtin::AnyDictionary>();
    for id in bad.keys_array().iter_shared() {
        let Some(row) = bad.get(&id).and_then(|row| row.try_to::<VarArray>().ok()) else {
            continue;
        };
        if row.at(0).to::<f64>() <= now {
            bad.remove(&id);
            adjust(graph, id.to(), row.at(1).to(), 1.);
        }
    }
}

fn mark(graph: &mut Obj, at: Vector3, until: f64) -> i64 {
    if GRAPH.own(graph) & 2 != 0 {
        return graph.call("mark_bad", vslice![at, until]).to();
    }
    mark_stock(graph, at, until, 6.0, 1.5)
}

/// `GSNpcNavGraph.mark_bad` itself.
pub(crate) fn mark_stock(
    graph: &mut Obj,
    at: Vector3,
    until: f64,
    factor: f64,
    radius: f64,
) -> i64 {
    let Some(mut data) = crate::game_frame::obj(graph, "data") else {
        return -1;
    };
    let index = if DATA.extends(&data) && DATA.own(&data) == 0 {
        crate::navpoints::ensure(&mut data);
        let Ok(native) = data.get("_native_points").try_to::<Gd<GSSimNavPoints>>() else {
            return -1;
        };
        let index = native.bind().nearest(at, radius);
        index
    } else {
        data.call("nearest_point", vslice![at, radius]).to()
    };
    if index < 0 {
        return -1;
    }
    let bad = graph.get("_bad").to::<godot::builtin::AnyDictionary>();
    let old = bad
        .get(index)
        .and_then(|v| v.try_to::<VarArray>().ok())
        .map_or(1., |row| row.at(1).to::<f64>());
    graph
        .get("_bad")
        .call("set", vslice![index, varray![until, factor]]);
    adjust(graph, index, old, factor);
    index
}

pub(crate) fn stall(
    graph: &mut Obj,
    now: f64,
    until: f64,
    at: Vector3,
    next: Vector3,
) -> (i64, i64) {
    expire(graph, now);
    let here = mark(graph, at, until);
    let there = if next != Vector3::INF {
        mark(graph, next, until)
    } else {
        -1
    };
    (here, there)
}
