//! `GSSimBotRows`: the batched bot think with the bots' rows resident in their minds. The script
//! writes a bot's row once ([`GSSimBotMind::row_load`]); from then on a think derives what moves
//! (body, view, clock, memory, stream counters) from the tick's table and the mind, and the script
//! is only told of thinks it has a part in. A think that did all its work here is *plain*: its
//! intent stays in the mind for whoever writes the commands ([`Resident::intent`]), and what the
//! script's mirrors missed is owed until it asks ([`GSSimBotMind::row_settle`]).

use crate::bot_jobs::{Job, Jobs};
use crate::bots::{GSSimBotSenses, Packed};
use crate::brain::{GSSimBotMind, gv, v3};
use crate::brain_think::{Body, flag, happened, stage};
use crate::brain_walk::event as way;
use crate::think_all::{ANSWER, ROW, SENSED, SKIP_SCAN, opt, think};
use crate::think_mt::perceive_rows;
use godot::prelude::*;
use gs_sim_brain::fight::Standoff;
use gs_sim_brain::memory::{Memory, event};
use gs_sim_brain::recall::did;
use gs_sim_brain::unstick;
use gs_sim_math::Vec3 as V3;
use std::sync::Arc;

/// Values a body in the table's `floats`, and where the ones read here are.
const FLOATS: usize = 5;
const VIEW_YAW: usize = 2;
const VIEW_PITCH: usize = 3;
const HEALTH: usize = 4;

/// The table's body flags.
mod body {
    pub const ALIVE: i32 = 1;
    pub const GROUNDED: i32 = 2;
    pub const WALL_RUNNING: i32 = 8;
    pub const AIR_JUMP: i32 = 16;
}

/// The first value of an answer whose think the script has no part in.
pub(crate) const PLAIN: f64 = 3.0;
/// The scan flag for "sight answers are shared between a pair of bodies", set per tick.
const PAIR_SIGHT: i64 = 4;
/// The tricks counted in `think_act`'s counts, four bits each from bit 8.
const TRICKS: usize = 6;
/// The throw button: the script empties the hand.
const THROW: i64 = 32;

/// The sense events that change nothing but the memory, which `row_settle` hands over whole: a hit
/// taken, a target seen or lost (and what the bot makes of the loss), a sound heard.
const REMEMBERED: u32 = event::HURT
    | event::LOST
    | event::PEEK
    | event::CHASE
    | event::GRENADE
    | event::SEEN
    | event::HEARD
    | event::CHASE_SOUND;
/// The marks of an engagement, plain where the row lets the mind make them ([`opt::MARKS`]):
/// `row_marks` hands them over.
const MARKED: u32 = event::REACT
    | event::ENGAGED
    | event::DOWN
    | event::HESITATE
    | event::STOP
    | event::CROUCH
    | event::COVER;
/// A style's phases.
const PHASES: usize = 5;
/// What a recall did, likewise; the thrown grenade is the script's.
const RECALLED: i64 = ((did::SEARCHED | did::HEARD_OUT | did::LEGS) as i64) << happened::DID;

/// `think_act`'s `what` for a calm think (`brain_think::calm`).
mod calm {
    pub const RECALLED: i64 = 5;
    pub const ROAMED: i64 = 6;
    pub const FETCHED: i64 = 7;
}

/// `think_act`'s `state` of a retreat.
const RETREAT: i64 = 2;

/// Where the plain thinks are counted for the brain's counters, in `row_settle`'s order.
mod tally {
    pub const THINKS: usize = 0;
    pub const STYLES: usize = 1;
    pub const FIGHTS: usize = 2;
    pub const GOING: usize = 3;
    pub const CALMS: usize = 4;
    pub const ACTED: usize = 5;
    pub const RECALLS: usize = 6;
    pub const ROAMS: usize = 7;
    pub const FETCHES: usize = 8;
    pub const LOOKS: usize = 9;
    pub const ROUTES: usize = 10;
    pub const CORNERS: usize = 11;
    pub const LEN: usize = 12;
}

/// A route a plain think asked for: where it leads, its corners and their rides.
pub(crate) type Road = (V3, Vec<V3>, Vec<i32>);

/// What the plain thinks since the last settle did that the script mirrors.
#[derive(Clone, Default)]
struct Owed {
    tally: [i64; tally::LEN],
    tricks: [i64; TRICKS],
    /// The style stream's counter and phase, once a style ran.
    style: Option<(f64, f64)>,
    /// The phases begun, and whether the body's marks moved: `row_marks`.
    begun: [i64; PHASES],
    marked: bool,
    scene: f64,
    scene_up: f64,
    /// The script's own pick-up plan was called off.
    cancelled: bool,
    /// The corners passed since the last route (or settle), and that route.
    passed: f64,
    road: Option<Road>,
    freed: Freed,
}

/// A bot's row, kept between thinks.
pub(crate) struct Resident {
    /// `think_all`'s row; its moving values are renewed every think.
    pub(crate) row: [f64; ROW],
    loaded: bool,
    /// Whether the row may serve the next think too, when this one is plain.
    keep: bool,
    /// The last think's clock (NaN before the first), and the longest step.
    at: f64,
    max_step: f64,
    scan_turn: i64,
    brain_id: i64,
    /// Where the bot is tied to and how far it may stray (infinity: nowhere).
    pub(crate) anchor: Vector3,
    pub(crate) leash: f64,
    /// The job, where the mind plans it.
    pub(crate) job: Job,
    /// Whether the mind holds the pick-up plan (else the script does).
    held_errand: bool,
    standoff: Standoff,
    /// The bot's row in the last table.
    hint: usize,
    /// The memory as the last think found it: what the script's mirrors are behind by at most.
    before: Memory,
    /// The body likewise.
    body_before: Body,
    answer: [f64; ANSWER],
    plain: bool,
    /// Plain thinks the script was not told of yet (`GSSimBotMind::row_told`).
    untold: i64,
    owed: Owed,
    /// The unstick's level after the last think (or when the row was written).
    level: i64,
}

impl Default for Resident {
    fn default() -> Self {
        Self {
            row: [0.0; ROW],
            loaded: false,
            keep: false,
            at: f64::NAN,
            max_step: 0.0,
            scan_turn: 0,
            brain_id: 0,
            anchor: Vector3::INF,
            leash: 0.0,
            job: Job::default(),
            held_errand: false,
            standoff: Standoff::default(),
            hint: 0,
            before: Memory::default(),
            body_before: Body::default(),
            answer: [0.0; ANSWER],
            plain: false,
            untold: 0,
            owed: Owed::default(),
            level: 0,
        }
    }
}

/// What a plain think wants of its body.
pub(crate) struct Wish {
    pub yaw: f64,
    pub pitch: f64,
    pub stick: Vector2,
    /// Fire, crouch, jump, walk, air jump, throw, use from bit 0 on.
    pub buttons: i64,
    /// The body it sees and fights, -1 none.
    pub target: i64,
}

impl Resident {
    /// The last think's wish, `None` when the script has it.
    pub(crate) fn intent(&self, memory: &Memory) -> Option<Wish> {
        let a = &self.answer[1 + SENSED..];
        self.plain.then(|| Wish {
            yaw: a[1],
            pitch: a[2],
            stick: Vector2::new(a[3] as f32, a[4] as f32),
            buttons: a[5] as i64,
            target: if memory.visible { memory.target_id } else { -1 },
        })
    }

    /// Renews what moved since the last think. `false`: the bot is not in the table, or a sound it
    /// must hear was not handed over, so the script thinks.
    fn renew(
        &mut self,
        (memory, body): (&Memory, &Body),
        held: &Packed,
        tick: &Tick,
        magazine: f64,
    ) -> bool {
        self.before = *memory;
        self.body_before = *body;
        let id = self.row[0] as i64;
        if held.table.ids.get(self.hint) != Some(&id) {
            let Some(at) = held.row_of(id) else {
                return false;
            };
            self.hint = at;
        }
        let i = self.hint;
        let flags = tick.flags[i];
        if flags & body::ALIVE == 0 || (memory.heard_seq != tick.newest && tick.sounds.is_empty()) {
            return false;
        }
        let floats = &tick.floats[i * FLOATS..(i + 1) * FLOATS];
        let (eye, here, speed) = (held.eyes[i], held.positions[i], tick.velocities[i]);
        let r = &mut self.row;
        if !floats[VIEW_YAW].is_nan() {
            r[5] = floats[VIEW_YAW];
            r[6] = if floats[VIEW_PITCH].is_nan() {
                0.0
            } else {
                floats[VIEW_PITCH]
            };
        }
        let blind = tick.now < memory.blind_until;
        let skip = !blind
            && !memory.visible
            && tick.scan_every > 1
            && (self.scan_turn + self.brain_id) % tick.scan_every != 0;
        let shared = r[13] as i64 & 2 | if tick.pair_sight { PAIR_SIGHT } else { 0 };
        r[1] = f64::from(held.table.teams[i]);
        put(r, 2, gv(eye));
        r[9] = memory.target_id as f64;
        r[10] = (shared | i64::from(memory.visible)) as f64;
        r[11] = tick.now;
        r[12] = tick.stamp as f64;
        r[13] = (shared | if skip { SKIP_SCAN } else { 0 }) as f64;
        r[14] = if self.at.is_nan() {
            0.0
        } else {
            (tick.now - self.at).clamp(0.0, self.max_step)
        };
        r[17] = magazine;
        r[33] = floats[HEALTH];
        put(r, 34, gv(here));
        put(r, 37, speed);
        let mut options = r[31] as i64
            & !(opt::TETHERED | opt::GROUNDED | opt::WALL_RUNNING | opt::AIR_JUMP | opt::BLIND);
        let strays = self.anchor != Vector3::INF
            && f64::from(gv(here).distance_to(self.anchor)) > self.leash;
        for (is, bit) in [
            (
                options & (opt::URGENT | opt::PRESSES) != 0 || strays,
                opt::TETHERED,
            ),
            (flags & body::GROUNDED != 0, opt::GROUNDED),
            (flags & body::WALL_RUNNING != 0, opt::WALL_RUNNING),
            (flags & body::AIR_JUMP != 0, opt::AIR_JUMP),
            (blind, opt::BLIND),
        ] {
            options |= if is { bit } else { 0 };
        }
        r[31] = options as f64;
        true
    }

    /// Whether the script has no part in the think just answered.
    fn is_plain(&self) -> bool {
        let (sensed, a) = self.answer[1..].split_at(SENSED);
        let marks = self.row[31] as i64 & opt::MARKS != 0;
        let known = REMEMBERED | if marks { MARKED } else { 0 };
        let quiet = happened::BUSY
            | happened::LOOKED
            | way::ROUTE
            | way::PICK
            | RECALLED
            | if marks { happened::FIRST_SHOT } else { 0 };
        self.keep
            && self.answer[0] == 2.0
            && a[0] == stage::DONE
            && sensed[1] as i64 & !i64::from(known) == 0
            && a[12] as i64 & !quiet == 0
            && a[5] as i64 & THROW == 0
            && (a[13] == 0.0 || freed_itself(a[13] as i64))
            && (marks || a[10] == 0.0)
    }

    /// Enters a plain think's results where the next think reads them, and what the script is owed.
    fn enter(&mut self, held: &Packed, velocities: &[Vector3], flags: i64) {
        let (sensed, a) = self.answer[1..].split_at(SENSED);
        let (r, owed) = (&mut self.row, &mut self.owed);
        let (now, options, events) = (r[11], r[31] as i64, a[12] as i64);
        self.at = now;
        if options & opt::BLIND == 0 {
            self.scan_turn += 1;
        }
        (r[5], r[6], r[15]) = (a[1], a[2], a[7]);
        let mut count = |what: usize, n: i64| owed.tally[what] += n;
        count(tally::THINKS, 1);
        count(tally::STYLES, i64::from(flags & flag::STYLE != 0));
        let sense = sensed[1] as i64;
        if flags & flag::STYLE != 0 || sense & i64::from(event::ENGAGED) != 0 {
            r[16] = a[8];
            owed.style = Some((a[8], a[9]));
        }
        owed.marked |= sense & i64::from(MARKED) != 0 || events & happened::FIRST_SHOT != 0;
        for (i, n) in owed.begun.iter_mut().enumerate() {
            *n += (a[10] as i64 >> i) & 1;
        }
        owed.scene = a[16];
        owed.scene_up = 0.0;
        if flags & flag::SEEN != 0 {
            let i = sensed[0] as usize;
            put(r, 28, velocities[i]);
            let (them, here) = (held.positions[i], held.positions[self.hint]);
            owed.scene_up = f64::from(them.y) - f64::from(here.y);
            self.standoff.step(here, 0.0, now);
            count(tally::FIGHTS, 1);
            let going =
                flags & flag::GOING != 0 || (flags & flag::PRESS != 0 && a[6] as i64 != RETREAT);
            count(tally::GOING, i64::from(going));
        } else {
            let what = a[15] as i64;
            count(tally::CALMS, 1);
            count(tally::ACTED, i64::from(what != 0));
            count(tally::RECALLS, i64::from(what == calm::RECALLED));
            count(tally::ROAMS, i64::from(what == calm::ROAMED));
            count(tally::FETCHES, i64::from(what == calm::FETCHED));
        }
        count(tally::LOOKS, i64::from(events & happened::LOOKED != 0));
        count(tally::ROUTES, i64::from(events & way::ROUTE != 0));
        count(tally::CORNERS, a[11] as i64);
        if events & happened::LOOKED == 0 && events & happened::BUSY != 0 && !self.held_errand {
            owed.cancelled = true;
        }
        let tricks = a[14] as i64;
        for (i, n) in owed.tricks.iter_mut().enumerate() {
            *n += (tricks >> (8 + 4 * i)) & 15;
        }
    }
}

/// Whether a stuck bot's think has all of it on the intent already. One given up on is told.
fn freed_itself(stuck: i64) -> bool {
    stuck & unstick::APPLIED != 0 && stuck & unstick::STRANDED == 0
}

/// What the plain thinks of a stuck bot did (`GSSimBotMind::freed`).
#[derive(Clone, Copy, Default)]
pub(crate) struct Freed {
    /// Windows that ended stuck.
    pub(crate) windows: i64,
    /// The waypoint and the route were given up, and nothing asked for since.
    pub(crate) unrouted: bool,
    /// It got away at some point.
    pub(crate) calmed: bool,
    any: bool,
}

pub(crate) fn put(r: &mut [f64], at: usize, v: Vector3) {
    r[at] = f64::from(v.x);
    r[at + 1] = f64::from(v.y);
    r[at + 2] = f64::from(v.z);
}

/// What one tick's thinks share.
pub(crate) struct Tick<'a> {
    now: f64,
    stamp: i64,
    scan_every: i64,
    pair_sight: bool,
    newest: i64,
    sounds: &'a [f64],
    floats: &'a [f64],
    flags: &'a [i32],
    velocities: &'a [Vector3],
    threads: usize,
}

impl<'a> Tick<'a> {
    /// From `think_rows`' arrays; `None` where a column does not fit `held`.
    pub(crate) fn of(
        held: &Packed,
        tick: &[f64],
        sounds: &'a [f64],
        floats: &'a [f64],
        flags: &'a [i32],
        velocities: &'a [Vector3],
    ) -> Option<Self> {
        let len = held.table.len();
        let whole = held.eyes.len() == len
            && held.positions.len() == len
            && velocities.len() == len
            && flags.len() == len
            && floats.len() == len * FLOATS;
        let (true, &[now, stamp, scan_every, pair, newest, threads]) = (whole, tick) else {
            return None;
        };
        Some(Self {
            now,
            stamp: stamp as i64,
            scan_every: scan_every as i64,
            pair_sight: pair != 0.0,
            newest: newest as i64,
            sounds,
            floats,
            flags,
            velocities,
            threads: threads.max(0.0) as usize,
        })
    }
}

/// One think of every mind in `minds` with a loaded row, `ANSWER` values each; `body` and
/// `magazines` give a mind's contact and rounds, `jobs` the objective a due job is planned from. All 0 for one that did not think.
#[allow(clippy::too_many_arguments)]
pub(crate) fn think_minds(
    held: &Arc<Packed>,
    minds: Vec<Option<Gd<GSSimBotMind>>>,
    body: &dyn Fn(usize) -> Variant,
    magazines: &[f64],
    tick: &Tick,
    los: &Callable,
    shot_speed: &Callable,
    mut jobs: Option<&mut Jobs>,
) -> Vec<f64> {
    let n = minds.len();
    let mut out = vec![0.0f64; n * ANSWER];
    let mut rows = vec![0.0f64; n * ROW];
    let mut thinkers = Vec::with_capacity(n);
    let mut scans = Vec::with_capacity(n);
    for (i, mind) in minds.into_iter().enumerate() {
        let Some(mut mind) = mind else {
            continue;
        };
        {
            let mut m = mind.bind_mut();
            let m = &mut *m;
            m.resident.plain = false;
            if !m.resident.loaded
                || !m
                    .resident
                    .renew((&m.memory, &m.body), held, tick, magazines[i])
            {
                continue;
            }
            m.held = Some(Arc::clone(held));
            rows[i * ROW..(i + 1) * ROW].copy_from_slice(&m.resident.row);
        }
        let row = &rows[i * ROW..(i + 1) * ROW];
        if row[31] as i64 & opt::BLIND == 0 && row[13] as i64 & SKIP_SCAN == 0 {
            scans.push((mind.clone(), i));
        }
        thinkers.push((mind, i));
    }
    let picks = perceive_rows(scans, &rows, ROW, n, los, tick.threads);
    for (mut mind, i) in thinkers {
        let answer = &mut out[i * ANSWER..(i + 1) * ANSWER];
        let pick = &picks[i * 2..i * 2 + 2];
        // -2: not scanned (blind or skipping), which `sense_core` knows by itself.
        let pick = if pick[0] == -2 { &[][..] } else { pick };
        let speed = || {
            let told = shot_speed.call(&[body(i)]);
            told.try_to_relaxed::<f64>().unwrap_or(0.0)
        };
        let mut mind = mind.bind_mut();
        let flags = think(
            &mut mind,
            held,
            &rows[i * ROW..(i + 1) * ROW],
            tick.velocities,
            los,
            pick,
            (tick.sounds, tick.newest),
            &speed,
            jobs.as_deref_mut(),
            answer,
        );
        mind.row_answered(answer, held, tick.velocities, flags);
    }
    out
}

/// Stateless: one per caller is enough.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotRows {}

#[godot_api]
impl GSSimBotRows {
    /// The stride of [`Self::think_rows`]' answer.
    #[constant]
    const ANSWER: i64 = ANSWER as i64;

    /// One think of every mind in `minds` (GSSimBotMind, each with a row from
    /// [`GSSimBotMind::row_load`]) on `senses`' bodies; `floats`, `flags` and `velocities` are the
    /// contact table's columns for them. `magazines` holds a mind's rounds, `bodies` its contact,
    /// which `shot_speed` is asked with once it has a target. `tick`: the clock, the sight stamp,
    /// how many thinks share a scan, whether pairs share sight, the newest sound and the threads.
    ///
    /// Returns [`Self::ANSWER`] values a mind as `GSSimBotThinkAll.think_all` does, the first 3
    /// when the script has no part in the think. All 0 where the sizes do not match.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn think_rows(
        &self,
        senses: Gd<GSSimBotSenses>,
        minds: VarArray,
        bodies: VarArray,
        magazines: PackedFloat64Array,
        floats: PackedFloat64Array,
        flags: PackedInt32Array,
        velocities: PackedVector3Array,
        los: Callable,
        shot_speed: Callable,
        sounds: PackedFloat64Array,
        tick: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotRows.think_rows");
        let n = minds.len();
        let held = senses.bind().share();
        let columns = Tick::of(
            &held,
            tick.as_slice(),
            sounds.as_slice(),
            floats.as_slice(),
            flags.as_slice(),
            velocities.as_slice(),
        );
        let (Some(tick), true) = (columns, bodies.len() == n && magazines.len() == n) else {
            return PackedFloat64Array::from(vec![0.0f64; n * ANSWER]);
        };
        let minds = minds.iter_shared().map(|m| m.try_to().ok()).collect();
        let body = |i: usize| bodies.at(i);
        PackedFloat64Array::from(think_minds(
            &held,
            minds,
            &body,
            magazines.as_slice(),
            &tick,
            &los,
            &shot_speed,
            None,
        ))
    }
}

impl GSSimBotMind {
    /// Takes the think's `answer`: into the resident row when it is plain, else the script has the
    /// rest and writes a new row for the next think.
    fn row_answered(
        &mut self,
        answer: &mut [f64],
        held: &Packed,
        velocities: &[Vector3],
        flags: i64,
    ) {
        let picked = self.ways.picked;
        let kept = &mut self.resident;
        kept.answer.copy_from_slice(answer);
        if !kept.is_plain() {
            kept.loaded = answer[0] == 0.0 && kept.loaded;
            return;
        }
        answer[0] = PLAIN;
        kept.plain = true;
        kept.untold += 1;
        kept.enter(held, velocities, flags);
        let a = &answer[1 + SENSED..];
        let events = a[12] as i64;
        if events & way::ROUTE != 0 {
            let (goal, corners, rides) = self.road.left();
            kept.owed.road = Some((goal, corners.to_vec(), rides.to_vec()));
            kept.owed.passed = 0.0;
            kept.owed.freed.unrouted = false;
        } else {
            kept.owed.passed += a[11];
        }
        if events & way::PICK != 0
            && let Some(at) = picked
        {
            kept.row[25..28].copy_from_slice(&[at.x as f64, at.y as f64, at.z as f64]);
        }
        let stuck = a[13] as i64;
        let (level, freed) = (self.unstick.level, &mut kept.owed.freed);
        freed.any |= stuck != 0 || level != kept.level;
        freed.windows += i64::from(stuck & unstick::STUCK != 0);
        freed.calmed |= level == 0;
        kept.level = level;
        if stuck & unstick::REPLAN != 0 {
            freed.unrouted = true;
            kept.row[25..28].fill(f64::INFINITY);
        }
        let idle = events & (happened::LOOKED | happened::BUSY) == 0;
        let roamed = flags & flag::SEEN == 0 && a[15] as i64 == calm::ROAMED;
        if idle && roamed && kept.row[31] as i64 & opt::URGENT == 0 {
            self.errand.plan.cancel();
            self.errand.plan.last = kept.at;
        }
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// Keeps `row` (`GSSimBotThinkAll.ROW` values from `at` on in `rows`) for
    /// `GSSimBotRows.think_rows`. `more`: the last think's clock (NaN before the first), the longest
    /// step, the scan turn, the brain's id, whether the mind holds the pick-up plan, the leash, and
    /// the stand-off's two clocks; `anchor` and `spot` go with the last two. `keep`: the row may
    /// serve later thinks too; `false` has the script write one every think.
    #[func]
    pub(crate) fn row_load(
        &mut self,
        rows: PackedFloat64Array,
        at: i64,
        more: PackedFloat64Array,
        anchor: Vector3,
        spot: Vector3,
        keep: bool,
    ) -> bool {
        crate::calls::hit("GSSimBotMind.row_load");
        let at = at.max(0) as usize;
        let kept = &mut self.resident;
        kept.loaded = false;
        kept.plain = false;
        let (Some(row), &[clock, max_step, turn, id, holds, leash, since, last]) =
            (rows.as_slice().get(at..at + ROW), more.as_slice())
        else {
            return false;
        };
        kept.row.copy_from_slice(row);
        kept.loaded = true;
        kept.keep = keep;
        kept.at = clock;
        kept.max_step = max_step;
        kept.scan_turn = turn as i64;
        kept.brain_id = id as i64;
        kept.held_errand = holds != 0.0;
        kept.anchor = anchor;
        kept.leash = leash;
        kept.job = Job::default();
        kept.untold = 0;
        kept.standoff = Standoff::resumed(v3(spot), since, last);
        kept.owed = Owed::default();
        kept.level = self.unstick.level;
        true
    }

    /// How many plain thinks there were since the last call: the script asks before it reads or
    /// writes its mirrors, as `GSSimBotSeats` does not tell it of them.
    #[func]
    fn row_told(&mut self) -> i64 {
        crate::calls::hit("GSSimBotMind.row_told");
        self.plain_untold()
    }

    /// Where a roaming bot walks to as of its last plain think.
    #[func]
    fn row_waypoint(&self) -> Vector3 {
        crate::calls::hit("GSSimBotMind.row_waypoint");
        self.row_goes_to()
    }

    /// What the plain thinks since the last call (or `row_load`) did that the script's fields do
    /// not know, as they stood before the think now being taken when that one is not plain; and the
    /// row is let go. In order: the last plain think's clock, the thinks' step, the options of the
    /// row, the scan turn, the yaw and pitch, the brain's stream counter, whether a style ran (1),
    /// whether `row_marks` has something (2) and whether the unstick did (4, for `row_settle_into`), the style's counter
    /// and phase, the scene and how far up it is, the target's last seen velocity, the stand-off's spot and clocks, whether the pick-up was called off, the corners passed, whether
    /// a route was asked for (`row_road`); `tally`'s counts, the tricks', and `memory_state`'s row.
    #[func]
    fn row_settle(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.row_settle");
        PackedFloat64Array::from(self.settled())
    }

    /// The engagement as `row_settle`'s thinks left it, once that told of one: react_at, engaged_at,
    /// the first shot's time and error, until when it hesitates, the rolls (stops to shoot, crouches,
    /// backs off hurt), then how often each phase of the style began.
    #[func]
    fn row_marks(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.row_marks");
        PackedFloat64Array::from(self.marks())
    }

    /// The road of the last route a plain think asked for, once `row_settle` told of one: where it
    /// leads, its corners and their rides.
    #[func]
    fn row_road(&mut self) -> VarArray {
        crate::calls::hit("GSSimBotMind.row_road");
        let Some((goal, corners, rides)) = self.road_taken() else {
            return VarArray::new();
        };
        let corners: PackedVector3Array = corners.into_iter().map(gv).collect();
        varray![gv(goal), &corners, &PackedInt32Array::from(rides)]
    }

    /// The last think's intent when it was plain, else empty: yaw, pitch, the stick, the buttons
    /// (fire, crouch, jump, walk, air jump, throw, use from bit 0 on), `think_act`'s state and the
    /// body it sees (-1 none).
    #[func]
    fn row_intent(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.row_intent");
        let Some((wish, state)) = self.plain_wish() else {
            return PackedFloat64Array::new();
        };
        PackedFloat64Array::from(
            &[
                wish.yaw,
                wish.pitch,
                f64::from(wish.stick.x),
                f64::from(wish.stick.y),
                wish.buttons as f64,
                state as f64,
                wish.target as f64,
            ][..],
        )
    }
}

/// What the script's fields are behind by, for `row_settle` and `row_settle_into`.
impl GSSimBotMind {
    /// The plain thinks since the last call.
    pub(crate) fn plain_untold(&mut self) -> i64 {
        std::mem::take(&mut self.resident.untold)
    }

    /// What the last think wants and its place in `GSBotBrain.B_STATES`, when it was plain.
    pub(crate) fn plain_wish(&self) -> Option<(Wish, usize)> {
        let wish = self.resident.intent(&self.memory)?;
        Some((wish, self.resident.answer[1 + SENSED + 6] as usize))
    }

    pub(crate) fn row_goes_to(&self) -> Vector3 {
        let r = &self.resident.row;
        Vector3::new(r[25] as f32, r[26] as f32, r[27] as f32)
    }

    /// `row_settle`'s row.
    pub(crate) fn settled(&mut self) -> Vec<f64> {
        let kept = &mut self.resident;
        let memory = if kept.plain { self.memory } else { kept.before };
        kept.loaded = false;
        let (r, owed) = (&kept.row, &kept.owed);
        let style = owed.style.unwrap_or_default();
        let marks = owed.marked || owed.begun != [0; PHASES];
        let (spot, since, last) = kept.standoff.state();
        let is = |on: bool| if on { 1.0 } else { 0.0 };
        let mut out = vec![
            kept.at,
            r[14],
            r[31],
            kept.scan_turn as f64,
            r[5],
            r[6],
            r[15],
            is(owed.style.is_some()) + 2.0 * is(marks) + 4.0 * is(owed.freed.any),
            style.0,
            style.1,
            owed.scene,
            owed.scene_up,
            r[28],
            r[29],
            r[30],
            f64::from(spot.x),
            f64::from(spot.y),
            f64::from(spot.z),
            since,
            last,
            is(owed.cancelled),
            owed.passed,
            is(owed.road.is_some()),
        ];
        out.extend(owed.tally.iter().map(|&n| n as f64));
        out.extend(owed.tricks.iter().map(|&n| n as f64));
        out.extend(memory.to_row());
        let road = kept.owed.road.take();
        kept.owed = Owed {
            road,
            begun: kept.owed.begun,
            freed: kept.owed.freed,
            ..Owed::default()
        };
        out
    }

    /// `row_marks`' row.
    pub(crate) fn marks(&mut self) -> Vec<f64> {
        let kept = &mut self.resident;
        let b = if kept.plain {
            self.body
        } else {
            kept.body_before
        };
        let is = |on: bool| if on { 1.0 } else { 0.0 };
        let mut out = vec![
            b.react_at,
            b.engaged_at,
            b.first.at,
            b.first.error,
            b.hesitate_until,
            is(b.stop),
            is(b.crouch),
            is(b.cover),
        ];
        let begun = std::mem::take(&mut kept.owed.begun);
        out.extend(begun.iter().map(|&n| n as f64));
        out
    }

    /// The unstick's level now, and what it did since the last call.
    pub(crate) fn freed(&mut self) -> (i64, Freed) {
        let freed = std::mem::take(&mut self.resident.owed.freed);
        (self.unstick.level, freed)
    }

    pub(crate) fn road_taken(&mut self) -> Option<Road> {
        self.resident.owed.road.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answered(sense: u32, act: i64) -> bool {
        answered_with(0, sense, act)
    }

    fn answered_with(options: i64, sense: u32, act: i64) -> bool {
        answered_stuck(options, sense, act, 0)
    }

    fn answered_stuck(options: i64, sense: u32, act: i64, stuck: i64) -> bool {
        let mut kept = Resident {
            keep: true,
            ..Resident::default()
        };
        kept.row[31] = options as f64;
        kept.answer[0] = 2.0;
        kept.answer[2] = f64::from(sense);
        kept.answer[1 + SENSED] = stage::DONE;
        kept.answer[1 + SENSED + 12] = act as f64;
        kept.answer[1 + SENSED + 13] = stuck as f64;
        kept.is_plain()
    }

    #[test]
    fn a_stuck_bot_that_frees_itself_is_plain_until_it_is_stranded() {
        let stuck = (3 << unstick::LEVEL_SHIFT) | unstick::REPLAN | unstick::NUDGE;
        assert!(!answered_stuck(0, 0, 0, stuck));
        assert!(answered_stuck(0, 0, 0, stuck | unstick::APPLIED));
        let stranded = stuck | unstick::APPLIED | unstick::STRANDED;
        assert!(!answered_stuck(0, 0, 0, stranded));
    }

    #[test]
    fn what_only_the_memory_knows_is_plain() {
        let heard = event::SEEN | event::HEARD | event::CHASE_SOUND;
        assert!(answered(heard, happened::BUSY));
        assert!(answered(event::HURT | heard, happened::BUSY));
        assert!(answered(event::LOST | event::PEEK | event::GRENADE, 0));
        assert!(answered(0, RECALLED | happened::BUSY));
        assert!(answered(0, way::PICK | happened::LOOKED));
    }

    #[test]
    fn a_marking_mind_keeps_its_engagements() {
        let met = event::SEEN | event::REACT | event::ENGAGED | event::HESITATE | event::STOP;
        assert!(answered_with(opt::MARKS, met, happened::BUSY));
        assert!(answered_with(opt::MARKS, event::DOWN, 0));
        assert!(answered_with(opt::MARKS, event::SEEN, happened::FIRST_SHOT));
        let throw = i64::from(did::THROW) << happened::DID;
        assert!(!answered_with(opt::MARKS, 0, throw));
    }

    #[test]
    fn what_the_script_mirrors_itself_is_told() {
        for sense in [event::REACT, event::ENGAGED, event::DOWN, event::HESITATE] {
            assert!(!answered(event::SEEN | sense, 0));
        }
        assert!(!answered(0, happened::FIRST_SHOT));
        assert!(!answered(0, i64::from(did::THROW) << happened::DID));
    }
}
