//! `GSSimBotThinkMt`: the perceive step of every bot's think in one call, the scans and choices on
//! a thread pool (FC `bot_native_think_mt`). Each mind's sight cache and scan are moved out on the
//! main thread into plain data, so nothing on a pool thread touches the engine; a choice that needs
//! a sight answer it does not have stops, the main thread casts that bot's rays (its own query, the
//! same chest-then-head order as `perceive`) and the choice goes on, until every bot has chosen.
//! Each bot's answer is its own and written by its index: the same rows as `perceive_held`, to the
//! bit, whatever the thread count.

use crate::bots::Packed;
use crate::brain::{
    CLOSE_NOTICE, GSSimBotMind, ask_pair, ask_row, direct_conf, held_far, lod_reuse, v3,
};
use crate::sight::SightQuery;
use godot::prelude::*;
use gs_sim_bots::choose::{Pick, choose};
use gs_sim_bots::{Found, Query, candidates_grid};
use gs_sim_brain::aim::direction;
use std::collections::HashMap;
use std::sync::Arc;

/// One bot's row in [`GSSimBotThinkMt::perceive_all`]: `perceive_held`'s arguments in order
/// (me_id, me_team, eye x, y, z, yaw, pitch, half_fov_deg, sight, target_id, flags, now, stamp).
pub const STRIDE: usize = 13;

/// Stateless: one per caller is enough.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotThinkMt {}

#[godot_api]
impl GSSimBotThinkMt {
    /// The row stride of [`Self::perceive_all`].
    #[constant]
    const ROW: i64 = STRIDE as i64;

    /// `perceive_held` for every mind in `minds` (GSSimBotMind, each holding its senses), one
    /// [`STRIDE`] row each in `rows`, `los` the world's sight for all of them, the scans on up to
    /// `threads` threads (0 or 1: this one). Returns [chosen row or -1, dead] per mind, or
    /// [-2, -2] where the mind could not perceive here (nothing held, rows that do not match:
    /// the brain then perceives itself); every row -2 when `rows` is not `minds` long.
    #[func]
    fn perceive_all(
        &self,
        minds: VarArray,
        rows: PackedFloat64Array,
        los: Callable,
        threads: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBotThinkMt.perceive_all");
        let rows = rows.as_slice();
        let n = minds.len();
        if rows.len() != n * STRIDE {
            return PackedInt32Array::from(vec![-2i32; n * 2].as_slice());
        }
        let mut asked = Vec::with_capacity(n);
        for i in 0..n {
            if let Ok(mind) = minds.at(i).try_to::<Gd<GSSimBotMind>>() {
                asked.push((mind, i));
            }
        }
        let out = perceive_rows(asked, rows, STRIDE, n, &los, threads.max(0) as usize);
        PackedInt32Array::from(out.as_slice())
    }
}

/// [`GSSimBotThinkMt::perceive_all`] for the minds in `asked` (each with its row's index), rows of
/// `stride` values that begin with [`STRIDE`]'s; [row, dead] for each of `n` rows, -2 where not
/// asked or not possible.
pub(crate) fn perceive_rows(
    asked: Vec<(Gd<GSSimBotMind>, usize)>,
    rows: &[f64],
    stride: usize,
    n: usize,
    los: &Callable,
    threads: usize,
) -> Vec<i32> {
    let mut out = vec![-2i32; n * 2];
    let mut works = Vec::with_capacity(n);
    let mut queries = Vec::with_capacity(n);
    let mut owners = Vec::with_capacity(n);
    for (mut mind, i) in asked {
        let taken = take(&mut mind.bind_mut(), &rows[i * stride..i * stride + STRIDE]);
        if let Some((work, query)) = taken {
            works.push(work);
            queries.push(query);
            owners.push((mind, i));
        }
    }
    let direct = direct_conf(los);
    loop {
        crate::pool::each(&mut works, threads, Work::step);
        let mut asked = false;
        for (w, query) in works.iter_mut().zip(queries.iter_mut()) {
            if let Some(Pick::Need(row)) = w.pick {
                // Pair sight (flag 4) answers from the tick's pair cache when another bot asked
                // first; it is asked here, not on the pool, so the sight cache fills as in
                // `perceive_held`.
                let seen = if w.pair {
                    let me_row = w.held.row_of(w.query.me_id);
                    let me_id = w.query.me_id;
                    ask_pair(
                        query, &direct, los, me_id, w.eye, me_row, &w.held, row, w.stamp,
                    )
                } else {
                    ask_row(query, &direct, los, w.eye, &w.held, row)
                };
                w.sight
                    .insert(w.held.table.ids[row], (w.now, seen, w.stamp));
                w.pick = None;
                asked = true;
            }
        }
        if !asked {
            break;
        }
    }
    for ((w, query), (mut mind, i)) in works.into_iter().zip(queries).zip(owners) {
        out[i * 2] = match w.pick {
            Some(Pick::Chosen(row)) => row,
            _ => -1,
        };
        out[i * 2 + 1] = w.found.target_dead as i32;
        let mut m = mind.bind_mut();
        m.sight = w.sight;
        m.found = w.found;
        m.rows = w.rows;
        m.query = query;
    }
    out
}

/// One bot's perceive as plain data (sendable to a pool thread).
struct Work {
    held: Arc<Packed>,
    sight: HashMap<i64, (f64, bool, i64)>,
    found: Found,
    rows: Vec<u32>,
    query: Query,
    eye: Vector3,
    far: f64,
    far_reuse: f64,
    target_id: i64,
    visible: bool,
    through: bool,
    pair: bool,
    now: f64,
    stamp: i64,
    scanned: bool,
    pick: Option<Pick>,
}

/// Moves `mind`'s sight cache, scan and query out for row `r`; `None` (the mind untouched)
/// where `perceive_held` would answer nothing.
fn take(mind: &mut GSSimBotMind, r: &[f64]) -> Option<(Work, SightQuery)> {
    let held = mind.held.clone()?;
    let len = held.table.len();
    if held.eyes.len() != len || (mind.far > 0.0 && held.positions.len() != len) {
        return None;
    }
    let eye = Vector3::new(r[2] as f32, r[3] as f32, r[4] as f32);
    let target_id = r[9] as i64;
    let flags = r[10] as i64;
    let visible = flags & 1 != 0;
    let query = Query {
        me_id: r[0] as i64,
        me_team: r[1] as i64 as i32,
        eye: v3(eye),
        forward: direction(r[5], r[6]),
        half_fov_deg: r[7],
        sight: r[8],
        close_notice: CLOSE_NOTICE,
        target_id,
        visible,
    };
    let work = Work {
        held,
        sight: std::mem::take(&mut mind.sight),
        found: std::mem::take(&mut mind.found),
        rows: std::mem::take(&mut mind.rows),
        query,
        eye,
        far: mind.far,
        far_reuse: mind.far_reuse,
        target_id,
        visible,
        through: flags & 2 != 0,
        pair: flags & 4 != 0,
        now: r[11],
        stamp: r[12] as i64,
        scanned: false,
        pick: None,
    };
    Some((work, std::mem::take(&mut mind.query)))
}

impl Work {
    /// Scans once, then chooses as far as the sight cache answers.
    fn step(&mut self) {
        if matches!(self.pick, Some(Pick::Chosen(_))) {
            return;
        }
        let held = &*self.held;
        if !self.scanned {
            candidates_grid(
                &held.table,
                &held.grid,
                &self.query,
                &mut self.found,
                &mut self.rows,
            );
            self.scanned = true;
            // A dead visible target is forgotten before the choice (the script's _forget_target).
            if self.found.target_dead {
                self.visible = false;
                self.target_id = -1;
            }
        }
        let sight = &self.sight;
        let (eye, target_id, now, stamp) = (self.query.eye, self.target_id, self.now, self.stamp);
        let (far, far_reuse) = (self.far, self.far_reuse);
        let pick = choose(
            &mut self.found,
            &held.table,
            target_id,
            self.visible,
            self.through,
            |row| {
                let reuse = lod_reuse(held, row, eye, target_id, far, far_reuse);
                held_far(sight, held.table.ids[row], now, stamp, reuse)
            },
        );
        self.pick = Some(pick);
    }
}
