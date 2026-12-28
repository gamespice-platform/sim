//! `GSSimArsenalTurn`: a `GSWeaponArsenal`'s ticks. One object serves every arsenal; each call names its own.

use super::outcome;
use super::turn::{self, AUTO, Framed, HOLD, Hand, Turn};
use crate::names::{held, names, read, write};
use crate::weapon::GSSimWeaponSpread;
use crate::weapon_rest::Resting;
use godot::prelude::*;
use std::cell::Cell;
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
    _lent, _lent_cooling, _lent_clock, _lent_epoch, _lent_revision, _revision_box, idle_recall, _clock_lendable,
    // a behaviour
    state, rest_ready, rest_tick, rest_take, behaviour_tick = "tick", idle_row_framed, idle_native, lend,
    // the context
    replayed, ctx_authority = "authority", aiming,
});

thread_local! {
    static KEYS: Keys = Keys::default();
    static RESTING: Resting = Resting::new();
}

/// Time spent per part of a tick, summed while a profiler has it on.
#[derive(Default)]
pub(super) struct Phases {
    on: Cell<bool>,
    us: Cell<[i64; 5]>,
    calls: Cell<[i64; 3]>,
}

impl Phases {
    pub(super) fn start(&self) -> Option<Instant> {
        self.on.get().then(Instant::now)
    }

    /// Adds the time since `lap` to `phase` and starts the next one.
    pub(super) fn lap(&self, phase: usize, lap: &mut Option<Instant>) {
        let Some(since) = lap else { return };
        let mut us = self.us.get();
        us[phase] += i64::try_from(since.elapsed().as_micros()).unwrap_or(0);
        self.us.set(us);
        *since = Instant::now();
    }

    pub(super) fn count(&self, what: usize) {
        if self.on.get() {
            let mut calls = self.calls.get();
            calls[what] += 1;
            self.calls.set(calls);
        }
    }
}

/// Runs the ticks of `GSWeaponArsenal`s.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimArsenalTurn {
    phases: Phases,
}

/// The arguments every behaviour call with the arsenal's rules ends in.
fn rules(a: &Gd<Object>, k: &Keys) -> [Variant; 3] {
    [a.get(&k.spread_rules), a.get(&k.crosshair_cone), a.get(&k.tick_rate)]
}

/// The behaviour's native spread, when it has one that may be ticked for it.
fn twin(a: &Gd<Object>, hand: &mut Hand, k: &Keys) -> Option<Gd<Object>> {
    let made = hand.behaviour.call(&k.idle_native, &rules(a, k));
    made.try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// Whether an idle spread may be left alone while its carrier stands still.
fn rests(a: &Gd<Object>, k: &Keys) -> bool {
    let coned = read::<bool>(a, &k.crosshair_cone) && held::<Object>(a, &k.spread_rules).is_some();
    read::<bool>(a, &k.idle_rest_skip) && read_callable(a, &k.idle_still).is_some() && !coned
}

fn read_callable(a: &Gd<Object>, name: &StringName) -> Option<Callable> {
    a.get(name).try_to::<Callable>().ok().filter(Callable::is_valid)
}

/// One joined row: the native spread, its state, the behaviour, whose it is, and whether it may rest.
fn join(entries: &mut VarArray, hand: &Hand, twin: &Gd<Object>, who: i64, rest: bool, k: &Keys) {
    entries.push(&twin.to_variant());
    entries.push(&hand.behaviour.get(&k.state));
    entries.push(&hand.behaviour.to_variant());
    entries.push(&who.to_variant());
    entries.push(&rest.to_variant());
}

/// The behaviour's tick on a cooling weapon, with a posture asked of the carrier.
fn posed(t: &mut Turn, tick: i64, gate: bool, k: &Keys) {
    let Some(ask) = read_callable(&t.a, &k.idle_posture) else { return };
    let Ok(mut ctx) = ask.call(&[]).try_to::<Gd<Object>>() else { return };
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

impl GSSimArsenalTurn {
    /// An idle tick that asks the behaviour itself: resting when it may, else posed.
    fn idle_asked(&self, t: &mut Turn, k: &Keys) -> Option<Gd<Object>> {
        t.let_go();
        self.phases.count(1);
        let mut lap = self.phases.start();
        let mut hand = t.hand()?;
        let mut ctx: Option<Gd<Object>> = None;
        if read::<bool>(&t.a, &k.idle_rest_skip)
            && let Some(still) = read_callable(&t.a, &k.idle_still)
        {
            let split = read_callable(&t.a, &k._posture_unless_still);
            let kind = if split.is_some() {
                hand.behaviour.call(&k.rest_ready, &[]).try_to().unwrap_or(REST_UNSPLIT)
            } else {
                REST_UNSPLIT
            };
            let rested = match (kind, split) {
                (REST_FREE, _) => true,
                // One motion read answers both the stillness and the posture.
                (REST_IF_STILL, Some(split)) => {
                    ctx = split.call(&[]).try_to::<Option<Gd<Object>>>().ok().flatten();
                    if ctx.is_none() {
                        hand.behaviour.call(&k.rest_take, &[kind.to_variant()]);
                    }
                    ctx.is_none()
                }
                (REST_UNSPLIT, _) => hand.behaviour.call(&k.rest_tick, &[still.to_variant()]).booleanize(),
                _ => false,
            };
            if rested {
                self.phases.lap(3, &mut lap);
                self.phases.count(2);
                return t.idle();
            }
        }
        self.phases.lap(3, &mut lap);
        if ctx.is_none()
            && let Some(ask) = read_callable(&t.a, &k.idle_posture)
        {
            ctx = ask.call(&[]).try_to::<Option<Gd<Object>>>().ok().flatten();
        }
        hand.behaviour.call(&k.behaviour_tick, &[ctx.to_variant()]);
        self.phases.lap(4, &mut lap);
        t.idle()
    }

    /// Hands the behaviour one posture row; what it did with it.
    fn row(t: &Turn, hand: &mut Hand, row: &PackedFloat64Array, rest: bool, k: &Keys) -> i64 {
        let [rules, cone, rate] = rules(&t.a, k);
        let args = [row.to_variant(), rest.to_variant(), rules, cone, rate];
        hand.behaviour.call(&k.idle_row_framed, &args).try_to().unwrap_or(ROW_DECLINED)
    }

    fn lend(arsenal: Gd<Object>, table: &Variant, row: i64, cooling: bool, epoch: i64) -> bool {
        KEYS.with(|k| {
            let mut a = arsenal;
            a.call(&k.idle_recall, &[]);
            if read_callable(&a, &k.idle_posture).is_none() {
                return false;
            }
            turn::with(a, |t| {
                let Some(mut hand) = t.hand() else { return false };
                let Some(twin) = twin(&t.a, &mut hand, k) else { return false };
                let rest = !cooling && rests(&t.a, k);
                let args =
                    [table.clone(), row.to_variant(), twin.to_variant(), rest.to_variant(), t.a.get(&k.tick_rate)];
                if !hand.behaviour.call(&k.lend, &args).booleanize() {
                    return false;
                }
                if !cooling {
                    t.let_go();
                }
                let clock = cooling && t.a.call(&k._clock_lendable, &[]).booleanize();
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

fn read_any(a: &Gd<Object>, name: &StringName) -> godot::builtin::AnyArray {
    a.get(name).to()
}

#[godot_api]
impl GSSimArsenalTurn {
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
        turn::with(arsenal, |t| t.run(&command, &mut ctx, previous, Framed { gate, clock: &self.phases }))
    }

    /// A tick with nothing pressed and nothing due.
    #[func]
    fn idle_tick(&self, arsenal: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.idle_tick");
        KEYS.with(|k| turn::with(arsenal, |t| self.idle_asked(t, k)))
    }

    /// [`Self::idle_tick`] with the carrier's posture as a row.
    #[func]
    fn idle_tick_row(&self, arsenal: Gd<Object>, row: PackedFloat64Array, still: bool) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.idle_tick_row");
        KEYS.with(|k| {
            turn::with(arsenal, |t| {
                if read_callable(&t.a, &k.idle_posture).is_none() {
                    return self.idle_asked(t, k);
                }
                let mut lap = self.phases.start();
                let rest = still
                    && read::<bool>(&t.a, &k.idle_rest_skip)
                    && read_callable(&t.a, &k.idle_still).is_some();
                let took = Self::row(t, &mut t.hand()?, &row, rest, k);
                if took == ROW_DECLINED {
                    return self.idle_asked(t, k);
                }
                t.let_go();
                self.phases.count(1);
                if took == ROW_RESTED {
                    self.phases.count(2);
                }
                self.phases.lap(if took == ROW_RESTED { 3 } else { 4 }, &mut lap);
                t.idle()
            })
        })
    }

    /// Joins an idle weapon to a batch as carrier `who`; `None` when it needs a tick of its own.
    #[func]
    fn idle_batch_add(&self, arsenal: Gd<Object>, mut entries: VarArray, who: i64) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.idle_batch_add");
        KEYS.with(|k| {
            read_callable(&arsenal, &k.idle_posture)?;
            turn::with(arsenal, |t| {
                let mut hand = t.hand()?;
                let twin = twin(&t.a, &mut hand, k)?;
                join(&mut entries, &hand, &twin, who, rests(&t.a, k), k);
                t.let_go();
                t.idle()
            })
        })
    }

    /// Joins a cooling weapon to a batch; `None` on a tick its reload ends, or without a native spread.
    #[func]
    fn cooling_batch_add(
        &self,
        arsenal: Gd<Object>,
        mut entries: VarArray,
        who: i64,
        tick: i64,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArsenalTurn.cooling_batch_add");
        KEYS.with(|k| {
            turn::with(arsenal, |t| {
                if t.reload_due(tick) {
                    return None;
                }
                let mut hand = t.hand()?;
                let twin = twin(&t.a, &mut hand, k)?;
                join(&mut entries, &hand, &twin, who, false, k);
                write(&mut t.a, &k._cooling_tick, tick);
                cooled(t, tick);
                t.cooled_out(tick)
            })
        })
    }

    /// A held attack inside the cadence, with the carrier's posture as a row.
    #[func]
    fn cooling_tick_row(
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
                let mut lap = self.phases.start();
                if Self::row(t, &mut t.hand()?, &row, false, k) == ROW_DECLINED {
                    posed(t, tick, gate, k);
                }
                self.phases.count(0);
                self.phases.lap(1, &mut lap);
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
                let mut due = if fires { read(&t.a, &k._next_use_tick) } else { NEVER };
                let loaded: i64 = read(&t.a, &k._reload_done_tick);
                if read::<bool>(&t.a, &k._reloading) && loaded >= 0 {
                    due = due.min(loaded);
                }
                let until: i64 = read(&t.a, &k._buffer_until);
                if until >= 0 { due.min(until + 1) } else { due }
            })
        })
    }

    /// A joined or lent tick the native spread turned down: the behaviour's own, counted once.
    /// `tick` is -1 for a batch's, which counted it when it joined.
    #[func]
    fn cooling_declined(&self, arsenal: Gd<Object>, tick: i64, gate: bool) {
        crate::calls::hit("GSSimArsenalTurn.cooling_declined");
        KEYS.with(|k| {
            let mut a = arsenal;
            if tick >= 0 {
                a.call(&k.idle_recall, &[]);
            }
            turn::with(a, |t| {
                let counted: i64 = read(&t.a, &k._cooling_tick);
                if tick < 0 || counted == tick {
                    t.hold(-1);
                }
                posed(t, if tick < 0 { counted } else { tick }, gate, k);
                t.hold(1);
            });
        });
    }

    /// Lends the weapon's spread to a table's row.
    #[func]
    fn lend_spread(&self, arsenal: Gd<Object>, table: Variant, row: i64, cooling: bool, epoch: i64) -> bool {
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
        self.phases.on.set(on);
    }

    #[func]
    fn phase_timers(&self) -> bool {
        crate::calls::hit("GSSimArsenalTurn.phase_timers");
        self.phases.on.get()
    }

    /// Microseconds per part of a tick, in the order of `GSWeaponArsenal.PHASES`.
    #[func]
    fn phase_us(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimArsenalTurn.phase_us");
        PackedInt64Array::from(self.phases.us.get())
    }

    /// Full ticks, idle ticks, and idle ticks that rested.
    #[func]
    fn phase_calls(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimArsenalTurn.phase_calls");
        PackedInt64Array::from(self.phases.calls.get())
    }

    #[func]
    fn clear_phases(&self) {
        crate::calls::hit("GSSimArsenalTurn.clear_phases");
        self.phases.us.take();
        self.phases.calls.take();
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
            let mut a = arsenal.clone();
            let (out, def, took) = turn::with(arsenal, |t| {
                if cooling && t.reload_due(tick) {
                    return None;
                }
                let mut hand = t.hand()?;
                let spread = match resting.twin(&t.a, &mut hand.behaviour) {
                    Some(s) => s,
                    None => twin(&t.a, &mut hand, k)?.try_cast::<GSSimWeaponSpread>().ok()?,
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
                a.call("idle_tick", &[]);
            }
            Some((out, def))
        })
    })
}
