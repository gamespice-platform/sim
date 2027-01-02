//! `GSNpcNavGraph`'s own bodies: its searches and smoothing, its stall marks and the index it builds when it adopts
//! a document. Each is entered from the script's stock function, so a subclass's `super` call lands here too.

use godot::builtin::AnyDictionary;
use godot::classes::AStar3D;
use godot::prelude::*;

use crate::game_frame::obj;
use crate::gs_npc::search::{self, graph, penalty};
use crate::navline::GSSimNavLine;
use crate::navsearch::GSSimNavSearch;
use crate::stock::Stock;

type Obj = Gd<Object>;

static GRAPH: Stock = Stock::new("gs_npc_nav_graph.gd", &["neighbours"]);

/// Each point's neighbours in edge order, both ways.
fn lists(data: &Obj) -> Vec<Vec<i32>> {
    let count = data.get("points").to::<PackedVector3Array>().len();
    let edges = data.get("edges").to::<PackedInt32Array>();
    let mut out = vec![Vec::new(); count];
    for pair in edges.as_slice().as_chunks::<2>().0 {
        let (a, b) = (pair[0] as usize, pair[1] as usize);
        if a < count && b < count {
            out[a].push(pair[1]);
            out[b].push(pair[0]);
        }
    }
    out
}

/// Which connected piece each point is in, numbered in point order.
fn flood(count: usize, mut next: impl FnMut(usize) -> PackedInt32Array) -> Vec<i32> {
    let mut labels = vec![-1; count];
    let mut label = 0;
    let mut stack = Vec::new();
    for seed in 0..count {
        if labels[seed] >= 0 {
            continue;
        }
        labels[seed] = label;
        stack.push(seed);
        while let Some(at) = stack.pop() {
            for &to in next(at).as_slice() {
                if labels.get(to as usize) == Some(&-1) {
                    labels[to as usize] = label;
                    stack.push(to as usize);
                }
            }
        }
        label += 1;
    }
    labels
}

#[godot_api(secondary)]
impl GSSimNavSearch {
    /// `GSNpcNavGraph.find_path`.
    #[func]
    fn find_path(
        mut nav: Obj,
        from: Vector3,
        to: Vector3,
        radius: f64,
        partial: bool,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimNavSearch.find_path");
        search::find(&mut nav, from, to, radius, partial)
    }

    /// `GSNpcNavGraph.find_smooth_path`.
    #[func]
    fn find_smooth_path(
        mut nav: Obj,
        from: Vector3,
        to: Vector3,
        radius: f64,
        partial: bool,
        horizon: i64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimNavSearch.find_smooth_path");
        search::find_smooth(&mut nav, from, to, radius, partial, horizon)
    }

    /// `GSNpcNavGraph.smooth_path`.
    #[func]
    fn smooth_path(
        mut nav: Obj,
        path: PackedVector3Array,
        corridor: f64,
        lookahead: i64,
        horizon: i64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimNavSearch.smooth_path");
        search::smooth_path(&mut nav, path, corridor, lookahead, horizon)
    }

    /// `GSNpcNavGraph.mark_bad`: the marked point's index, or -1.
    #[func]
    fn mark_bad(mut nav: Obj, at: Vector3, until: f64, factor: f64, radius: f64) -> i64 {
        crate::calls::hit("GSSimNavSearch.mark_bad");
        penalty::mark_stock(&mut nav, at, until, factor, radius)
    }

    /// `GSNpcNavGraph.expire_bad`.
    #[func]
    fn expire_bad(mut nav: Obj, now: f64) {
        crate::calls::hit("GSSimNavSearch.expire_bad");
        penalty::expire_stock(&mut nav, now);
    }

    /// Fills the graph's `_adjacency` from its document.
    #[func]
    fn index_edges(nav: Obj) {
        crate::calls::hit("GSSimNavSearch.index_edges");
        let Some(data) = obj(&nav, "data") else {
            return;
        };
        let mut table = nav.get("_adjacency").to::<VarDictionary>();
        table.clear();
        for (index, row) in lists(&data).iter().enumerate() {
            table.set(index as i64, &PackedInt32Array::from(row.as_slice()));
        }
    }

    /// `GSNpcNavGraph._label_components`: writes `_component`.
    #[func]
    fn label_components(mut nav: Obj) {
        crate::calls::hit("GSSimNavSearch.label_components");
        let Some(data) = obj(&nav, "data") else {
            return;
        };
        let count = data.get("points").to::<PackedVector3Array>().len();
        let labels = if GRAPH.own(&nav) != 0 {
            let mut asked = nav.clone();
            flood(count, |at| {
                asked.call("neighbours", vslice![at as i64]).to()
            })
        } else {
            let table = nav.get("_adjacency").to::<AnyDictionary>();
            flood(count, |at| {
                table
                    .get(at as i64)
                    .and_then(|v| v.try_to().ok())
                    .unwrap_or_default()
            })
        };
        nav.set(
            "_component",
            &PackedInt32Array::from(labels.as_slice()).to_variant(),
        );
    }

    /// Drops every remembered leg: the answers depend on the graph's `straight_width_ratio`.
    #[func]
    fn forget_legs(nav: Obj) {
        crate::calls::hit("GSSimNavSearch.forget_legs");
        for value in nav
            .get("_native")
            .to::<AnyDictionary>()
            .values_array()
            .iter_shared()
        {
            let Ok(mut astar) = value.try_to::<Gd<AStar3D>>() else {
                continue;
            };
            for meta in astar.get_meta_list().iter_shared() {
                if meta.to_string().starts_with("gs_legs") {
                    astar.remove_meta(&meta);
                }
            }
        }
    }

    /// `GSNpcNavLine.bind`: points `line` at the walker for the graph's current filter, or at none without `astar`.
    #[func]
    fn bind_line(mut line: Obj, mut nav: Obj, astar: Option<Gd<AStar3D>>) {
        crate::calls::hit("GSSimNavSearch.bind_line");
        if let (Some(mut astar), Some(data)) = (astar, obj(&nav, "data")) {
            graph::stock_bind(line, &mut nav, &data, &mut astar);
            return;
        }
        line.set("_native_line", &Variant::nil());
        line.set("_native_filter", &Variant::nil());
    }

    /// `GSNpcNavGraph._native_key`.
    #[func]
    fn filter_key(nav: Obj, filter: Option<Obj>) -> GString {
        crate::calls::hit("GSSimNavSearch.filter_key");
        obj(&nav, "data").map_or_else(GString::new, |data| {
            graph::stock_key(&data, &filter.to_variant())
        })
    }

    /// `GSNpcNavGraph.can_walk_straight` (`flank` 0) and `can_walk_flanked`, for the stock line of `nav`.
    #[func]
    fn can_walk(
        nav: Obj,
        a: Vector3,
        b: Vector3,
        corridor: f64,
        flank: f64,
        min_length: f64,
    ) -> bool {
        crate::calls::hit("GSSimNavSearch.can_walk");
        let Some(line) = obj(&nav, "_line") else {
            return false;
        };
        if !GSSimNavLine::ready(line.clone(), nav.clone()) {
            return false;
        }
        let ratio = nav.get("straight_width_ratio").to::<f64>();
        let Ok(walker) = line.get("_native_line").try_to::<Gd<GSSimNavLine>>() else {
            return false;
        };
        let walker = walker.bind();
        if flank > 0.0 {
            walker.walk_flanked(a, b, corridor, ratio, flank, min_length)
        } else {
            walker.walk(a, b, corridor, ratio)
        }
    }
}
