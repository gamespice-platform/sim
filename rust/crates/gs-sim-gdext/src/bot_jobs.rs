//! A bot's job (`GSBotGoal.plan`) planned inside its resident row's think when it falls due, so
//! that a seat (`bot_seats`) holds over a replan. The script mirrors the plans after the tick.

use crate::bot_rows::put;
use crate::brain::{GSSimBotMind, gv, v3};
use crate::brain_goal::World;
use crate::think_all::opt;
use godot::prelude::*;
use gs_sim_brain::goal::{Flags, Goal, Hill, In, Kind, Role};
use gs_sim_brain::memory::NOWHERE;
use gs_sim_brain::num::{Stream, Vec3};

/// `GSBotGoal.REPLAN`.
const REPLAN: f64 = 0.75;
/// Values a plan in `GSSimBotSeats.row_jobs`.
pub(crate) const RECORD: usize = 16;

/// The objective every bot of a tick plans from.
pub(crate) struct Jobs {
    pub(crate) active: bool,
    pub(crate) known: Vec<u8>,
    pub(crate) home: Vec<Vec3>,
    pub(crate) flag: Vec<Vec3>,
    pub(crate) capture: Vec<Vec3>,
    pub(crate) state: Vec<i32>,
    pub(crate) carrier: Vec<i64>,
    pub(crate) hill: Option<Hill>,
    /// 1 for a team whose wave has yet to go.
    pub(crate) musters: Vec<u8>,
    /// Moves with any bot's role.
    pub(crate) roles: i64,
    pub(crate) world: World,
}

impl Jobs {
    fn flags(&self) -> Flags<'_> {
        Flags {
            known: &self.known,
            home: &self.home,
            flag: &self.flag,
            capture: &self.capture,
            state: &self.state,
            carrier: &self.carrier,
        }
    }

    /// Whether every row is as long as the teams.
    pub(crate) fn whole(&self) -> bool {
        self.flags().whole()
    }
}

/// What a resident row keeps of the bot's job beside the row's own goal.
#[derive(Clone, Copy, Default)]
pub(crate) struct Job {
    /// Whether the mind plans it (else the script does, before the row is loaded).
    pub(crate) on: bool,
    /// Whether the latest think planned it.
    pub(crate) planned: bool,
    pub(crate) next: f64,
    offset: f64,
    role: Role,
    defend_radius: f64,
    focus: f64,
    kind: Kind,
    free_until: f64,
    hold_until: f64,
}

fn at(r: &[f64], i: usize) -> Vec3 {
    Vec3::new(r[i] as f32, r[i + 1] as f32, r[i + 2] as f32)
}

impl GSSimBotMind {
    /// `GSBotBrain._plan_goal` for a row whose job is due, after the bot sensed: writes the row's
    /// goal and returns the stream's counter, which was `counter`. `None`: nothing was due.
    pub(crate) fn plan_due(&mut self, jobs: &mut Jobs, counter: f64) -> Option<f64> {
        let kept = &mut self.resident;
        let now = kept.row[11];
        if !kept.job.on || now < kept.job.next {
            return None;
        }
        let job = &mut kept.job;
        job.next = now
            + if job.next == f64::NEG_INFINITY {
                job.offset
            } else {
                REPLAN
            };
        job.planned = true;
        let options = kept.row[31] as i64;
        let mut goal = Goal {
            kind: job.kind,
            dest: at(&kept.row, 19),
            urgent: options & opt::URGENT != 0,
            anchor: v3(kept.anchor),
            leash: kept.leash,
            face: at(&kept.row, 22),
            free_until: job.free_until,
            hold_until: job.hold_until,
        };
        let here = at(&kept.row, 34);
        let mut rng = Stream::new(self.brain_key, counter as i64);
        if jobs.active {
            let team = kept.row[1] as i64;
            let me = In {
                id: kept.row[0] as i64,
                team,
                role: job.role,
                pos: here,
                now,
                threat_at: if self.memory.visible {
                    now
                } else {
                    self.memory.hurt_at.max(self.memory.last_seen_at)
                },
                defend_radius: job.defend_radius,
                focus: job.focus,
                musters: usize::try_from(team).is_ok_and(|t| jobs.musters.get(t) == Some(&1)),
                hill: jobs.hill,
            };
            let flags = Flags {
                known: &jobs.known,
                home: &jobs.home,
                flag: &jobs.flag,
                capture: &jobs.capture,
                state: &jobs.state,
                carrier: &jobs.carrier,
            };
            goal.plan(&me, &flags, &mut jobs.world, &mut rng);
        } else {
            // `GSBotGoal._clear`.
            goal = Goal {
                kind: Kind::None,
                dest: NOWHERE,
                urgent: false,
                anchor: NOWHERE,
                leash: f64::INFINITY,
                face: NOWHERE,
                ..goal
            };
        }
        (job.kind, job.free_until, job.hold_until) = (goal.kind, goal.free_until, goal.hold_until);
        (kept.anchor, kept.leash) = (gv(goal.anchor), goal.leash);
        let r = &mut kept.row;
        put(r, 19, gv(goal.dest));
        put(r, 22, gv(goal.face));
        let free = goal.dest == NOWHERE;
        let presses = goal.kind == Kind::Grab && !free;
        let strays =
            goal.anchor != NOWHERE && f64::from(gv(here).distance_to(kept.anchor)) > goal.leash;
        let mut options = options & !(opt::URGENT | opt::PRESSES | opt::TETHERED);
        for (is, bit) in [
            (goal.urgent, opt::URGENT),
            (presses, opt::PRESSES),
            (goal.urgent || presses || strays, opt::TETHERED),
        ] {
            options |= if is { bit } else { 0 };
        }
        r[31] = options as f64;
        // `GSBotBrain._calm_mode`, for a row that looks over the drops.
        r[32] = match (free, goal.urgent) {
            (true, _) if at(r, 25) == NOWHERE => -1.0,
            (true, _) => 0.0,
            (false, false) => 1.0,
            (false, true) => 2.0,
        };
        Some(rng.counter as f64)
    }

    /// The latest plan for the script's mirror: the bot's place, kind, urgent, dest (3), anchor
    /// (3), leash, face (3), free_until, hold_until, when it is planned next.
    pub(crate) fn job_record(&self, bot: usize) -> [f64; RECORD] {
        let (kept, job) = (&self.resident, &self.resident.job);
        let r = &kept.row;
        let n = kept.anchor;
        [
            bot as f64,
            job.kind as i64 as f64,
            f64::from(u8::from(r[31] as i64 & opt::URGENT != 0)),
            r[19],
            r[20],
            r[21],
            f64::from(n.x),
            f64::from(n.y),
            f64::from(n.z),
            kept.leash,
            r[22],
            r[23],
            r[24],
            job.free_until,
            job.hold_until,
            job.next,
        ]
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// Has the mind plan the loaded row's job when it falls due, from the objective that
    /// `GSSimBotSeats.jobs_due` hands over. `role` as in [`Self::goal_plan`]; `values`: kind,
    /// free_until, hold_until, when it is planned next, the first plan's offset, defend_radius,
    /// objective_focus. Call it after [`Self::row_load`], which ends it.
    #[func]
    pub(crate) fn row_job(&mut self, role: i64, values: PackedFloat64Array) {
        crate::calls::hit("GSSimBotMind.row_job");
        let &[kind, free, hold, next, offset, radius, focus] = values.as_slice() else {
            godot_error!("GSSimBotMind.row_job: {} of 7", values.len());
            return;
        };
        self.resident.job = Job {
            on: true,
            planned: false,
            next,
            offset,
            role: Role::of(role),
            defend_radius: radius,
            focus,
            kind: Kind::of(kind as i64),
            free_until: free,
            hold_until: hold,
        };
    }
}
