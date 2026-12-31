//! `GSSimNavSearch`: GameSpice NPC's native path search (`GSNpcNavGraph._find_native`) without the engine's
//! `AStar3D`. Loaded once per filter from that filter's `AStar3D` ([method load_astar], main thread); read-only
//! after, so the path workers share one object, each thread with its own scratch. Answers what
//! `AStar3D.get_id_path` answers (same scores, heap, tie-breaks and neighbour order). The `AStar3D` stays the
//! fallback (no library, the web build, or `npc_native_nav` off), and gs-npc's parity run holds the two together.

use godot::classes::AStar3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navbuild::search::{Scratch, SearchGraph};
use std::cell::RefCell;

thread_local! {
    static SCRATCH: RefCell<(Scratch, Vec<u32>)> = RefCell::new((Scratch::default(), Vec::new()));
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavSearch {
    pub(crate) graph: Option<SearchGraph>,
}

#[godot_api]
impl GSSimNavSearch {
    /// Copies [param astar]: its points `0 .. get_point_count()` (ids must be exactly those), each one's
    /// position, weight scale, disabled flag and outgoing connections in the engine's order. False, and nothing
    /// kept, when the ids are not contiguous from 0.
    #[func]
    fn load_astar(&mut self, astar: Gd<AStar3D>) -> bool {
        crate::calls::hit("GSSimNavSearch.load_astar");
        self.graph = None;
        let n = astar.get_point_count() as usize;
        let ids = astar.get_point_ids();
        if ids.len() != n
            || ids
                .as_slice()
                .iter()
                .enumerate()
                .any(|(i, &id)| id != i as i64)
        {
            return false;
        }
        let mut points = Vec::with_capacity(n);
        let mut weights = Vec::with_capacity(n);
        let mut enabled = Vec::with_capacity(n);
        let mut starts = Vec::with_capacity(n + 1);
        let mut links = Vec::with_capacity(n * 8);
        starts.push(0u32);
        for i in 0..n as i64 {
            let p = astar.get_point_position(i);
            points.push(Vec3::new(p.x, p.y, p.z));
            weights.push(astar.get_point_weight_scale(i));
            enabled.push(!astar.is_point_disabled(i));
            for &k in astar.get_point_connections(i).as_slice() {
                if k < 0 || k as usize >= n {
                    return false;
                }
                links.push(k as u32);
            }
            starts.push(links.len() as u32);
        }
        self.graph = SearchGraph::new(points, weights, enabled, starts, links);
        self.graph.is_some()
    }

    /// Each point's two-way piece, the least index of a piece naming it; -1 a disabled point. Empty with no graph.
    #[func]
    pub(crate) fn pieces(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimNavSearch.pieces");
        self.graph
            .as_ref()
            .map(|g| PackedInt32Array::from(g.pieces().as_slice()))
            .unwrap_or_default()
    }

    /// Whether a graph is loaded.
    #[func]
    fn is_loaded(&self) -> bool {
        crate::calls::hit("GSSimNavSearch.is_loaded");
        self.graph.is_some()
    }

    /// How many points the loaded graph has (0 with none).
    #[func]
    fn point_count(&self) -> i64 {
        crate::calls::hit("GSSimNavSearch.point_count");
        self.graph.as_ref().map_or(0, |g| g.len() as i64)
    }

    /// `AStar3D.set_point_weight_scale` on the copy. Main thread, with no search running.
    #[func]
    fn set_weight(&mut self, index: i64, weight: f64) -> bool {
        crate::calls::hit("GSSimNavSearch.set_weight");
        index >= 0
            && self
                .graph
                .as_mut()
                .is_some_and(|g| g.set_weight(index as usize, weight as f32))
    }

    /// `AStar3D.get_id_path(start, goal, allow_partial)`. Empty with no graph or an id off it.
    #[func]
    fn id_path(&self, start: i64, goal: i64, allow_partial: bool) -> PackedInt64Array {
        crate::calls::hit("GSSimNavSearch.id_path");
        let mut answer = PackedInt64Array::new();
        let Some(g) = self.graph.as_ref() else {
            return answer;
        };
        if start < 0 || goal < 0 {
            return answer;
        }
        SCRATCH.with_borrow_mut(|(scratch, out)| {
            g.id_path(start as usize, goal as usize, allow_partial, scratch, out);
            answer.resize(out.len());
            for (slot, &id) in answer.as_mut_slice().iter_mut().zip(out.iter()) {
                *slot = id as i64;
            }
        });
        answer
    }

    #[cfg(all(feature = "senses", feature = "npc_ai_think"))]
    #[func]
    fn find_paths(mut nav: Gd<Object>, queries: AnyArray, workers: i64) {
        crate::gs_npc::search::paths(&mut nav, &queries, workers);
    }

    /// `GSNpcNavNativeSearch.prepare`: loads `astar`'s native copy the first time, kept as its `gs_search` meta, and
    /// lends it to each of `copies`.
    #[func]
    pub(crate) fn prepare(
        mut astar: Gd<godot::classes::AStar3D>,
        copies: godot::builtin::AnyArray,
    ) {
        crate::calls::hit("GSSimNavSearch.prepare");
        let meta = StringName::from("gs_search");
        if !astar.has_meta(&meta) {
            let mut sim = Self::new_gd();
            let loaded = sim.bind_mut().load_astar(astar.clone());
            let value = if loaded {
                sim.to_variant()
            } else {
                false.to_variant()
            };
            astar.set_meta(&meta, &value);
        }
        let held = astar.get_meta(&meta);
        for other in copies.iter_shared() {
            if let Ok(Some(mut other)) = other.try_to::<Option<Gd<godot::classes::AStar3D>>>()
                && other != astar
            {
                other.set_meta(&meta, &held);
            }
        }
    }
}
