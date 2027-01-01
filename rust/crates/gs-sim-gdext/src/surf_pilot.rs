//! `GSSimSurfPilot`: gs-bot's surf pilot (`GSBotSurfPilot.action`) for one bot on one ride, a whole
//! tick of it in one call: the kept forecast, the veto and every tick they simulate
//! (`gs_sim_bots::surf_pilot`, over [`GSSimAhead`]'s ride).
//!
//! Stock rides use the native simulator. A caller may also supply its own ride callbacks.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_bots::surf_ahead::NONE;
use gs_sim_bots::surf_pilot::{Now, Pilot, Point, Rider, Rules};
use gs_sim_motor::cols;
use gs_sim_motor::crouch;
use gs_sim_motor::tick::GROUND;

use crate::motor::GSSimFpsBody;
use crate::motor_places::at;
use crate::surf_ahead::{CLEARED, GSSimAhead, Plan, Ride, SUM_COUNT, SUM_VIEW_TURN};
use crate::surf_cache::GSSimSurfCache;
use crate::surf_sim::Runner;

/// Values in [`GSSimSurfPilot::setup`]'s `rules`, its callables, and the parts of an origin.
const RULES: usize = 6;
const CALLS: usize = 4;
const ORIGIN: usize = 5;
/// Values a path tick has.
const PATH: usize = 6;

/// A simulated ride between two calls: the script state it left from, never written again, and what
/// has changed since.
#[derive(Clone)]
pub(crate) struct Slot {
    pub(crate) template: Variant,
    pub(crate) c: Vec<f64>,
    /// Empty: the next tick is the script's.
    pub(crate) tun: Vec<f64>,
    pub(crate) extra: Vec<f64>,
    pub(crate) reuse: bool,
    pub(crate) ground_ticks: i64,
    pub(crate) jump_button: i64,
    pub(crate) ticks: i64,
    pub(crate) flags: i64,
}

impl Slot {
    /// An origin the script answered: state, columns, tunables, extra values, and whether a settled
    /// rest may be reused, the ground ticks and the jump button.
    fn read(parts: &[Variant]) -> Option<Self> {
        let [template, columns, tun, extra, plan] = parts else {
            return None;
        };
        let c = columns.try_to::<PackedFloat64Array>().ok()?.to_vec();
        let mut tun = tun.try_to::<PackedFloat64Array>().ok()?.to_vec();
        let extra = extra.try_to::<PackedFloat64Array>().ok()?.to_vec();
        let plan = plan.try_to::<PackedInt64Array>().ok()?;
        let &[reuse, ground_ticks, jump_button] = plan.as_slice() else {
            return None;
        };
        if c.len() != crouch::COLS_LEN {
            return None;
        }
        if extra.len() != cols::EXTRA_LEN {
            tun.clear();
        }
        Some(Self {
            template: template.clone(),
            c,
            tun,
            extra,
            reuse: reuse != 0,
            ground_ticks,
            jump_button,
            ticks: 0,
            flags: 0,
        })
    }

    /// What the script needs to make the state this is.
    fn args(&self) -> [Variant; 5] {
        [
            self.template.clone(),
            PackedFloat64Array::from(self.c.as_slice()).to_variant(),
            self.ground_ticks.to_variant(),
            self.ticks.to_variant(),
            self.flags.to_variant(),
        ]
    }
}

/// The script's side of a ride.
struct Host {
    ahead: Gd<GSSimAhead>,
    policy: Gd<GSSimSurfCache>,
    reference: f64,
    origin: Callable,
    open: Callable,
    step: Callable,
    score: Callable,
}

/// The body a turn ticks, with its hulls mode, collision mask and pass-out mask.
type Open = (Gd<GSSimFpsBody>, [i64; 3]);

/// One turn of the ridden state.
struct Turn<'a> {
    host: &'a Host,
    runner: Option<&'a Runner>,
    now: Now,
    /// Asked for once a turn, and again after a script tick; the outer `None` is not asked yet.
    body: Option<Option<Open>>,
    ran: i64,
    flags: i64,
    sums: [f64; SUM_COUNT],
    /// The script broke its side: nothing more is simulated this turn.
    broken: bool,
}

impl Turn<'_> {
    fn open(&mut self) -> Option<Open> {
        let host = self.host;
        let runner = self.runner;
        self.body
            .get_or_insert_with(|| {
                if let Some(runner) = runner {
                    return runner.open();
                }
                let got = host.open.call(&[]).try_to::<VarArray>().ok()?;
                let body = got.get(0)?.try_to::<Gd<GSSimFpsBody>>().ok()?;
                let meta = got.get(1)?.try_to::<PackedInt64Array>().ok()?;
                Some((body, meta.as_slice().try_into().ok()?))
            })
            .clone()
    }

    /// As many of `ticks` as the motor answers natively; `None` when not even the first.
    fn native(
        &mut self,
        s: &mut Slot,
        ticks: i64,
        (first, held): (i64, i64),
        path: Option<&mut Vec<Point>>,
    ) -> Option<(i64, i64)> {
        if s.tun.is_empty() {
            return None;
        }
        let (mut body, [hulls, collision, pass_out]) = self.open()?;
        let plan = Plan {
            steps: ticks,
            first: if held > 0 { first } else { -1 },
            held: held.max(0),
            hulls,
            collision,
            pass_out,
            reuse: s.reuse,
            ground_ticks: s.ground_ticks,
            path: path.is_some(),
            jump_button: s.jump_button,
        };
        let mut ride = Ride::new(s.c.clone(), plan.ground_ticks);
        let policy = self.host.policy.bind();
        let event = self.host.ahead.bind().ride(
            &mut body.bind_mut(),
            policy.moves.as_ref()?,
            &policy,
            &s.tun,
            s.extra.clone(),
            &plan,
            self.host.reference,
            &mut ride,
        );
        if ride.used < 1 {
            return None;
        }
        self.ran += ride.used;
        self.flags |= ride.flags;
        for (i, (sum, v)) in self.sums.iter_mut().zip(ride.sums).enumerate() {
            *sum = if i == SUM_VIEW_TURN { v } else { *sum + v };
        }
        if let Some(path) = path {
            let rows = ride.path.as_chunks::<PATH>().0;
            path.extend(rows.iter().map(|r| (at(r, 0), at(r, 3))));
        }
        s.c = ride.c;
        s.ground_ticks = ride.ground_ticks;
        s.ticks += ride.used;
        s.flags |= ride.flags & CLEARED;
        Some((ride.used, event.unwrap_or(NONE)))
    }

    /// One tick by the script, which answers its event and the origin to go on from.
    fn scripted(
        &mut self,
        s: &mut Slot,
        (first, held): (i64, i64),
        path: Option<&mut Vec<Point>>,
    ) -> Option<i64> {
        if let Some(runner) = self.runner {
            let first = if held > 0 { first } else { -1 };
            let event = runner.step(s, first, &self.host.policy, self.host.reference)?;
            self.body = None;
            if let Some(path) = path {
                path.push((at(&s.c, 0), at(&s.c, 3)));
            }
            return Some(event);
        }
        let [template, columns, ground_ticks, ticks, flags] = s.args();
        let first = if held > 0 { first } else { -1 };
        let args = [
            template,
            columns,
            ground_ticks,
            ticks,
            flags,
            first.to_variant(),
        ];
        let got = self.host.step.call(&args).try_to::<VarArray>().ok()?;
        self.body = None;
        let parts: Vec<Variant> = got.iter_shared().collect();
        let (event, origin) = parts.split_first()?;
        *s = Slot::read(origin)?;
        if let Some(path) = path {
            path.push((at(&s.c, 0), at(&s.c, 3)));
        }
        event.try_to().ok()
    }
}

impl Rider for Turn<'_> {
    /// `None` when the script had no copy to give.
    type State = Option<Slot>;

    fn copy(&mut self) -> Option<Slot> {
        if let Some(runner) = self.runner {
            let slot = runner.origin();
            self.broken |= slot.is_none();
            return slot;
        }
        let got = self.host.origin.call(&[]).try_to::<VarArray>();
        let parts: Vec<Variant> = got.map(|a| a.iter_shared().collect()).unwrap_or_default();
        let slot = Slot::read(&parts);
        self.broken |= slot.is_none();
        slot
    }

    fn run(
        &mut self,
        s: &mut Option<Slot>,
        ticks: i64,
        hold: (i64, i64),
        mut path: Option<&mut Vec<Point>>,
    ) -> (i64, i64) {
        let ticks = ticks.max(1);
        let Some(slot) = s.as_mut().filter(|_| !self.broken) else {
            return (ticks, NONE);
        };
        if let Some(done) = self.native(slot, ticks, hold, path.as_deref_mut()) {
            return done;
        }
        match self.scripted(slot, hold, path) {
            Some(event) => (1, event),
            None => {
                self.broken = true;
                (ticks, NONE)
            }
        }
    }

    fn score(&mut self, s: &Option<Slot>) -> f64 {
        let Some(slot) = s.as_ref().filter(|_| !self.broken) else {
            return 0.0;
        };
        if let Some(runner) = self.runner {
            return runner.score(slot);
        }
        let worth = self.host.score.call(&slot.args());
        worth.try_to_relaxed().unwrap_or(0.0)
    }

    fn policy(&mut self) -> i64 {
        let policy = self.host.policy.bind();
        policy.action(self.now.position, self.now.velocity)
    }

    fn aim(&mut self, following: &mut i64, ahead: i64) -> Option<(i64, i64)> {
        let policy = self.host.policy.bind();
        policy.aim(following, ahead, self.now.position, self.now.velocity)
    }

    fn off(&mut self, s: &Option<Slot>, target: i64) -> f64 {
        let Some(slot) = s.as_ref().filter(|_| !self.broken) else {
            return f64::INFINITY;
        };
        let policy = self.host.policy.bind();
        policy.off(target, at(&slot.c, 0), at(&slot.c, 3))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSurfPilot {
    pilot: Pilot<Option<Slot>>,
    rules: Option<Rules>,
    host: Option<Host>,
}

#[godot_api]
impl GSSimSurfPilot {
    /// Starts a ride. [param policy] knows the actions (`GSSimSurfCache.set_moves`); [param rules] is the horizon, the
    /// ticks between two checks, the ticks a turn may simulate for a forecast and for a veto (0: all), 1 for a rolling
    /// forecast (0: a fresh one each check), and the ticks a tracked action holds (0: no tracking);
    /// [param reference] is the course's heading in degrees. [param calls] are the script's side: `origin()` a copy of
    /// the ridden state (the state, its columns, tunables, extra values, and [reuse, ground ticks, jump button]; no
    /// tunables where the motor cannot ride it), `open()` the body and its [hulls, collision, pass-out],
    /// `step(state, columns, ground_ticks, ticks, flags, action)` one tick by the script from a state [param ticks] past
    /// the origin's (action -1: the policy's), answering its event and an origin, and
    /// `score(state, columns, ground_ticks, ticks, flags)`. None of them may call this object. False: not taken.
    #[func]
    pub(crate) fn setup(
        &mut self,
        ahead: Gd<GSSimAhead>,
        policy: Gd<GSSimSurfCache>,
        rules: PackedInt64Array,
        reference: f64,
        calls: AnyArray,
    ) -> bool {
        crate::calls::hit("GSSimSurfPilot.setup");
        self.pilot = Pilot::default();
        self.rules = None;
        self.host = None;
        let &[
            horizon,
            check_every,
            forecast_budget,
            veto_budget,
            rolling,
            track_every,
        ] = rules.as_slice()
        else {
            godot_error!("GSSimSurfPilot: the rules are {RULES} values");
            return false;
        };
        let calls: Vec<Callable> = calls
            .iter_shared()
            .filter_map(|c| c.try_to().ok())
            .collect();
        let calls = if calls.is_empty() {
            vec![Callable::invalid(); CALLS]
        } else {
            calls
        };
        let Ok([origin, open, step, score]) = <[Callable; CALLS]>::try_from(calls) else {
            godot_error!("GSSimSurfPilot: the script's side is {CALLS} callables");
            return false;
        };
        let Some(actions) = policy.bind().moves.as_ref().map(|m| m.turns.len() as i64) else {
            return false;
        };
        self.rules = Some(Rules {
            horizon,
            check_every,
            forecast_budget,
            veto_budget,
            actions,
            rolling: rolling != 0,
            track_every,
        });
        self.host = Some(Host {
            ahead,
            policy,
            reference,
            origin,
            open,
            step,
            score,
        });
        true
    }

    /// This tick's action for the state with [param columns] (32 values), once a tick and in order. Answers the action,
    /// this ride's checks, vetoes, hopeless vetoes, resyncs, look-ahead ticks and veto ticks so far, then this turn's
    /// native ticks, flags (16 a velocity was not finite) and the 19 sums of `GSSimAhead.run`. Empty when the ride
    /// cannot go on here: the script pilots the rest of it.
    #[func]
    fn turn(&mut self, columns: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimSurfPilot.turn");
        self.decide(columns, None)
    }
}

impl GSSimSurfPilot {
    pub(crate) fn decide(
        &mut self,
        columns: PackedFloat64Array,
        runner: Option<&Runner>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimSurfPilot.turn");
        let (Some(host), Some(rules)) = (&self.host, &self.rules) else {
            return PackedFloat64Array::new();
        };
        let c = columns.as_slice();
        if c.len() != crouch::COLS_LEN {
            return PackedFloat64Array::new();
        }
        let now = Now {
            position: at(c, 0),
            velocity: at(c, 3),
            grounded: c[cols::MODE] as i64 == GROUND,
        };
        let mut turn = Turn {
            host,
            runner,
            now,
            body: None,
            ran: 0,
            flags: 0,
            sums: [0.0; SUM_COUNT],
            broken: false,
        };
        let action = self.pilot.action(&mut turn, rules, now);
        let (ran, flags, sums) = (turn.ran, turn.flags, turn.sums);
        if turn.broken {
            godot_error!("GSSimSurfPilot: an origin is {ORIGIN} parts, a step its event and one");
            self.host = None;
            return PackedFloat64Array::new();
        }
        let t = self.pilot.tally;
        let head = [
            action,
            t.checks,
            t.vetoes,
            t.hopeless,
            t.resyncs,
            t.lookahead_ticks,
            t.veto_ticks,
            ran,
            flags,
        ];
        head.iter().map(|v| *v as f64).chain(sums).collect()
    }
}
