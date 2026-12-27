//! `GSSimNpcAiSched`: the walk `GSNpcAiScheduler.advance` makes over every brain ([`gs_sim_npcai::sched`]).
//!
//! The scheduler keeps its slots' columns as packed arrays. Script gathers the due brains' positions
//! and hooks, [method retier] tiers them in one call, and script grants and defers them.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::sched;

/// The scheduler's walk and its level-of-detail tiers.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiSched {
    bands: sched::Bands,
}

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

    /// The bands [method retier] tiers by, as `GSNpcAiSchedulerConfig` holds them.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn set_bands(
        &mut self,
        full: f64,
        mid: f64,
        far: f64,
        hysteresis: f64,
        unseen_penalty: i32,
        engaged_max: i32,
        idle: i32,
        interval1: i32,
        interval2: i32,
        interval3: i32,
    ) {
        crate::calls::hit("GSSimNpcAiSched.set_bands");
        self.bands = sched::Bands {
            full,
            mid,
            far,
            hysteresis,
            unseen_penalty,
            engaged_max,
            idle,
            interval1,
            interval2,
            interval3,
        };
    }

    /// Per due brain, its tier then its think interval. `at`, `current` and `flags` are parallel;
    /// flags bit 0 is engaged (alerted or has a target), bit 1 is seen by no player.
    #[func]
    fn retier(
        &self,
        players: PackedVector3Array,
        at: PackedVector3Array,
        current: PackedInt32Array,
        flags: PackedByteArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcAiSched.retier");
        let players = players.as_slice();
        let brains = at.as_slice().iter().zip(current.as_slice()).zip(flags.as_slice());
        let mut out = Vec::with_capacity(at.len() * 2);
        for ((at, &current), &flags) in brains {
            let at = Vec3::new(at.x, at.y, at.z);
            let near = (!players.is_empty())
                .then(|| sched::nearest(players.iter().map(|p| Vec3::new(p.x, p.y, p.z)), at));
            let (tier, interval) = self.bands.retier(near, current, flags & 1 != 0, flags & 2 != 0);
            out.push(tier);
            out.push(interval);
        }
        PackedInt32Array::from(out)
    }
}
