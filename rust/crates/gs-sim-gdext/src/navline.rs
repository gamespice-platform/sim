//! `GSSimNavLine`: GameSpice NPC's `GSNpcNavLine.can_walk_straight` over one filter's snapshot of a nav
//! graph. Loaded once on the main thread ([method load]); read-only after, so path smoothing on worker
//! threads may share it. The script stays the fallback (no library, the web build, or `npc_native_nav`
//! off) and Zombie Zone's parity run holds the two to the same answer over thousands of legs.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navbuild::line::LineGraph;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavLine {
    graph: Option<LineGraph>,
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
    fn load(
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
}
