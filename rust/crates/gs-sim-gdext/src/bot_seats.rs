//! `GSSimBotSeats`: the driver loop of the resident bot rows (`bot_rows`). The script checks a
//! bot's row once and seats it; from then on the seat vouches for the row until something the row
//! was written from is written again, which the script's setters say with
//! [`GSSimBotSeat::row_touch`]. A tick then asks the script only about the bots whose seat no
//! longer holds ([`GSSimBotSeats::rows_due`]) and tells it only of the thinks it has a part in.

use crate::bot_jobs::Jobs;
use crate::bot_rows::{PLAIN, Tick, think_minds};
use crate::bots::{GSSimBotSenses, Packed};
use crate::brain::GSSimBotMind;
use crate::brain_fetch::DropRows;
use crate::brain_goal::{World, rows};
use crate::gs_bot::plain;
use crate::think_all::ANSWER;
use godot::builtin::AnyArray;
use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_brain::goal::Hill;
use gs_sim_brain::memory::NOWHERE;
use gs_sim_brain::num::Vec3;
use std::cell::Cell;
use std::collections::HashMap;

/// The table's body flag for a living one.
const ALIVE: i32 = 1;
/// A bot's word when its think was plain (`GSBotThinkAll.PLAIN`).
pub(crate) const WORD_PLAIN: u8 = 2;
/// A bot's word when its intent was told to script (`GSBotThinkAll.TOLD`).
pub(crate) const WORD_TOLD: u8 = 1;

/// What every seat of a tick is held against.
#[derive(Clone, Copy, PartialEq, Default)]
struct Facts {
    /// Moves with any setting the rows were written from.
    stamp: i64,
    /// Moves with the drops lying about; negative without a drop table.
    floor: i64,
    world: i64,
    /// Whether the world has an objective, so that a job can fall due.
    jobs: bool,
}

/// One bot's seat, the brain's. Apart from the mind so that a setter may touch it during a think.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotSeat {
    sure: Cell<bool>,
    mind: Option<Gd<GSSimBotMind>>,
    me: Option<InstanceId>,
    facts: Facts,
    /// The body's id, team and last row in the table.
    id: i64,
    team: i32,
    hint: usize,
    /// When the bot's job is planned again.
    due: f64,
    /// Whether the bot looks over the drops.
    looks: bool,
    /// The roles' stamp where the mind plans the job itself.
    job: Option<i64>,
    /// `GSBotIntent`, for a plain think's intent.
    pub(crate) intent: Option<Gd<Object>>,
}

#[godot_api]
impl GSSimBotSeat {
    /// Something the row was written from changed: the script checks it before the next think.
    #[func]
    pub(crate) fn row_touch(&self) {
        crate::calls::hit("GSSimBotSeat.row_touch");
        self.sure.set(false);
    }

    /// Whether the seat still vouches for the row, as far as the script's setters know.
    #[func]
    fn row_sure(&self) -> bool {
        crate::calls::hit("GSSimBotSeat.row_sure");
        self.sure.get()
    }

    /// `GSBotBrain._row_sync`: learns of the plain thinks `brain` was not told of.
    #[func(gd_self)]
    fn sync_brain(_this: Gd<Self>, mut brain: Gd<Object>) {
        crate::calls::hit("GSSimBotSeat.sync_brain");
        plain::stock_sync(&mut brain);
    }

    /// `GSBotBrain.row_intent`: the `GSBotIntent` of its latest think when that was plain, else null.
    #[func(gd_self)]
    fn brain_intent(_this: Gd<Self>, mut brain: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimBotSeat.brain_intent");
        plain::stock_intent(&mut brain)
    }

    /// `GSBotBrain._tell_last`: the latest plain think's intent is made, for a reader of `last`.
    #[func(gd_self)]
    fn tell_last(_this: Gd<Self>, mut brain: Gd<Object>) {
        crate::calls::hit("GSSimBotSeat.tell_last");
        plain::intent(&mut brain);
    }

    /// `GSBotBrain._settle`: its fields as of the last plain think, and a new row for the next one.
    #[func(gd_self)]
    fn settle_brain(_this: Gd<Self>, mut brain: Gd<Object>) {
        crate::calls::hit("GSSimBotSeat.settle_brain");
        plain::stock_settle(&mut brain);
    }
}

impl GSSimBotSeat {
    /// Whether the mind's row serves a think of `me` at `now` without asking the script. `floor`:
    /// the tick's drops, for a mind that has older ones.
    #[allow(clippy::too_many_arguments)]
    fn holds(
        &mut self,
        me: InstanceId,
        now: f64,
        facts: &Facts,
        held: &Packed,
        flags: &[i32],
        roles: Option<i64>,
        floor: Option<&DropRows>,
    ) -> bool {
        if !self.sure.get()
            || self.me != Some(me)
            || self.facts.stamp != facts.stamp
            || self.facts.world != facts.world
            || (self.looks && !self.floored(facts, floor))
            || match self.job {
                Some(_) => self.job != roles,
                None => facts.jobs && now >= self.due,
            }
        {
            return false;
        }
        if held.table.ids.get(self.hint) != Some(&self.id) {
            let Some(at) = held.row_of(self.id) else {
                return false;
            };
            self.hint = at;
        }
        let holds = flags.get(self.hint).is_some_and(|f| f & ALIVE != 0)
            && held.table.teams[self.hint] == self.team;
        if holds && self.looks && self.facts.floor != facts.floor {
            // Everything else stands: the drops that moved are all the mind lacks.
            let (Some(mind), Some(floor)) = (self.mind.as_mut(), floor) else {
                return false;
            };
            mind.bind_mut().errand.floor.copy(floor);
            self.facts.floor = facts.floor;
        }
        holds
    }

    /// Whether the mind has the tick's drops, or can be given them.
    fn floored(&self, facts: &Facts, floor: Option<&DropRows>) -> bool {
        facts.floor >= 0 && (self.facts.floor == facts.floor || floor.is_some())
    }
}

/// The seats by brain, and the tick's thinkers. One per caller.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotSeats {
    /// By id, so that a brain that is gone takes its seat with it.
    seats: HashMap<InstanceId, InstanceId>,
    /// This tick's brains, contacts and, for those that think here, minds.
    brains: Vec<Option<InstanceId>>,
    bodies: Vec<Variant>,
    minds: Vec<Option<Gd<GSSimBotMind>>>,
    facts: Facts,
    /// This tick's objective, where the minds plan their jobs, and the plans they made of it.
    jobs: Option<Jobs>,
    planned: Vec<f64>,
    /// The drops last handed over, and their stamp ([`Facts::floor`]); negative for none.
    floor: DropRows,
    #[init(val = -1)]
    floor_stamp: i64,
    /// `GSBotIntent`, for the thinks `take_told` writes back.
    pub(crate) intent: Option<Gd<Object>>,
    /// What `run_rows` keeps between ticks.
    pub(crate) run: crate::bot_run::Run,
}

#[godot_api]
impl GSSimBotSeats {
    /// Starts a tick for `brains` with their contacts `mes` on `senses`' bodies, whose table flags
    /// are `flags`. `facts`: the settings' stamp, the drops' stamp (negative without any), the
    /// world's instance id and whether it has an objective.
    ///
    /// Returns the places in `brains` whose row the script must make ready and hand to
    /// [`Self::row_seat`]; the others think in [`Self::think_due`] as they are.
    #[func]
    pub(crate) fn rows_due(
        &mut self,
        brains: AnyArray,
        mes: AnyArray,
        senses: Gd<GSSimBotSenses>,
        flags: PackedInt32Array,
        now: f64,
        facts: PackedInt64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBotSeats.rows_due");
        let n = brains.len();
        self.brains.clear();
        self.brains
            .extend(brains.iter_shared().map(|b| b.object_id()));
        self.bodies.clear();
        self.bodies.extend(mes.iter_shared());
        self.bodies.resize(n, Variant::nil());
        self.minds.clear();
        self.minds.resize(n, None);
        self.facts = match facts.as_slice() {
            &[stamp, floor, world, jobs] => Facts {
                stamp,
                floor,
                world,
                jobs: jobs != 0,
            },
            _ => return (0..n as i32).collect(),
        };
        if self.seats.len() > 2 * n + 64 {
            self.seats
                .retain(|_, seat| Gd::<GSSimBotSeat>::try_from_instance_id(*seat).is_ok());
        }
        let held = senses.bind().share();
        let mut due = Vec::new();
        for i in 0..n {
            self.minds[i] = self.seated(i, now, &held, flags.as_slice());
            if self.minds[i].is_none() {
                due.push(i as i32);
            }
        }
        PackedInt32Array::from(due)
    }

    /// The script made the row of the bot at `at` ready in `mind`: it thinks this tick. `sure`:
    /// `seat` vouches for the row from now on, until `due` where the bot has a job, and until the
    /// drops change where it `looks` at them.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn row_seat(
        &mut self,
        at: i64,
        seat: Gd<GSSimBotSeat>,
        mind: Gd<GSSimBotMind>,
        id: i64,
        team: i64,
        sure: bool,
        due: f64,
        looks: bool,
    ) {
        crate::calls::hit("GSSimBotSeats.row_seat");
        let at = at.max(0) as usize;
        let Some(&Some(brain)) = self.brains.get(at) else {
            return;
        };
        self.minds[at] = Some(mind.clone());
        let planning = mind.bind().resident.job.on;
        let job = self.jobs.as_ref().filter(|_| planning).map(|j| j.roles);
        self.seats.insert(brain, seat.instance_id());
        let mut seat = seat;
        let mut s = seat.bind_mut();
        s.mind = Some(mind);
        s.me = self.bodies[at].object_id();
        s.facts = self.facts;
        s.id = id;
        s.team = team as i32;
        s.due = due;
        s.looks = looks;
        s.job = job;
        s.intent = self.intent.clone();
        s.sure.set(sure);
    }

    /// The objective this tick's due jobs are planned from, before [`Self::rows_due`]; without
    /// this call a due job is the script's. `facts`: whether it is active, the hill (3, INF for
    /// none), its radius and owner, and a stamp that moves with any role. `musters` is 1 for a
    /// team whose wave has yet to go; the rest as in `GSSimBotMind.goal_plan`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn jobs_due(
        &mut self,
        facts: PackedFloat64Array,
        musters: PackedByteArray,
        known: PackedByteArray,
        home: PackedVector3Array,
        flag: PackedVector3Array,
        capture: PackedVector3Array,
        state: PackedInt32Array,
        carrier: PackedInt64Array,
        points: Callable,
        walkable: Callable,
    ) {
        crate::calls::hit("GSSimBotSeats.jobs_due");
        self.jobs = None;
        let &[active, x, y, z, radius, owner, roles] = facts.as_slice() else {
            return;
        };
        let at = Vec3::new(x as f32, y as f32, z as f32);
        let jobs = Jobs {
            active: active != 0.0,
            known: known.to_vec(),
            home: rows(&home),
            flag: rows(&flag),
            capture: rows(&capture),
            state: state.to_vec(),
            carrier: carrier.to_vec(),
            hill: (at != NOWHERE).then_some(Hill {
                at,
                radius,
                owner: owner as i64,
            }),
            musters: musters.to_vec(),
            roles: roles as i64,
            world: World::new(points, walkable),
        };
        self.jobs = jobs.whole().then_some(jobs);
    }

    /// The drops lying about, `GSBotWorld.drop_table`'s columns, under the `stamp` that
    /// [`Self::rows_due`] is told: a seat whose drops alone moved takes them from here and holds.
    /// Call it before [`Self::rows_due`] when the stamp moved; without it such a row is the
    /// script's to check. False when the columns do not match.
    #[func]
    pub(crate) fn floor_due(
        &mut self,
        stamp: i64,
        ids: PackedInt64Array,
        at: PackedVector3Array,
        rows: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimBotSeats.floor_due");
        let whole = self
            .floor
            .load(ids.as_slice(), at.as_slice(), rows.as_slice());
        self.floor_stamp = if whole { stamp } else { -1 };
        whole
    }

    /// The jobs [`Self::think_due`] planned, 16 values each: the place in its `brains`, kind,
    /// urgent, dest (3), anchor (3), leash, face (3), free_until, hold_until, when it is due next.
    /// The script's `GSBotGoal` takes them before anything else of the tick.
    #[func]
    fn row_jobs(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotSeats.row_jobs");
        PackedFloat64Array::from(self.take_planned())
    }

    /// One think of every bot of the tick that has its row ready, as `GSSimBotRows.think_rows`
    /// does it (`tick` is the same). Returns a word per brain (2 for a plain think, else 0), the
    /// places of the thinks the script has a part in, and their answers
    /// (`GSSimBotRows.ANSWER` values each); empty where the sizes do not match.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn think_due(
        &mut self,
        senses: Gd<GSSimBotSenses>,
        floats: PackedFloat64Array,
        flags: PackedInt32Array,
        velocities: PackedVector3Array,
        los: Callable,
        shot_speed: Callable,
        sounds: PackedFloat64Array,
        tick: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimBotSeats.think_due");
        let mut jobs = self.jobs.take();
        self.planned.clear();
        let minds = std::mem::take(&mut self.minds);
        let bodies = std::mem::take(&mut self.bodies);
        let held = senses.bind().share();
        let Some(tick) = Tick::of(
            &held,
            tick.as_slice(),
            sounds.as_slice(),
            floats.as_slice(),
            flags.as_slice(),
            velocities.as_slice(),
        ) else {
            return VarArray::new();
        };
        let rounds = StringName::from("magazine");
        let magazine = |i: usize| {
            let me = bodies[i].try_to::<Gd<Object>>().ok()?;
            me.get(&rounds).try_to_relaxed::<f64>().ok()
        };
        let asked: Vec<bool> = minds.iter().map(Option::is_some).collect();
        let magazines: Vec<f64> = (0..minds.len())
            .map(|i| {
                if asked[i] {
                    magazine(i).unwrap_or(-1.0)
                } else {
                    -1.0
                }
            })
            .collect();
        let body = |i: usize| bodies[i].clone();
        let thinkers = if jobs.is_some() {
            minds.clone()
        } else {
            Vec::new()
        };
        let out = think_minds(
            &held,
            minds,
            &body,
            &magazines,
            &tick,
            &los,
            &shot_speed,
            jobs.as_mut(),
        );
        self.mark_planned(thinkers);
        let mut words = vec![0u8; asked.len()];
        let (mut told, mut answers) = (Vec::new(), Vec::new());
        for (i, answer) in out.as_chunks::<ANSWER>().0.iter().enumerate() {
            if !asked[i] {
                continue;
            }
            if answer[0] == PLAIN {
                words[i] = WORD_PLAIN;
            } else {
                told.push(i as i32);
                answers.extend_from_slice(answer);
            }
        }
        varray![
            &PackedByteArray::from(words),
            &PackedInt32Array::from(told),
            &PackedFloat64Array::from(answers),
        ]
    }
}

impl GSSimBotSeats {
    /// [`Self::row_jobs`] for `take_told`.
    pub(crate) fn take_planned(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.planned)
    }

    /// Keeps the plans `minds` made this tick for [`Self::row_jobs`], and when each is due again.
    fn mark_planned(&mut self, minds: Vec<Option<Gd<GSSimBotMind>>>) {
        for (i, mind) in minds.into_iter().enumerate() {
            let Some(mut mind) = mind else {
                continue;
            };
            let mut m = mind.bind_mut();
            if !std::mem::take(&mut m.resident.job.planned) {
                continue;
            }
            self.planned.extend(m.job_record(i));
        }
    }

    /// The mind of the tick's bot `i` when its seat holds.
    fn seated(&self, i: usize, now: f64, held: &Packed, flags: &[i32]) -> Option<Gd<GSSimBotMind>> {
        let seat = *self.seats.get(&self.brains[i]?)?;
        let mut seat = Gd::<GSSimBotSeat>::try_from_instance_id(seat).ok()?;
        let me = self.bodies[i].object_id()?;
        let mut seat = seat.bind_mut();
        let roles = self.jobs.as_ref().map(|j| j.roles);
        let floor = (self.floor_stamp == self.facts.floor).then_some(&self.floor);
        if seat.holds(me, now, &self.facts, held, flags, roles, floor) {
            seat.mind.clone()
        } else {
            None
        }
    }
}
