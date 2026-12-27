//! `GSSimBotThinkAll`: the senses and the decision of every bot in one call (gs-bot's
//! `GSBotThinkAll`). What `perceive_held`, `sense` and `think_act` do per mind, over one packed row
//! a bot: the scans on the thread pool ([`crate::think_mt::perceive_rows`]), the rest here in row
//! order, because a think may ask the game (sight, routes) on the main thread. Each mind draws from
//! its own streams, so the answers are the three calls' to the bit. A bot that got to its target or
//! lost it to a death is only sensed, as the script's `_on_engaged` and `_target_down` come first,
//! unless its row says the mind does those too ([`opt::MARKS`]).

use crate::bot_jobs::Jobs;
use crate::bots::{GSSimBotSenses, Packed};
use crate::brain::GSSimBotMind;
use crate::brain_think::{Asked, ROW_LEN, flag};
use crate::think_mt::perceive_rows;
use godot::prelude::*;
use gs_sim_brain::memory::event;
use std::sync::Arc;

pub(crate) const ROW: usize = 40;
pub(crate) const SENSED: usize = 8;
pub(crate) const ANSWER: usize = 1 + SENSED + ROW_LEN;

/// A row's option bits (value 31).
pub(crate) mod opt {
    pub const URGENT: i64 = 1;
    pub const PRESSES: i64 = 2;
    pub const TETHERED: i64 = 4;
    pub const STYLE: i64 = 8;
    pub const FETCH: i64 = 16;
    pub const WAYS: i64 = 32;
    pub const RIDING: i64 = 64;
    pub const GROUNDED: i64 = 128;
    pub const WALL_RUNNING: i64 = 256;
    pub const AIR_JUMP: i64 = 512;
    pub const BLIND: i64 = 1024;
    /// The mind engages, lets go and hides by itself: script takes that from `row_marks`.
    pub const MARKS: i64 = 2048;
    /// The mind picks its next waypoint itself, among `set_places`' places.
    pub const PICKS: i64 = 4096;
    /// The mind probes for walls and frees a stuck bot itself (`set_wall`, `set_walkable`).
    pub const FREES: i64 = 8192;
}

/// `sense`'s flag for a think that keeps last think's scan.
pub(crate) const SKIP_SCAN: i64 = 8;

/// Stateless: one per caller is enough.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotThinkAll {}

#[godot_api]
impl GSSimBotThinkAll {
    /// The row stride of [`Self::think_all`].
    #[constant]
    const ROW: i64 = ROW as i64;

    /// The stride of its answer.
    #[constant]
    const ANSWER: i64 = ANSWER as i64;

    /// One think of every mind in `minds` (GSSimBotMind) on `senses`' bodies, `velocities` theirs
    /// row for row. `rows` holds [`Self::ROW`] values a mind: `perceive_all`'s 13, `sense`'s flags,
    /// dt, the brain's and the style's stream counters, magazine, shot speed, the goal, its face,
    /// the waypoint and the target's last seen velocity (x, y, z each, a goal at infinity is
    /// none), the options (`opt`), the calm mode, health, position and velocity. `sounds` are
    /// heard up to `newest`; `los` is the world's sight; the scans take up to `threads` threads.
    ///
    /// Returns [`Self::ANSWER`] values a mind: 0 it did not think (nothing changed), 1 it only
    /// sensed, 2 it thought whole; then `sense`'s 8 and `think_act`'s 28. All 0 where the sizes do
    /// not match.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn think_all(
        &self,
        senses: Gd<GSSimBotSenses>,
        minds: VarArray,
        rows: PackedFloat64Array,
        velocities: PackedVector3Array,
        los: Callable,
        sounds: PackedFloat64Array,
        newest: i64,
        threads: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotThinkAll.think_all");
        let n = minds.len();
        let rows = rows.as_slice();
        let mut out = vec![0.0f64; n * ANSWER];
        let held = senses.bind().share();
        let len = held.table.len();
        let whole = held.eyes.len() == len && held.positions.len() == len;
        if !whole || velocities.len() != len || rows.len() != n * ROW {
            return PackedFloat64Array::from(out.as_slice());
        }
        let mut thinkers = Vec::with_capacity(n);
        let mut scans = Vec::with_capacity(n);
        for i in 0..n {
            let Ok(mut mind) = minds.at(i).try_to::<Gd<GSSimBotMind>>() else {
                continue;
            };
            let row = &rows[i * ROW..(i + 1) * ROW];
            mind.bind_mut().held = Some(Arc::clone(&held));
            if row[31] as i64 & opt::BLIND == 0 && row[13] as i64 & SKIP_SCAN == 0 {
                scans.push((mind.clone(), i));
            }
            thinkers.push((mind, i));
        }
        let picks = perceive_rows(scans, rows, ROW, n, &los, threads.max(0) as usize);
        for (mut mind, i) in thinkers {
            let row = &rows[i * ROW..(i + 1) * ROW];
            let pick = &picks[i * 2..i * 2 + 2];
            // -2: not scanned (blind or skipping), which `sense_core` knows by itself.
            let pick = if pick[0] == -2 { &[][..] } else { pick };
            think(
                &mut mind.bind_mut(),
                &held,
                row,
                velocities.as_slice(),
                &los,
                pick,
                (sounds.as_slice(), newest),
                &|| row[18],
                None,
                &mut out[i * ANSWER..(i + 1) * ANSWER],
            );
        }
        PackedFloat64Array::from(out.as_slice())
    }
}

fn vec3(r: &[f64], at: usize) -> Vector3 {
    Vector3::new(r[at] as f32, r[at + 1] as f32, r[at + 2] as f32)
}

/// One bot's senses and decision from its row, into its answer; returns the flags it thought with
/// (0 when it only sensed). `speed` is its shot's, asked only for a target.
#[allow(clippy::too_many_arguments)]
pub(crate) fn think(
    mind: &mut GSSimBotMind,
    held: &Arc<Packed>,
    r: &[f64],
    velocities: &[Vector3],
    los: &Callable,
    pick: &[i32],
    (sounds, newest): (&[f64], i64),
    speed: &dyn Fn() -> f64,
    jobs: Option<&mut Jobs>,
    out: &mut [f64],
) -> i64 {
    let (eye, here) = (vec3(r, 2), vec3(r, 34));
    let (yaw, pitch, now) = (r[5], r[6], r[11]);
    let Some(sensed) = mind.sense_core(
        held,
        eye,
        here,
        yaw,
        pitch,
        r[13] as i64,
        now,
        r[12] as i64,
        los,
        pick,
        sounds,
        newest,
        r[15] as i64,
    ) else {
        return 0;
    };
    out[0] = 1.0;
    out[1..=SENSED].copy_from_slice(&sensed);
    let (events, options) = (sensed[1] as u32, r[31] as i64);
    let marks = options & opt::MARKS != 0;
    let mut style_counter = r[16];
    if events & (event::ENGAGED | event::DOWN) != 0 {
        if !marks {
            return 0;
        }
        if options & opt::STYLE != 0 {
            style_counter = mind.style_sensed(events, style_counter as i64) as f64;
        }
    }
    let mut counter = sensed[2];
    let planned;
    let r = match jobs.and_then(|j| mind.plan_due(j, counter)) {
        Some(drawn) => {
            counter = drawn;
            out[3] = drawn;
            planned = mind.resident.row;
            &planned[..]
        }
        None => r,
    };
    let mut q = asked(held, r, velocities, sensed[0], (eye, here), speed);
    q.style_counter = style_counter as i64;
    if marks && sensed[0] >= 0.0 {
        let e = held.eyes[sensed[0] as usize];
        q.cover = Some((los, Vector3::new(e.x, e.y, e.z)));
    }
    let acted = mind.think_core(&q, yaw, pitch, counter, style_counter);
    out[0] = 2.0;
    out[1 + SENSED..].copy_from_slice(&acted);
    q.flags
}

/// `GSBotBrain._think_native`'s arguments for the target in `row` (-1 none).
fn asked(
    held: &Packed,
    r: &[f64],
    velocities: &[Vector3],
    row: f64,
    (eye, here): (Vector3, Vector3),
    speed: &dyn Fn() -> f64,
) -> Asked<'static> {
    let options = r[31] as i64;
    let on = |bit: i64| options & bit != 0;
    let set = |bit: i64, flag: i64| if on(bit) { flag } else { 0 };
    let goal = vec3(r, 19);
    let free = goal.x.is_infinite();
    let mut q = Asked {
        flags: set(opt::GROUNDED, flag::GROUNDED)
            | set(opt::WALL_RUNNING, flag::WALL_RUNNING)
            | set(opt::AIR_JUMP, flag::AIR_JUMP_READY)
            | set(opt::RIDING, flag::RIDING)
            | set(opt::WAYS, flag::WAYS)
            | set(opt::FREES, flag::FREES),
        mode: -1,
        eye,
        here,
        velocity: vec3(r, 37),
        to: goal,
        a: vec3(r, 22),
        b: vec3(r, 28),
        c: Vector3::ZERO,
        style_counter: r[16] as i64,
        now: r[11],
        dt: r[14],
        projectile_speed: 0.0,
        health: r[33],
        magazine: r[17],
        cover: None,
    };
    if row >= 0.0 {
        let i = row as usize;
        let (point, at) = (held.table.points[i], held.positions[i]);
        q.flags |= flag::SEEN | set(opt::PRESSES, flag::PRESS);
        if on(opt::URGENT) && !free {
            q.flags |= flag::GOING;
        }
        if on(opt::STYLE) && !on(opt::URGENT) && !on(opt::PRESSES) {
            q.flags |= flag::STYLE;
        }
        q.a = Vector3::new(point.x, point.y, point.z);
        q.b = velocities[i];
        q.c = Vector3::new(at.x, at.y, at.z);
        q.projectile_speed = speed();
        return q;
    }
    if free {
        q.to = vec3(r, 25);
        q.flags |= set(opt::PICKS, flag::PICK);
    }
    q.mode = r[32] as i64;
    q.flags |= set(opt::FETCH, flag::FETCH) | set(opt::TETHERED, flag::TETHERED);
    if on(opt::STYLE) {
        q.flags |= flag::STYLE;
        if free && !on(opt::TETHERED) {
            q.flags |= flag::FREE;
        }
    }
    q
}
