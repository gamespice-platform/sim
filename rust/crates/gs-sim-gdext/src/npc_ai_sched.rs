//! `GSSimNpcAiSched`: the walk `GSNpcAiScheduler.advance` makes over every brain ([`gs_sim_npcai::sched`]).
//!
//! It holds nothing: the scheduler keeps its slots' columns as packed arrays, and script still
//! retiers, grants and defers the few slots named here, so a game's hooks run where they did.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::sched;

/// The scheduler's walk and its nearest-player distance.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiSched {}

#[godot_api]
impl GSSimNpcAiSched {
    /// The slots script has work for at [param tick], in slot order: first how many slots were
    /// skipped, then per slot its index times two, plus one when it is due a retier.
    #[func]
    fn sweep(
        &self,
        mix: PackedInt64Array,
        interval: PackedInt32Array,
        busy: PackedByteArray,
        tick: i64,
        retier_every: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcAiSched.sweep");
        let mut out = vec![0_i32];
        let skipped = sched::sweep(
            mix.as_slice(),
            interval.as_slice(),
            busy.as_slice(),
            tick,
            retier_every,
            |i, retier| out.push(i as i32 * 2 + i32::from(retier)),
        );
        out[0] = skipped as i32;
        PackedInt32Array::from(out)
    }

    /// The distance from [param at] to the nearest of [param players], INF with none.
    #[func]
    fn nearest(&self, players: PackedVector3Array, at: Vector3) -> f64 {
        crate::calls::hit("GSSimNpcAiSched.nearest");
        let players = players.as_slice().iter().map(|p| Vec3::new(p.x, p.y, p.z));
        sched::nearest(players, Vec3::new(at.x, at.y, at.z))
    }
}
