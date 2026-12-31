//! `GSSimNavLine`: GameSpice NPC's `GSNpcNavLine.can_walk_straight` over one filter's snapshot of a nav
//! graph. Loaded once on the main thread ([method load]); read-only after, so path smoothing on worker
//! threads may share it. The script stays the fallback (no library, the web build, or `npc_native_nav`
//! off) and Zombie Zone's parity run holds the two to the same answer over thousands of legs.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navbuild::line::LineGraph;

static GRAPH: crate::stock::Stock = crate::stock::Stock::new("gs_npc_nav_graph.gd", &["is_ready"]);

fn bind_graph(g: &mut Gd<Object>, filter: &Variant) -> Variant {
    #[cfg(all(feature = "senses", feature = "npc_ai_think"))]
    if let Some(data) = crate::game_frame::obj(g, "data")
        && let Some(mut astar) = crate::gs_npc::search::graph::engine(g, &data, filter)
    {
        crate::gs_npc::search::graph::bind(g, &data, &mut astar);
        return astar.to_variant();
    }
    let astar = g.call("_native_for", std::slice::from_ref(filter));
    g.call("_bind_line", std::slice::from_ref(&astar));
    astar
}

/// `GSNpcNavGraph.is_ready`.
fn graph_ready(g: &mut Gd<Object>) -> bool {
    if GRAPH.own(g) != 0 {
        return g.call("is_ready", &[]).booleanize();
    }
    !g.get("data").is_nil()
        && !g
            .get("_adjacency")
            .to::<godot::builtin::AnyDictionary>()
            .is_empty()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavLine {
    pub(crate) graph: Option<LineGraph>,
}

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[godot_api]
impl GSSimNavLine {
    /// Takes the snapshot: [param points]; [param passable] one byte per point (non-zero = the filter lets it
    /// stand there); point `i`'s neighbours are `links[starts[i]] .. links[starts[i + 1]]`; [param cuts] the
    /// prune's cut segments as point pairs. False, and nothing kept, when the arrays do not fit together.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn load(
        &mut self,
        points: PackedVector3Array,
        passable: PackedByteArray,
        starts: PackedInt32Array,
        links: PackedInt32Array,
        cuts: PackedVector3Array,
        point_radius: f64,
        grid_spacing: f64,
    ) -> bool {
        crate::calls::hit("GSSimNavLine.load");
        self.graph = None;
        let n = points.len();
        let s = starts.as_slice();
        let l = links.as_slice();
        if passable.len() != n || s.len() != n + 1 || s[0] != 0 || s[n] as usize != l.len() {
            return false;
        }
        if s.windows(2).any(|w| w[1] < w[0]) || l.iter().any(|&k| k < 0 || k as usize >= n) {
            return false;
        }
        self.graph = Some(LineGraph::new(
            points.as_slice().iter().map(|v| v3(*v)).collect(),
            passable.as_slice().iter().map(|&b| b != 0).collect(),
            s.iter().map(|&k| k as u32).collect(),
            l.iter().map(|&k| k as u32).collect(),
            cuts.as_slice().iter().map(|v| v3(*v)).collect(),
            point_radius,
            grid_spacing,
        ));
        true
    }

    /// Whether a snapshot is loaded.
    #[func]
    fn is_loaded(&self) -> bool {
        crate::calls::hit("GSSimNavLine.is_loaded");
        self.graph.is_some()
    }

    /// `GSNpcNavLine.can_walk_straight` ([param corridor] below 0 is the point radius, [param ratio] the
    /// graph's `straight_width_ratio`). False with no snapshot.
    #[func]
    fn walk(&self, a: Vector3, b: Vector3, corridor: f64, ratio: f64) -> bool {
        crate::calls::hit("GSSimNavLine.walk");
        self.graph
            .as_ref()
            .is_some_and(|g| g.can_walk_straight(v3(a), v3(b), corridor, ratio))
    }

    /// [method walk] on the centre line and on both flanks [param flank] metres to each side in the ground
    /// plane; a leg under [param min_length] across tests the centre only.
    #[func]
    fn walk_flanked(
        &self,
        a: Vector3,
        b: Vector3,
        corridor: f64,
        ratio: f64,
        flank: f64,
        min_length: f64,
    ) -> bool {
        crate::calls::hit("GSSimNavLine.walk_flanked");
        self.graph
            .as_ref()
            .is_some_and(|g| g.can_walk_flanked(v3(a), v3(b), corridor, ratio, flank, min_length))
    }

    pub(crate) fn straight(nav: &Gd<Object>, a: Vector3, b: Vector3) -> Option<bool> {
        static BASE: crate::stock::Stock = crate::stock::Stock::new(
            "gs_npc_nav_graph.gd",
            &["can_walk_straight", "can_walk_flanked"],
        );
        static ZZ: crate::stock::Stock =
            crate::stock::Stock::new("zz_nav_graph.gd", &["can_walk_straight"]);
        let flanks = ZZ.extends(nav);
        if !BASE.extends(nav)
            || (flanks && (ZZ.own(nav) != 0 || BASE.own(nav) & 2 != 0))
            || (!flanks && BASE.own(nav) != 0)
        {
            return None;
        }
        let line = crate::game_frame::obj(nav, "_line")?;
        if !Self::ready(line.clone(), nav.clone()) {
            return Some(false);
        }
        let native = line.get("_native_line").try_to::<Gd<Self>>().ok()?;
        let ratio = nav.get("straight_width_ratio").to::<f64>();
        let walk = native.bind();
        Some(if flanks {
            walk.walk_flanked(a, b, -1., ratio, 0.35, 0.5)
        } else {
            walk.walk(a, b, -1., ratio)
        })
    }

    /// `GSNpcNavLine._ready_for`: binds `line` to the walker of graph `g`'s filter when it holds none, another
    /// filter's, or (with the leg memo off) last frame's. False when the graph is not ready or nothing bound.
    #[func]
    fn ready(line: Gd<Object>, mut g: Gd<Object>) -> bool {
        crate::calls::hit("GSSimNavLine.ready");
        if !graph_ready(&mut g) {
            return false;
        }
        let filter = g.get("filter");
        let stale = line.get("_native_line").is_nil()
            || line.get("_native_filter") != filter
            || (!g.get("memo_legs").booleanize()
                && line.get("_loaded_frame").try_to::<i64>().unwrap_or(-1)
                    != godot::classes::Engine::singleton().get_process_frames() as i64);
        if stale {
            bind_graph(&mut g, &filter);
        }
        !line.get("_native_line").is_nil()
    }

    /// `GSNpcNavSmooth.leg_memo`: the leg memo kept on the current filter's `AStar3D` for `corridor`, or nil when
    /// graph `g` remembers none. A memo over `max` entries starts again.
    #[func]
    fn leg_memo(mut g: Gd<Object>, corridor: f64, max: i64) -> Variant {
        crate::calls::hit("GSSimNavLine.leg_memo");
        let ready = graph_ready(&mut g);
        if !g.get("memo_legs").booleanize() || !ready {
            if ready {
                let filter = g.get("filter");
                bind_graph(&mut g, &filter);
            } else {
                g.call("_unbind_line", &[]);
            }
            return Variant::nil();
        }
        let filter = g.get("filter");
        let astar = bind_graph(&mut g, &filter);
        let Ok(Some(mut search)) = astar.try_to::<Option<Gd<Object>>>() else {
            return Variant::nil();
        };

        let key = if corridor < 0.0 {
            StringName::from("gs_legs")
        } else {
            StringName::from(&format!("gs_legs_{corridor}"))
        };
        let kept = search
            .has_meta(&key)
            .then(|| search.get_meta(&key))
            .filter(|memo| {
                memo.try_to::<godot::builtin::VarDictionary>()
                    .is_ok_and(|d| {
                        !d.is_empty()
                            && d.get(&StringName::from("count").to_variant())
                                .and_then(|n| n.try_to::<i64>().ok())
                                .unwrap_or(0)
                                <= max
                    })
            });
        if let Some(memo) = kept {
            return memo;
        }
        let mut memo = godot::builtin::VarDictionary::new();
        memo.set(&StringName::from("count").to_variant(), &0i64.to_variant());
        search.set_meta(&key, &memo.to_variant());
        memo.to_variant()
    }
}
