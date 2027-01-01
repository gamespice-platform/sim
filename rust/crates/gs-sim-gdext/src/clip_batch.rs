//! `GSSimClipBatch`: every drawn figure's clip step in one call, the stepping on a thread pool.
//!
//! A figure's clip step (`GSSimClipPlayer.stride_step`: the matched rate, then `advance`) is pure
//! arithmetic on its player, so each player is moved out of its `GSSimClipPlayer` into plain data,
//! stepped on the pool (`threads` of them; this thread for 0 or 1, and always on the web), and moved
//! back; the bones every step posed are then written into the skeletons here, on the main thread,
//! one figure after another. The pose is the one the single calls make. Drawing only.

use godot::prelude::*;
use gs_sim_clips::{ClipSet, Player, stride};
use std::sync::Arc;

use crate::clips::GSSimClipPlayer;

/// Arguments per `step` call: player, clip, stride table, speed, dt, back, max rate, span.
const STRIDE: usize = 8;

/// One figure's step as plain data.
pub(crate) struct Job {
    pub(crate) player: Player,
    pub(crate) set: Arc<ClipSet>,
    pub(crate) clip: Option<usize>,
    pub(crate) table: Vec<f32>,
    pub(crate) gait: stride::Gait,
    pub(crate) matched: f64,
}

impl Job {
    pub(crate) fn run(&mut self) {
        self.matched = gs_sim_clips::stride_step(
            &mut self.player,
            &self.set,
            self.clip,
            &self.table,
            self.gait,
        );
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimClipBatch {}

#[godot_api]
impl GSSimClipBatch {
    /// `GSSimClipPlayer.stride_step` for each figure in [param calls], eight entries a figure (the
    /// player, then `stride_step`'s seven arguments), in order, on up to [param threads] threads.
    /// Returns each matched rate (NaN: not playing that clip, or nothing to read; also for a call
    /// with no player). A player named twice is stepped once.
    #[func]
    fn step(&self, calls: VarArray, threads: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimClipBatch.step");
        let c: Vec<Variant> = calls.iter_shared().collect();
        let mut out = PackedFloat64Array::new();
        let mut jobs: Vec<Job> = Vec::new();
        let mut owners: Vec<Gd<GSSimClipPlayer>> = Vec::new();
        let mut slot: Vec<Option<usize>> = Vec::new();
        for f in c.as_chunks::<STRIDE>().0 {
            let mut taken = None;
            if let Ok(mut owner) = f[0].try_to::<Gd<GSSimClipPlayer>>() {
                let clip: StringName = f[1].try_to_relaxed().unwrap_or_default();
                let num = |i: usize| f[i].try_to_relaxed::<f64>().unwrap_or(0.0);
                let table: PackedFloat32Array = f[2].try_to().unwrap_or_default();
                let got = owner.bind_mut().take_job(&clip);
                if let Some((player, set, which)) = got {
                    jobs.push(Job {
                        player,
                        set,
                        clip: which,
                        table: table.to_vec(),
                        gait: stride::Gait {
                            speed: num(3),
                            dt: num(4),
                            back: num(5),
                            max_rate: num(6),
                            span: num(7),
                        },
                        matched: f64::NAN,
                    });
                    owners.push(owner);
                    taken = Some(jobs.len() - 1);
                }
            }
            slot.push(taken);
        }
        crate::pool::each(&mut jobs, threads.max(0) as usize, Job::run);
        let matched: Vec<f64> = jobs.iter().map(|j| j.matched).collect();
        for (mut owner, job) in owners.into_iter().zip(jobs) {
            owner.bind_mut().put_job(job.player);
        }
        for s in slot {
            out.push(s.map_or(f64::NAN, |i| matched[i]));
        }
        out
    }
}
