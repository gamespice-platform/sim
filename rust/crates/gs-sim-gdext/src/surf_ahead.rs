//! `GSSimAhead`: a surf bot's simulated ride (`GSBotSurfPilot` over gs-player-controller's
//! `GSFpsSimulator`), tick after tick in one call: the pilot's policy picks the command
//! (`gs_sim_bots::surf_ahead::Moves`), the player's own body and motor tick it
//! ([`GSSimFpsBody::tick_into`]), the map's volumes act on it (`gs_sim_motor::places`) and the
//! course says what it came to (`gs_sim_bots::surf_ahead::Course`).
//!
//! A tick the motor has no native answer for ends the run before it, and the script takes the
//! ride on from the columns it gets back.

use godot::prelude::*;
use gs_sim_bots::surf_ahead::{Course, Moves, NONE};
use gs_sim_motor::Vec3;
use gs_sim_motor::cols;
use gs_sim_motor::crouch;
use gs_sim_motor::places::{Places, Visit};
use gs_sim_motor::state::{ROW_REUSE, ROW_SCRIPT_OK, Rest, fill_yaw};
use gs_sim_motor::tick::{AIR, GROUND, State};

use crate::motor::GSSimFpsBody;
use crate::motor_places::{Ask, at, read_places};
use crate::surf_cache::GSSimSurfCache;

/// Values in [`GSSimAhead::set_course`]'s `rules`, per teleport and per triangle.
const RULES: usize = 4;
const PIT: usize = 6;
const TRIANGLE: usize = 11;
/// Values in [`GSSimAhead::run`]'s `plan`.
const PLAN: usize = 10;
/// Where an answer's sums start, how many there are, and where the columns follow them.
const SUMS: usize = 4;
pub(crate) const SUM_COUNT: usize = 19;
/// The sum that is the last tick's, not a total.
pub(crate) const SUM_VIEW_TURN: usize = 15;
const HEAD: usize = SUMS + SUM_COUNT;
/// The event of a ride whose next tick is the script's.
const UNRUN: i64 = -1;
/// Extra values the command and the last tick fill in: buttons, previous buttons, stick, yaw.
const BUTTONS: usize = 6;
const PREVIOUS: usize = 7;
const STICK: usize = 8;
/// Where a tick's answer keeps its flags, its first counters and its view turn (then the moves).
const OUT_FLAGS: usize = 12;
const OUT_COUNTS: std::ops::Range<usize> = 13..23;
const OUT_VIEW_TURN: usize = 39;
const OUT_MOVES: std::ops::Range<usize> = 40..45;
/// Flags of a tick's answer: the start check reused the last rest, the surface was cleared, the
/// end check settled, the velocity was not finite.
const REUSED: i64 = 2;
pub(crate) const CLEARED: i64 = 4;
const SETTLED: i64 = 8;
const NONFINITE: i64 = 16;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAhead {
    places: Places,
    course: Course,
}

/// What a ride is asked for.
pub(crate) struct Plan {
    pub(crate) steps: i64,
    /// The action of the first `held` ticks; negative for the policy from the start.
    pub(crate) first: i64,
    pub(crate) held: i64,
    pub(crate) hulls: i64,
    pub(crate) collision: i64,
    pub(crate) pass_out: i64,
    pub(crate) reuse: bool,
    pub(crate) ground_ticks: i64,
    pub(crate) path: bool,
    pub(crate) jump_button: i64,
}

/// A ride under way.
pub(crate) struct Ride {
    pub(crate) c: Vec<f64>,
    pub(crate) ground_ticks: i64,
    pub(crate) used: i64,
    pub(crate) flags: i64,
    pub(crate) sums: [f64; SUM_COUNT],
    pub(crate) path: Vec<f64>,
}

impl Ride {
    /// A ride of no ticks yet, from the columns `c`.
    pub(crate) fn new(c: Vec<f64>, ground_ticks: i64) -> Self {
        Self {
            c,
            ground_ticks,
            used: 0,
            flags: 0,
            sums: [0.0; SUM_COUNT],
            path: Vec::new(),
        }
    }

    /// Adds a tick's counters.
    fn count(&mut self, out: &[f64], ran_out: i64) {
        let flags = out[OUT_FLAGS] as i64;
        self.flags |= flags & (CLEARED | NONFINITE);
        let counts = out[OUT_COUNTS].iter().chain(&out[OUT_MOVES]);
        for (sum, v) in self.sums.iter_mut().zip(counts) {
            *sum += v;
        }
        let at = SUM_VIEW_TURN;
        self.sums[at] = out[OUT_VIEW_TURN];
        self.sums[at + 1] += (flags & REUSED != 0) as i64 as f64;
        self.sums[at + 2] += (flags & SETTLED != 0) as i64 as f64;
        self.sums[at + 3] += ran_out as f64;
    }

    fn answer(self, event: i64) -> PackedFloat64Array {
        let mut a = Vec::with_capacity(HEAD + self.c.len() + self.path.len());
        a.extend([event, self.used, self.ground_ticks, self.flags].map(|v| v as f64));
        a.extend(self.sums);
        a.extend(self.c);
        a.extend(self.path);
        PackedFloat64Array::from(a)
    }
}

impl GSSimAhead {
    /// Runs `plan` on from `r`: the event it ended with, `None` when the next tick is the script's.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ride(
        &self,
        body: &mut GSSimFpsBody,
        moves: &Moves,
        policy: &GSSimSurfCache,
        tun: &[f64],
        mut e: Vec<f64>,
        plan: &Plan,
        reference: f64,
        r: &mut Ride,
    ) -> Option<i64> {
        let height = crouch::Tun::read(tun)?.height_at(r.c[crouch::FRACTION]);
        let hulls = VarArray::new();
        let mut rest = Rest::default();
        let mut row = vec![0.0; cols::ROW_IN];
        let mut out = Vec::with_capacity(cols::ROW_OUT);
        let mut new = r.c.clone();
        e[1] = (ROW_SCRIPT_OK | if plan.reuse { ROW_REUSE } else { 0 }) as f64;
        while r.used < plan.steps {
            let mode = r.c[cols::MODE] as i64;
            if mode != GROUND && mode != AIR {
                return None;
            }
            let (start, v) = (at(&r.c, 0), at(&r.c, 3));
            let action = if plan.first >= 0 && r.used < plan.held {
                plan.first
            } else {
                policy.action(start, v)
            };
            let command = moves.command(usize::try_from(action).ok()?, v, reference)?;
            let buttons = if command.jump { plan.jump_button } else { 0 };
            e[BUTTONS] = buttons as f64;
            e[PREVIOUS] = r.c[cols::PREVIOUS_BUTTONS];
            e[STICK] = command.stick[0] as f64;
            e[STICK + 1] = command.stick[1] as f64;
            e[cols::EXTRA_YAW] = command.yaw;
            cols::fill_row(&r.c, &e, &mut row);
            rest.fill_row(&r.c, &e, &mut row);
            out.clear();
            let timers = if mode == GROUND { 3 } else { 1 };
            body.body.begin_tick();
            let ran = body.tick_into(
                &row,
                tun,
                plan.hulls,
                &hulls,
                plan.collision,
                plan.pass_out,
                timers,
                &mut out,
            );
            body.body.end_tick();
            if !ran {
                return None;
            }
            cols::apply_out(&r.c, &e, &out, &mut new);
            fill_yaw(&e, &mut new);
            rest.after(&new, &e, &out);
            let ran_out = self.act(body, start, &mut new, height, tun, plan, e[5])?;
            std::mem::swap(&mut r.c, &mut new);
            r.count(&out, ran_out);
            r.ground_ticks = if mode == GROUND {
                r.ground_ticks + 1
            } else {
                0
            };
            r.used += 1;
            if plan.path {
                r.path.extend_from_slice(&r.c[..6]);
            }
            let grounded = r.c[cols::MODE] as i64 == GROUND;
            let event = self.course.event(at(&r.c, 0), at(&r.c, 3), grounded);
            if event != NONE {
                return Some(event);
            }
        }
        Some(NONE)
    }

    /// The map's volumes on the columns `c` a tick from `start` left; the moves that ran out.
    #[allow(clippy::too_many_arguments)]
    fn act(
        &self,
        body: &mut GSSimFpsBody,
        start: Vec3,
        c: &mut [f64],
        height: f64,
        tun: &[f64],
        plan: &Plan,
        delta: f64,
    ) -> Option<i64> {
        let mut s = State {
            position: at(c, 0),
            velocity: at(c, 3),
            mode: c[cols::MODE] as i64,
            height,
            ..Default::default()
        };
        let visit = Visit {
            start,
            radius: 0.0, // the body's own, filled in with its tunables
            since_jump: c[cols::TIME_SINCE_JUMP],
            since_ladder: 0,
            wish: Vec3::default(),
            delta,
        };
        let ask = Ask {
            start: None,
            hulls: plan.hulls,
            collision: plan.collision,
            pass_out: plan.pass_out,
            wish: Vec3::default(),
            since_ladder: 0,
            delta,
        };
        let done = body.visit(&self.places, &mut s, visit, tun, &ask, &VarArray::new())?;
        if done.changed {
            let (p, v) = (s.position, s.velocity);
            for (c, v) in c.iter_mut().zip([p.x, p.y, p.z, v.x, v.y, v.z]) {
                *c = v as f64;
            }
            c[cols::MODE] = s.mode as f64;
        }
        Some(done.ran_out)
    }
}

#[godot_api]
impl GSSimAhead {
    /// The map's volumes that act on a ride: `GSSimMotorBatch.set_places`' rows. Its teleports are
    /// the course's, so none belong here.
    #[func]
    fn set_places(
        &mut self,
        rules: PackedFloat64Array,
        pushes: PackedFloat64Array,
        gravities: PackedFloat64Array,
        conveyors: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimAhead.set_places");
        let none = PackedFloat64Array::new();
        let read = read_places(&rules, &pushes, &gravities, &conveyors, &none, &none, &none);
        let ok = read.is_some();
        self.places = read.unwrap_or_default();
        ok
    }

    /// Where a ride ends. [param rules] is the height under which it has fallen, the fall speed over which it has not
    /// landed, how far off a landing's height still stands on it, and the side of a landing grid's cell. [param pits]
    /// is six values a teleport (position, size), [param triangles] eleven a landing triangle in a grid cell (the
    /// cell's x and z, then its corners).
    #[func]
    fn set_course(
        &mut self,
        rules: PackedFloat64Array,
        pits: PackedFloat64Array,
        triangles: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimAhead.set_course");
        self.course = Course::default();
        let (pit_rows, pit_rest) = pits.as_slice().as_chunks::<PIT>();
        let (tri_rows, tri_rest) = triangles.as_slice().as_chunks::<TRIANGLE>();
        let [floor_y, land_fall, reach, cell] = *rules.as_slice() else {
            godot_error!("GSSimAhead: the course rules are {RULES} values");
            return false;
        };
        if !pit_rest.is_empty() || !tri_rest.is_empty() {
            godot_error!("GSSimAhead: a course list has a part row");
            return false;
        }
        let mut course = Course {
            floor_y,
            land_fall,
            reach,
            cell,
            pits: pit_rows.iter().map(|r| (at(r, 0), at(r, 3))).collect(),
            ..Default::default()
        };
        for r in tri_rows {
            let cell = (r[0] as i32, r[1] as i32);
            let corners = [at(r, 2), at(r, 5), at(r, 8)];
            course.triangles.entry(cell).or_default().push(corners);
        }
        self.course = course;
        true
    }

    /// Rides on from [param columns] (a `GSFpsState`'s, 32 values). [param extra] is a motor row's 27 values, of which
    /// the command's are filled in here; [param plan] is the ticks to run, the action held first (or -1) and for how
    /// many of them, hulls mode, collision mask, pass-out mask, whether a settled rest may be reused, the state's ground
    /// ticks, whether the path is wanted, and the jump button. [param reference] is the course's heading in degrees.
    /// Answers the event (-1: the next tick is the script's), ticks run, ground ticks, flags (4 the surface was
    /// cleared, 16 a velocity was not finite), 19 sums (the tick's counters 13 to 22 and 40 to 44, the last view turn,
    /// rests reused, rests settled, volume moves that ran out), the 32 columns, and with the path six values a tick
    /// (position, velocity). Empty when it cannot ride at all.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run(
        &self,
        body: Gd<GSSimFpsBody>,
        policy: Gd<GSSimSurfCache>,
        tun: PackedFloat64Array,
        columns: PackedFloat64Array,
        extra: PackedFloat64Array,
        plan: PackedInt64Array,
        reference: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimAhead.run");
        let policy = policy.bind();
        let &[
            steps,
            first,
            held,
            hulls,
            collision,
            pass_out,
            reuse,
            ground_ticks,
            path,
            jump_button,
        ] = plan.as_slice()
        else {
            godot_error!("GSSimAhead: a plan is {PLAN} values");
            return PackedFloat64Array::new();
        };
        let Some(moves) = &policy.moves else {
            return PackedFloat64Array::new();
        };
        if columns.len() != crouch::COLS_LEN || extra.len() != cols::EXTRA_LEN {
            return PackedFloat64Array::new();
        }
        let plan = Plan {
            steps,
            first,
            held,
            hulls,
            collision,
            pass_out,
            reuse: reuse != 0,
            ground_ticks,
            path: path != 0,
            jump_button,
        };
        let mut ride = Ride::new(columns.to_vec(), plan.ground_ticks);
        let mut body = body;
        let event = self.ride(
            &mut body.bind_mut(),
            moves,
            &policy,
            tun.as_slice(),
            extra.to_vec(),
            &plan,
            reference,
            &mut ride,
        );
        ride.answer(event.unwrap_or(UNRUN))
    }
}
