//! `GSSimNpcAiAvoid`: `GSNpcAiAvoidance`'s separation pass ([`gs_sim_npcai::avoid::Avoid`]), held natively.
//!
//! The avoidance fills its packed agent table each advance as before and hands it over with
//! [method load]; each steer then asks [method steer] instead of walking the grid in script. One
//! object per avoidance node: steers run on the node's own thread, one after another.

use godot::prelude::*;
use gs_sim_npcai::avoid::{Avoid, Settings};

/// The tick's agent table, its grid and the separation steer.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiAvoid {
    avoid: Avoid,
}

#[godot_api]
impl GSSimNpcAiAvoid {
    /// `GSNpcAiAvoidanceConfig`'s numbers the pass reads.
    #[func]
    fn settings(
        &mut self,
        horizon: f64,
        max_neighbours: i64,
        neighbour_range: f64,
        max_scan: i64,
        min_forward: f64,
        cell_size: f64,
    ) {
        crate::calls::hit("GSSimNpcAiAvoid.settings");
        self.avoid.settings = Settings {
            horizon,
            max_neighbours,
            neighbour_range,
            max_scan,
            min_forward,
            cell_size,
        };
    }

    /// The tick's table (the first [param count] of each array) and its grid, `_rebuild_grid`'s work.
    #[func]
    fn load(
        &mut self,
        px: PackedFloat32Array,
        pz: PackedFloat32Array,
        vx: PackedFloat32Array,
        vz: PackedFloat32Array,
        rr: PackedFloat32Array,
        count: i64,
    ) {
        crate::calls::hit("GSSimNpcAiAvoid.load");
        let n = usize::try_from(count).unwrap_or(0);
        self.avoid.load(
            px.as_slice(),
            pz.as_slice(),
            vx.as_slice(),
            vz.as_slice(),
            rr.as_slice(),
            n,
        );
    }

    /// `_steer_own`: the velocity agent [param index] at [param pos] with [param radius] should use
    /// instead of [param want].
    #[func]
    fn steer(&mut self, index: i64, pos: Vector3, radius: f64, want: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcAiAvoid.steer");
        let out = self
            .avoid
            .steer(index, pos.x, pos.z, radius, [want.x, want.y, want.z]);
        Vector3::new(out[0], out[1], out[2])
    }

    /// The counters since the last take (scanned, avoided, pushed), cleared: the avoidance folds them
    /// into its own once a tick, without an array.
    #[func]
    fn take_stats(&mut self) -> Vector3i {
        crate::calls::hit("GSSimNpcAiAvoid.take_stats");
        let s = std::mem::take(&mut self.avoid.stats);
        let clamp = |v: i64| v.clamp(0, i64::from(i32::MAX)) as i32;
        Vector3i::new(clamp(s.scanned), clamp(s.avoided), clamp(s.pushed))
    }
}
