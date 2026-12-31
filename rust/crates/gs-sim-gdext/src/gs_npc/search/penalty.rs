//! A stalled NPC penalizes the current and next waypoint. The worker
//! copies share the same search weights, so touch each AStar3D only once.
use super::{AStar3D, GSSimNavPoints, Obj, Stock};
use godot::prelude::*;
use std::collections::HashSet;
static GRAPH: Stock = Stock::new(
    "gs_npc_nav_graph.gd",
    &["expire_bad", "mark_bad", "_apply_bad"],
);
static DATA: Stock = Stock::new("gs_npc_nav_data.gd", &["nearest_point", "_ensure_index"]);

fn adjust(graph: &mut Obj, index: i64, old: f64, factor: f64) {
    if GRAPH.own(graph) & 4 != 0 {
        graph.call("_apply_bad", vslice![index, old, factor]);
        return;
    }
    let mut nodes = graph
        .get("_native")
        .to::<godot::builtin::AnyDictionary>()
        .values_array()
        .iter_shared()
        .collect::<Vec<_>>();
    for copy in graph
        .get("_copies")
        .to::<godot::builtin::AnyDictionary>()
        .values_array()
        .iter_shared()
    {
        let row = crate::any_dict::element(&copy);
        if let Some(list) = row.get("list") {
            nodes.extend(crate::zz_tick::rows(&list));
        }
    }
    let mut seen = HashSet::new();
    for value in nodes {
        let Ok(mut astar) = value.try_to::<Gd<AStar3D>>() else {
            continue;
        };
        if !seen.insert(astar.instance_id().to_i64()) || !astar.has_point(index) {
            continue;
        }
        let weight = astar.get_point_weight_scale(index) / old as f32 * factor as f32;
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
    let Some(mut data) = crate::game_frame::obj(graph, "data") else {
        return -1;
    };
    let index = if DATA.extends(&data) && DATA.own(&data) == 0 {
        crate::navpoints::ensure(&mut data);
        let Ok(native) = data.get("_native_points").try_to::<Gd<GSSimNavPoints>>() else {
            return -1;
        };
        let index = native.bind().nearest(at, 1.5);
        index
    } else {
        data.call("nearest_point", vslice![at, 1.5f64]).to()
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
        .call("set", vslice![index, varray![until, 6.0f64]]);
    adjust(graph, index, old, 6.);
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
