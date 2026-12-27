//! `GSSimNpcAiSched`: `GSNpcAiScheduler`'s slots, grants and budget ([`gs_sim_npcai::sched`]).
//!
//! Slot indices match the script's list. Script gathers what only it knows (positions, the hooks,
//! who is alive) in batches; a granted brain makes one [method admit] and one [method finish].

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_npcai::sched;

/// The scheduler's walk and its level-of-detail tiers.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiSched {
    bands: sched::Bands,
    gate: sched::Gate,
    /// The last [method candidates], kept for [method grant].
    due: Vec<usize>,
    owed_due: usize,
}

#[godot_api]
impl GSSimNpcAiSched {
    /// Appends a slot that last thought at `now`.
    #[func]
    fn add(&mut self, mix: i64, now: f64) {
        crate::calls::hit("GSSimNpcAiSched.add");
        self.gate.add(mix, now);
    }

    /// Removes a slot; the last one takes its index.
    #[func]
    fn remove(&mut self, index: i64) {
        crate::calls::hit("GSSimNpcAiSched.remove");
        self.gate.remove(index as usize);
    }

    #[func]
    fn begin(&mut self) {
        crate::calls::hit("GSSimNpcAiSched.begin");
        self.gate.begin();
    }

    #[func]
    fn forget_owed(&mut self) {
        crate::calls::hit("GSSimNpcAiSched.forget_owed");
        self.gate.forget_owed();
    }

    #[func]
    fn set_est_cost(&mut self, us: f64) {
        crate::calls::hit("GSSimNpcAiSched.set_est_cost");
        self.gate.est_cost_us = us;
    }

    #[func]
    fn est_cost(&self) -> f64 {
        crate::calls::hit("GSSimNpcAiSched.est_cost");
        self.gate.est_cost_us
    }

    #[func]
    fn owed(&self) -> i64 {
        crate::calls::hit("GSSimNpcAiSched.owed");
        self.gate.owed() as i64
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

    /// The slots due a retier at `tick`.
    #[func]
    fn due_retier(&self, tick: i64, every: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcAiSched.due_retier");
        self.gate.due_retier(tick, every).map(|i| i as i32).collect()
    }

    /// Tiers the slots `indices`, returning each one's new tier. `at` and `flags` are parallel;
    /// flags bit 0 is engaged (alerted or has a target), bit 1 is seen by no player.
    #[func]
    fn retier(
        &mut self,
        players: PackedVector3Array,
        indices: PackedInt32Array,
        at: PackedVector3Array,
        flags: PackedByteArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcAiSched.retier");
        let players = players.as_slice();
        let brains = indices.as_slice().iter().zip(at.as_slice()).zip(flags.as_slice());
        let mut out = Vec::with_capacity(indices.len());
        for ((&i, at), &flags) in brains {
            let at = Vec3::new(at.x, at.y, at.z);
            let near = (!players.is_empty())
                .then(|| sched::nearest(players.iter().map(|p| Vec3::new(p.x, p.y, p.z)), at));
            out.push(self.gate.retier(
                i as usize,
                &self.bands,
                near,
                flags & 1 != 0,
                flags & 2 != 0,
            ));
        }
        PackedInt32Array::from(out)
    }

    /// First how many slots were skipped, then the ones [method grant] wants an alive byte for.
    #[func]
    fn candidates(&mut self, tick: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcAiSched.candidates");
        self.due.clear();
        let (owed, skipped) = self.gate.candidates(tick, &mut self.due);
        self.owed_due = owed;
        std::iter::once(skipped as i32)
            .chain(self.due.iter().map(|&i| i as i32))
            .collect()
    }

    /// First how many were deferred, then the slots granted a think.
    #[func]
    fn grant(&mut self, alive: PackedByteArray, budget_us: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimNpcAiSched.grant");
        let mut out = vec![0_i32];
        let deferred = self.gate.grant(
            &self.due,
            self.owed_due,
            alive.as_slice(),
            budget_us,
            |i| out.push(i as i32),
        );
        out[0] = deferred as i32;
        PackedInt32Array::from(out)
    }

    /// Grants the slot this tick unless it sleeps or already waits.
    #[func]
    fn wake(&mut self, index: i64) -> bool {
        crate::calls::hit("GSSimNpcAiSched.wake");
        self.gate.wake(index as usize)
    }

    /// The delta a granted brain thinks with; -1 without a grant, -2 when the frame is full.
    #[func]
    fn admit(
        &mut self,
        index: i64,
        now: f64,
        active_from: f64,
        max_catchup: f64,
        budget_us: f64,
        now_us: i64,
    ) -> f64 {
        crate::calls::hit("GSSimNpcAiSched.admit");
        let index = index as usize;
        match self
            .gate
            .admit(index, now, active_from, max_catchup, budget_us, now_us)
        {
            (Some(dt), _) => dt.max(0.0),
            (None, true) => -2.0,
            (None, false) => -1.0,
        }
    }

    /// Ends a think, returning the frame's microseconds, or -1 if the slot was not admitted.
    #[func]
    fn finish(&mut self, index: i64, now_us: i64) -> i64 {
        crate::calls::hit("GSSimNpcAiSched.finish");
        self.gate.finish(index as usize, now_us).unwrap_or(-1)
    }
}
