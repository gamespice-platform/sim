//! `GSSimArsenalTurn`: a `GSWeaponArsenal`'s ticks. One object serves every arsenal; each call names its own.

use super::turn::{self, AUTO, Framed, HOLD, Hand, Turn};
use super::{behaviour, loan, outcome};
use crate::names::{held, names, read, write};
use crate::weapon::GSSimWeaponSpread;
use crate::weapon_rest::Resting;
use godot::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::time::Instant;

/// `GSWeaponBehaviour.REST_*`.
const REST_UNSPLIT: i64 = -1;
const REST_IF_STILL: i64 = 1;
const REST_FREE: i64 = 2;
/// `GSWeaponBehaviour.IDLE_ROW_*`.
const ROW_DECLINED: i64 = 0;
const ROW_RESTED: i64 = 2;
/// A clock with nothing to wait for.
const NEVER: i64 = 0x7fff_ffff;

names!(Keys {
    // the arsenal
    idle_posture, idle_still, idle_rest_skip, _posture_unless_still, spread_rules, crosshair_cone, tick_rate, authority,
    _replaying, _cooling_tick, _reload_done_tick, _reloading, _burst_left, _next_use_tick, _buffer_until,
    _lent, _lent_cooling, _lent_clock, _lent_epoch, _lent_revision, _revision_box,
    // a behaviour
    rest_ready, rest_tick, rest_take, behaviour_tick = "tick", idle_row_framed, idle_native,
    // the context
    replayed, ctx_authority = "authority", aiming,
});

thread_local! {
    static KEYS: Keys = Keys::default();
    static RESTING: Resting = Resting::new();
}

/// Time spent per part of a tick, summed while a profiler has it on. One for the process: a server may tick on
/// another thread than the one that reads it.
pub(super) struct Phases {
    on: AtomicBool,
    us: [AtomicI64; 5],
    calls: [AtomicI64; 3],
}

static PHASES: Phases = Phases {
    on: AtomicBool::new(false),
    us: [const { AtomicI64::new(0) }; 5],
    calls: [const { AtomicI64::new(0) }; 3],
};

impl Phases {
    pub(super) fn start(&self) -> Option<Instant> {
        self.on.load(Relaxed).then(Instant::now)
    }

    /// Adds the time since `lap` to `phase` and starts the next one.
    pub(super) fn lap(&self, phase: usize, lap: &mut Option<Instant>) {
        let Some(since) = lap else { return };
        self.us[phase].fetch_add(
            i64::try_from(since.elapsed().as_micros()).unwrap_or(0),
            Relaxed,
        );
        *since = Instant::now();
    }

    pub(super) fn count(&self, what: usize) {
        if self.on.load(Relaxed) {
            self.calls[what].fetch_add(1, Relaxed);
        }
    }
}

/// Runs the ticks of `GSWeaponArsenal`s.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimArsenalTurn {}

/// The arguments every behaviour call with the arsenal's rules ends in.
fn rules(a: &Gd<Object>, k: &Keys) -> [Variant; 3] {
    [
        a.get(&k.spread_rules),
        a.get(&k.crosshair_cone),
        a.get(&k.tick_rate),
    ]
}

/// The behaviour's native spread, when it has one that may be ticked for it.
fn twin(a: &Gd<Object>, hand: &mut Hand, k: &Keys) -> Option<Gd<Object>> {
    if behaviour::hitscan(&hand.behaviour, behaviour::NATIVE) {
        return RESTING
            .with(|r| r.twin(a, &mut hand.behaviour))
            .map(|t| t.upcast());
    }
    if !behaviour::own(&hand.behaviour, behaviour::NATIVE) {
        return None;
    }
    let made = hand.behaviour.call(&k.idle_native, &rules(a, k));
    made.try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// Whether an idle spread may be left alone while its carrier stands still.
fn rests(a: &Gd<Object>, k: &Keys) -> bool {
    let coned = read::<bool>(a, &k.crosshair_cone) && held::<Object>(a, &k.spread_rules).is_some();
    read::<bool>(a, &k.idle_rest_skip) && read_callable(a, &k.idle_still).is_some() && !coned
}

fn read_callable(a: &Gd<Object>, name: &StringName) -> Option<Callable> {
    a.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// The behaviour's tick on a cooling weapon, with a posture asked of the carrier.
fn posed(t: &mut Turn, tick: i64, gate: bool, k: &Keys) {
    let Some(ask) = read_callable(&t.a, &k.idle_posture) else {
        return;
    };
    let Some(mut ctx) = super::bridge::posture(&ask, false) else {
        return;
    };
    write(&mut ctx, &k.behaviour_tick, tick);
    write(&mut ctx, &k.replayed, read::<bool>(&t.a, &k._replaying));
    write(&mut ctx, &k.ctx_authority, read::<bool>(&t.a, &k.authority));
    write(&mut ctx, &k.aiming, false);
    if let Some(mut hand) = t.hand() {
        t.behave(&mut hand, &mut ctx, tick, gate);
    }
}

fn cooled(t: &mut Turn, tick: i64) {
    t.hold(1);
    t.expire_buffer(tick);
}

/// An idle tick that asks the behaviour itself: resting when it may, else posed.
fn idle_asked(t: &mut Turn, k: &Keys) -> Option<Gd<Object>> {
    t.let_go();
    PHASES.count(1);
    let mut lap = PHASES.start();
    let mut hand = t.hand()?;
    let mut ctx: Option<Gd<Object>> = None;
    if read::<bool>(&t.a, &k.idle_rest_skip)
        && let Some(still) = read_callable(&t.a, &k.idle_still)
    {
        let split = read_callable(&t.a, &k._posture_unless_still);
        let native = behaviour::hitscan(&hand.behaviour, behaviour::REST);
        let kind = if native {
            super::spread::ready_rest(&mut hand.behaviour)
        } else if !behaviour::own(&hand.behaviour, behaviour::REST) {
            0
        } else if split.is_some() {
            hand.behaviour
                .call(&k.rest_ready, &[])
                .try_to()
                .unwrap_or(REST_UNSPLIT)
        } else {
            REST_UNSPLIT
        };
        let rested = match (kind, split) {
            (REST_FREE, _) => true,
            // One motion read answers both the stillness and the posture.
            (REST_IF_STILL, Some(split)) => {
                ctx = super::bridge::posture(&split, true);
                if ctx.is_none() {
                    if native {
                        super::spread::take_rest(&mut hand.behaviour);
                    } else {
                        hand.behaviour.call(&k.rest_take, &[kind.to_variant()]);
                    }
                }
                ctx.is_none()
            }
            (REST_IF_STILL, None) if native => {
                let still = super::bridge::still(&still);
                if still {
                    super::spread::take_rest(&mut hand.behaviour);
                }
                still
            }
            (REST_UNSPLIT, _) => hand
                .behaviour
                .call(&k.rest_tick, &[still.to_variant()])
                .booleanize(),
            _ => false,
        };
        if rested {
            PHASES.lap(3, &mut lap);
            PHASES.count(2);
            return t.idle();
        }
    }
    PHASES.lap(3, &mut lap);
    if ctx.is_none()
        && let Some(ask) = read_callable(&t.a, &k.idle_posture)
    {
        ctx = super::bridge::posture(&ask, false);
    }
    behaviour::tick(&mut hand.behaviour, ctx, None);
    PHASES.lap(4, &mut lap);
    t.idle()
}

/// [`GSSimArsenalTurn::idle_tick`] for native callers.
pub(crate) fn idle(arsenal: Gd<Object>) -> Option<Gd<Object>> {
    KEYS.with(|k| turn::with(arsenal, |t| idle_asked(t, k)))
}

/// [`GSSimArsenalTurn::tick`] for native callers. An arsenal class with its own `simulate_tick` is asked instead.
pub(super) fn full(
    mut arsenal: Gd<Object>,
    command: &Gd<Object>,
    ctx: &mut Gd<Object>,
    previous: Option<Gd<Object>>,
    gate: bool,
) -> Option<Gd<Object>> {
    if turn::ticks_itself(&arsenal) {
        let args = [
            command.to_variant(),
            ctx.to_variant(),
            previous.to_variant(),
        ];
        return arsenal.call("simulate_tick", &args).try_to().ok();
    }
    turn::with(arsenal, |t| {
        t.run(
            command,
            ctx,
            previous,
            Framed {
                gate,
                clock: &PHASES,
            },
        )
    })
}

impl GSSimArsenalTurn {
    /// Hands the behaviour one posture row; what it did with it.
    fn row(t: &Turn, hand: &mut Hand, row: &PackedFloat64Array, rest: bool, k: &Keys) -> i64 {
        if behaviour::hitscan(&hand.behaviour, behaviour::IDLE_ROW) {
            return super::spread::idle_row(&mut hand.behaviour, row.as_slice(), rest);
        }
        if !behaviour::own(&hand.behaviour, behaviour::IDLE_ROW) {
            return ROW_DECLINED;
        }
        let [rules, cone, rate] = rules(&t.a, k);
        let args = [row.to_variant(), rest.to_variant(), rules, cone, rate];
        hand.behaviour
            .call(&k.idle_row_framed, &args)
            .try_to()
            .unwrap_or(ROW_DECLINED)
    }

    fn lend(arsenal: Gd<Object>, table: &Variant, row: i64, cooling: bool, epoch: i64) -> bool {
        KEYS.with(|k| {
            let mut a = arsenal;
            loan::back(&mut a);
            if read_callable(&a, &k.idle_posture).is_none() {
                return false;
            }
            turn::with(a, |t| {
                let Some(mut hand) = t.hand() else {
                    return false;
                };
                let Some(twin) = twin(&t.a, &mut hand, k) else {
                    return false;
                };
                let rest = !cooling && rests(&t.a, k);
                let rate = read::<i64>(&t.a, &k.tick_rate);
                if !loan::lend(
                    &mut hand.behaviour,
                    table,
                    row,
                    &twin.to_variant(),
                    rest,
                    rate,
                ) {
                    return false;
                }
                if !cooling {
                    t.let_go();
                }
                let clock = cooling
                    && t.a
                        .get("_clock_config")
                        .try_to::<Gd<Object>>()
                        .is_ok_and(|s| s.get("clock_loans").booleanize());
                write(&mut t.a, &k._lent, hand.behaviour.clone());
                write(&mut t.a, &k._lent_cooling, cooling);
                write(&mut t.a, &k._lent_clock, clock);
                write(&mut t.a, &k._lent_epoch, epoch);
                let revision = crate::any_dict::array(read_any(&t.a, &k._revision_box)).at(0);
                t.a.set(&k._lent_revision, &revision);
                true
            })
        })
    }
}

pub(super) fn read_any(a: &Gd<Object>, name: &StringName) -> godot::builtin::AnyArray {
    a.get(name).to()
}

#[godot_api]
impl GSSimArsenalTurn {
    /// Whether the weapon in hand can pay for one use.
    #[func]
    fn can_pay(arsenal: Gd<Object>) -> bool {
        turn::with(arsenal, |t| t.hand().is_some_and(|hand| t.can_pay(&hand)))
    }

    /// One tick of one command (`GSWeaponArsenal.simulate_tick`). `gate` is `GSWeaponBehaviour.idle_gate` not being 0.
    #[func]
    fn tick(
        &self,
        arsenal: Gd<Object>,
        command: Gd<Object>,
        mut ctx: Gd<Object>,
        previous: Option<Gd<Object>>,
        gate: bool,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.tick");
        turn::with(arsenal, |t| {
            t.run(
                &command,
                &mut ctx,
                previous,
                Framed {
                    gate,
                    clock: &PHASES,
                },
            )
        })
    }

    /// A tick with nothing pressed and nothing due.
    #[func]
    fn idle_tick(&self, arsenal: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.idle_tick");
        idle(arsenal)
    }

    /// [`Self::idle_tick`] with the carrier's posture as a row.
    #[func]
    pub(super) fn idle_tick_row(
        &self,
        arsenal: Gd<Object>,
        row: PackedFloat64Array,
        still: bool,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.idle_tick_row");
        KEYS.with(|k| {
            turn::with(arsenal, |t| {
                if read_callable(&t.a, &k.idle_posture).is_none() {
                    return idle_asked(t, k);
                }
                let mut lap = PHASES.start();
                let rest = still
                    && read::<bool>(&t.a, &k.idle_rest_skip)
                    && read_callable(&t.a, &k.idle_still).is_some();
                let took = Self::row(t, &mut t.hand()?, &row, rest, k);
                if took == ROW_DECLINED {
                    return idle_asked(t, k);
                }
                t.let_go();
                PHASES.count(1);
                if took == ROW_RESTED {
                    PHASES.count(2);
                }
                PHASES.lap(if took == ROW_RESTED { 3 } else { 4 }, &mut lap);
                t.idle()
            })
        })
    }

    /// A held attack inside the cadence, with the carrier's posture as a row.
    #[func]
    pub(super) fn cooling_tick_row(
        &self,
        arsenal: Gd<Object>,
        tick: i64,
        row: PackedFloat64Array,
        gate: bool,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.cooling_tick_row");
        KEYS.with(|k| {
            turn::with(arsenal, |t| {
                t.advance_reload(tick);
                let mut lap = PHASES.start();
                if Self::row(t, &mut t.hand()?, &row, false, k) == ROW_DECLINED {
                    posed(t, tick, gate, k);
                }
                PHASES.count(0);
                PHASES.lap(1, &mut lap);
                cooled(t, tick);
                t.cooled_out(tick)
            })
        })
    }

    /// The arsenal's part of a tick whose spread a table ticks; `None` when its reload ends on it.
    #[func]
    fn cooling_lent_tick(&self, arsenal: Gd<Object>, tick: i64) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.cooling_lent_tick");
        KEYS.with(|k| {
            turn::with(arsenal, |t| {
                if t.reload_due(tick) {
                    return None;
                }
                if read::<bool>(&t.a, &k._lent_clock) {
                    t.expire_buffer(tick);
                } else {
                    write(&mut t.a, &k._cooling_tick, tick);
                    cooled(t, tick);
                }
                t.cooled_out(tick)
            })
        })
    }

    /// The first tick a lent cooling weapon needs its arsenal again.
    #[func]
    fn cooling_clock(&self, arsenal: Gd<Object>, tick: i64) -> i64 {
        crate::calls::hit("GSSimArsenalTurn.cooling_clock");
        KEYS.with(|k| {
            turn::with(arsenal, |t| {
                if !read::<bool>(&t.a, &k._lent_clock) {
                    return tick;
                }
                let fires = t.hand().is_some_and(|h| matches!(t.mode(&h), AUTO | HOLD))
                    || read::<i64>(&t.a, &k._burst_left) > 0;
                let mut due = if fires {
                    read(&t.a, &k._next_use_tick)
                } else {
                    NEVER
                };
                let loaded: i64 = read(&t.a, &k._reload_done_tick);
                if read::<bool>(&t.a, &k._reloading) && loaded >= 0 {
                    due = due.min(loaded);
                }
                let until: i64 = read(&t.a, &k._buffer_until);
                if until >= 0 { due.min(until + 1) } else { due }
            })
        })
    }

    /// A lent tick the table's spread turned down: the behaviour's own, counted once.
    #[func]
    fn cooling_declined(&self, arsenal: Gd<Object>, tick: i64, gate: bool) {
        crate::calls::hit("GSSimArsenalTurn.cooling_declined");
        KEYS.with(|k| {
            let mut a = arsenal;
            loan::back(&mut a);
            turn::with(a, |t| {
                if read::<i64>(&t.a, &k._cooling_tick) == tick {
                    t.hold(-1);
                }
                posed(t, tick, gate, k);
                t.hold(1);
            });
        });
    }

    /// Lends the weapon's spread to a table's row.
    #[func]
    fn lend_spread(
        &self,
        arsenal: Gd<Object>,
        table: Variant,
        row: i64,
        cooling: bool,
        epoch: i64,
    ) -> bool {
        crate::calls::hit("GSSimArsenalTurn.lend_spread");
        Self::lend(arsenal, &table, row, cooling, epoch)
    }

    /// Ends a reload due on `tick`.
    #[func]
    fn advance_reload(&self, arsenal: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimArsenalTurn.advance_reload");
        turn::with(arsenal, |t| t.advance_reload(tick));
    }

    /// The arsenal's empty outcome.
    #[func]
    fn idle_outcome(&self, mut arsenal: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.idle_outcome");
        outcome::idle(&mut arsenal)
    }

    #[func]
    fn set_phase_timers(&self, on: bool) {
        crate::calls::hit("GSSimArsenalTurn.set_phase_timers");
        PHASES.on.store(on, Relaxed);
    }

    #[func]
    fn phase_timers(&self) -> bool {
        crate::calls::hit("GSSimArsenalTurn.phase_timers");
        PHASES.on.load(Relaxed)
    }

    /// Microseconds per part of a tick, in the order of `GSWeaponArsenal.PHASES`.
    #[func]
    fn phase_us(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimArsenalTurn.phase_us");
        PackedInt64Array::from(PHASES.us.each_ref().map(|us| us.load(Relaxed)))
    }

    /// Full ticks, idle ticks, and idle ticks that rested.
    #[func]
    fn phase_calls(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimArsenalTurn.phase_calls");
        PackedInt64Array::from(PHASES.calls.each_ref().map(|calls| calls.load(Relaxed)))
    }

    #[func]
    fn clear_phases(&self) {
        crate::calls::hit("GSSimArsenalTurn.clear_phases");
        for sum in PHASES.us.iter().chain(&PHASES.calls) {
            sum.store(0, Relaxed);
        }
    }
}

/// One idle or cooling weapon stepped from its posture row (nine floats and the still flag): its outcome and its
/// definition. `None`, with nothing touched, when it has no native spread.
pub(super) fn row_step(
    arsenal: Gd<Object>,
    cooling: bool,
    tick: i64,
    row: &[f64],
    gate: bool,
) -> Option<(Gd<Object>, Gd<Object>)> {
    KEYS.with(|k| {
        RESTING.with(|resting| {
            if !cooling {
                read_callable(&arsenal, &k.idle_posture)?;
            }
            let a = arsenal.clone();
            let (out, def, took) = turn::with(arsenal, |t| {
                if cooling && t.reload_due(tick) {
                    return None;
                }
                let mut hand = t.hand()?;
                let spread = match resting.twin(&t.a, &mut hand.behaviour) {
                    Some(s) => s,
                    None => twin(&t.a, &mut hand, k)?
                        .try_cast::<GSSimWeaponSpread>()
                        .ok()?,
                };
                let rest = !cooling && row[9] != 0.0 && rests(&t.a, k);
                let out = if cooling {
                    write(&mut t.a, &k._cooling_tick, tick);
                    cooled(t, tick);
                    t.cooled_out(tick)
                } else {
                    t.let_go();
                    t.idle()
                };
                let took = resting.step(&spread, &mut hand.behaviour, row, rest);
                if !took && cooling {
                    t.hold(-1);
                    posed(t, tick, gate, k);
                    t.hold(1);
                }
                Some((out?, hand.def.clone(), took))
            })?;
            if !took && !cooling {
                idle(a);
            }
            Some((out, def))
        })
    })
}
