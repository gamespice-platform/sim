//! `GSSimControllerBatch`: the loops of gs-player-controller's `GSFpsControllerBatch` over a tick's players: every tick
//! start, the game's hooks between, every tick end, and the signals afterwards.
//!
//! The controllers a steady tick leaves alone go through `GSSimRosterTick` a run at a time; the rest are started and ended
//! here (or by the controller's own `begin_tick`/`end_tick` when a game overrides a method these loops stand in for).

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{CollisionObject3D, Script as EngineScript};
use godot::prelude::*;

use crate::batch::GSSimMotorBatch;
use crate::names::{held, names, read, write};
use crate::roster_tick::{GSSimRosterTick, add};
use crate::roster_tick_end::EVENT_IN;

/// A row left out, and a row without a motor tick (`GSFpsControllerBatch.ABSENT`, `NO_MOTOR`).
const ABSENT: i32 = -1;
const NO_MOTOR: i32 = -2;
/// The most rows one call of the game's `span` takes.
const SPAN_ROWS: usize = 16;
/// What `GSSimRosterTick.walk_row` answers.
const LANE_RAN: i64 = 2;
const LANE_ENDED: i64 = 4;
const LANE_OPENED: i64 = 16;
const LANE_PLACED: i64 = 32;
const LANE_MOVED: i64 = 64;
/// `GSFpsMotorBatch.ROSTER_EVENTS | ROSTER_BEFORE`: what a whole lane tick needs.
const LANE_NEEDS: i64 = 2 | 4;
/// `GSFpsMotor.EVENTS_KNOWN`.
const EVENTS_KNOWN: i64 = 64;
/// `GSFpsController.Drive.REMOTE` and `GSFpsState.Mode.AIR`.
const DRIVE_REMOTE: i64 = 2;
const MODE_AIR: f64 = 1.0;
/// The state columns `_before_f` keeps for the tick end's comparisons.
const BEFORE: [usize; 6] = [9, 1, 4, 30, 17, 22];
const MODE: usize = 9;
const CROUCH: usize = 30;
/// Bits of the event table's side column.
const SIDE_SURFACE: i64 = 1;
const SIDE_MODIFIERS: i64 = 2;
const SIDE_SIMULATED: i64 = 4;
/// Integers a derived event takes.
const EVENT_INTS: usize = 4;

names!(Keys {
    controllers, rows, deltas, faults, span_rows, span, span_rests, span_post, active, hooked,
    plain = "_plain", ticks = "_roster_tick",
    roster_begins, roster_ends, native_begins, native_ends, native_lanes, native_begin_us, native_end_us,
    native_timers, place_calls, place_rows, place_moved,
    profile,
    // The motor batch.
    add, reserve, native, roster_flags, answered, told, finish, skip, ready_to, count_lane,
    // The event table.
    slots_ready, record_row = "_record_event_row", mark_side, native_table, derive, clear, ints, side, row_count, count,
    // The controller.
    controller, begin_tick, end_tick, dispatch_events, motor, state, current_command, tunables, body, stats, observe_stats, drive,
    started = "_started", gate_abilities = "_gate_abilities", repeat_command = "_repeat_command",
    position_two_back = "_position_two_back", previous_state = "_previous_state", before_f = "_before_f",
    before_surface = "_before_surface", before_launches = "_before_launches", before_dashes = "_before_dashes",
    before_wall_jumps = "_before_wall_jumps", external_velocity = "_external_velocity",
    consume_external = "_consume_external_velocity", replaying = "_replaying", tick = "_tick", body_node = "_body_node",
    capsule = "_capsule", apply_collider = "_apply_collider", ev_side = "_ev_side", report_changes = "_report_changes",
    last_modifiers = "_last_modifiers", stats_previous = "_stats_previous", event_rows, event_entity,
    ev_surface_from = "_ev_surface_from", ev_surface_to = "_ev_surface_to", ev_added = "_ev_added",
    ev_removed = "_ev_removed", surface_changed, modifier_added, modifier_removed, simulated,
    // The motor and the state.
    launches, dashes, wall_jumps, batch_events_begin, batch_events, tick_events, batch_before, batch_slot, perf_caches,
    f = "_f", surface, modifiers, position, crouch_fraction, is_crouched, airborne_time, batch_dirty,
    can_noclip, collision_mask, step_height, observe, duplicate_command,
});

type Object3 = Gd<Object>;

fn list(of: &Object3, name: &StringName) -> Option<AnyArray> {
    of.get(name).try_to().ok()
}

fn yes(of: &mut Object3, name: &StringName, args: &[Variant]) -> bool {
    of.call(name, args).try_to().unwrap_or(false)
}

fn whole(of: &mut Object3, name: &StringName, args: &[Variant]) -> i64 {
    of.call(name, args).try_to().unwrap_or(0)
}

fn feet(f: &[f64]) -> Vector3 {
    Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32)
}

/// What a pass adds to `GSFpsControllerBatch`'s counters.
#[derive(Default)]
struct Counts {
    begins: i64,
    ends: i64,
    native_begins: i64,
    native_ends: i64,
    lanes: i64,
    begin_us: i64,
    end_us: i64,
    place_calls: i64,
    place_rows: i64,
    place_moved: i64,
}

/// One tick of a batch: its rows, and what the loops hold between them.
struct Pass<'a> {
    k: &'a Keys,
    roster: Object3,
    batch: Object3,
    events: Object3,
    ticks: Gd<GSSimRosterTick>,
    native: Option<Gd<GSSimMotorBatch>>,
    /// What a plain controller's motor asks for "did a hook change", see [method GSFpsMotor.batch_events_begin].
    base: Option<Gd<EngineScript>>,
    tick: i64,
    controllers: Vec<Option<Object3>>,
    deltas: Vec<f64>,
    rows: Vec<i32>,
    plain: Vec<u8>,
    flat: bool,
    hooked: bool,
    slots: bool,
    /// GameSpice Sim may end rows itself.
    ends: bool,
    timed: bool,
    waiting: Vec<(Gd<Node3D>, i64)>,
    n: Counts,
}

impl Pass<'_> {
    /// Hands the script the rows as they stand: `GSSimRosterTick` and the game's hooks read them there.
    fn show(&mut self) {
        write(&mut self.roster, &self.k.rows, PackedInt32Array::from(&self.rows[..]));
        write(&mut self.roster, &self.k.plain, PackedByteArray::from(&self.plain[..]));
    }

    fn take_back(&mut self) {
        self.rows = read::<PackedInt32Array>(&self.roster, &self.k.rows).to_vec();
        self.plain = read::<PackedByteArray>(&self.roster, &self.k.plain).to_vec();
    }

    fn clock(&self) -> Option<std::time::Instant> {
        self.timed.then(std::time::Instant::now)
    }

    fn is_plain(&mut self, c: &Object3) -> bool {
        self.flat && self.ticks.bind_mut().plain_controller(c)
    }

    fn add_row(&mut self, c: &Object3, d: f64) -> i32 {
        let k = self.k;
        let row = whole(
            &mut self.batch,
            &k.add,
            &[c.get(&k.motor), c.get(&k.state), c.get(&k.current_command), d.to_variant()],
        );
        row as i32
    }

    /// Whether GameSpice Sim may start and end this batch's rows itself.
    fn roster_flags(&mut self) -> i64 {
        self.batch.call(&self.k.roster_flags, &[]).try_to().unwrap_or(-1)
    }

    /// Every row's tick start, its delta asked of the game row by row.
    fn begin_asked(&mut self, pre: &Callable) {
        let k = self.k;
        for i in 0..self.controllers.len() {
            self.rows[i] = ABSENT;
            let Some(mut c) = self.controllers[i].clone() else {
                continue;
            };
            let answer = pre.call(&[(i as i64).to_variant()]);
            let d: f64 = answer.try_to_relaxed().unwrap_or(-1.0);
            if d < 0.0 {
                continue;
            }
            self.deltas[i] = d;
            self.plain[i] = u8::from(self.is_plain(&c));
            let ran = d > 0.0 && yes(&mut c, &k.begin_tick, &[self.tick.to_variant(), d.to_variant()]);
            self.rows[i] = if ran { self.add_row(&c, d) } else { NO_MOTOR };
        }
        write(&mut self.roster, &k.deltas, PackedFloat64Array::from(&self.deltas[..]));
        self.show();
    }

    /// Every row's tick start, the deltas filled beforehand. `offer` off: GameSpice Sim refused these rows already.
    fn begin_filled(&mut self, offer: bool) {
        let k = self.k;
        let n = self.controllers.len();
        let flags = if offer && self.flat { self.roster_flags() } else { -1 };
        let native = if flags >= 0 {
            let _ = self.batch.call(&k.reserve, &[(n as i64).to_variant()]);
            self.native.clone()
        } else {
            None
        };
        let mut dirty = false;
        let mut i = 0;
        while i < n {
            if let Some(native) = &native {
                if dirty {
                    self.show();
                    dirty = false;
                }
                let at = self.clock();
                let said = self.ticks.bind_mut().begin_rows(
                    self.roster.clone(),
                    self.batch.clone(),
                    native.clone(),
                    i as i64,
                    flags,
                );
                self.n.begin_us += at.map_or(0, |t| t.elapsed().as_micros() as i64);
                self.n.begins += i64::from(said.y);
                self.n.native_begins += i64::from(said.y);
                self.take_back();
                if said.x as usize > i {
                    i = said.x as usize;
                    continue;
                }
            }
            self.rows[i] = ABSENT;
            dirty = true;
            let d = self.deltas[i];
            if let Some(c) = self.controllers[i].clone().filter(|_| d >= 0.0) {
                self.rows[i] = NO_MOTOR;
                let plain = self.is_plain(&c);
                self.plain[i] = u8::from(plain);
                if d > 0.0 {
                    self.begin_row(i, c, plain, d);
                }
            }
            i += 1;
        }
        self.show();
    }

    fn begin_row(&mut self, i: usize, mut c: Object3, plain: bool, d: f64) {
        let k = self.k;
        let ran = if plain {
            self.begin_plain(&mut c).is_some()
        } else {
            yes(&mut c, &k.begin_tick, &[self.tick.to_variant(), d.to_variant()])
        };
        if ran {
            self.rows[i] = self.add_row(&c, d);
        }
    }

    /// `GSFpsController.begin_tick` of a controller that overrides nothing; `None` when it does not tick.
    fn begin_plain(&mut self, c: &mut Object3) -> Option<()> {
        let k = self.k;
        if !read::<bool>(c, &k.started) || read::<i64>(c, &k.drive) == DRIVE_REMOTE {
            return None;
        }
        let state: Object3 = held(c, &k.state)?;
        let mut motor: Object3 = held(c, &k.motor)?;
        let tunables: Option<Object3> = held(c, &k.tunables);
        self.n.begins += 1;
        if tunables.as_ref().is_some_and(|t| read::<bool>(t, &k.can_noclip)) {
            let _ = c.call(&k.gate_abilities, &[]);
        }
        if c.get(&k.current_command).is_nil() {
            let again = c.call(&k.repeat_command, &[]);
            c.set(&k.current_command, &again);
        }
        let f: PackedFloat64Array = read(&state, &k.f);
        let f = f.as_slice();
        if f.len() <= CROUCH {
            return None;
        }
        if let Some(mut previous) = held::<Object>(c, &k.previous_state) {
            c.set(&k.position_two_back, &previous.get(&k.position));
            write(&mut previous, &k.position, feet(f));
            write(&mut previous, &k.crouch_fraction, f[CROUCH]);
        }
        let mut before: PackedFloat64Array = read(c, &k.before_f);
        for (to, from) in before.as_mut_slice().iter_mut().zip(BEFORE) {
            *to = f[from];
        }
        write(c, &k.before_f, before);
        c.set(&k.before_surface, &state.get(&k.surface));
        for (to, from) in [
            (&k.before_launches, &k.launches),
            (&k.before_dashes, &k.dashes),
            (&k.before_wall_jumps, &k.wall_jumps),
        ] {
            c.set(to, &motor.get(from));
        }
        let owner = match &self.base {
            Some(base) if self.hooked => base.to_variant(),
            _ => c.get_script().to_variant(),
        };
        let _ = motor.call(&k.batch_events_begin, &[owner, c.get(&k.external_velocity)]);
        if read::<Vector3>(c, &k.external_velocity) != Vector3::ZERO {
            let replaying = c.get(&k.replaying);
            let _ = c.call(&k.consume_external, &[state.to_variant(), replaying]);
        }
        if let (Some(mut body), Some(tunables)) = (held::<CollisionObject3D>(c, &k.body), &tunables) {
            let mask = read::<i64>(tunables, &k.collision_mask) as u32;
            if body.get_collision_mask() != mask {
                body.set_collision_mask(mask);
            }
        }
        Some(())
    }

    /// `GSFpsController.end_tick` of a controller that overrides nothing. `together`: its node may wait for its neighbours'.
    fn end_plain(&mut self, i: usize, c: &mut Object3, together: bool) -> Option<()> {
        let k = self.k;
        let delta = self.deltas[i];
        let mut state: Object3 = held(c, &k.state)?;
        let mut motor: Object3 = held(c, &k.motor)?;
        self.n.ends += 1;
        write(c, &k.tick, self.tick);
        let motor_events: i64 = read(&motor, &k.batch_events);
        write(&mut motor, &k.tick_events, motor_events);
        write(&mut motor, &k.batch_events, 0i64);
        let slot: i64 = read(&motor, &k.batch_slot);
        let resident = motor_events & EVENTS_KNOWN != 0
            && read::<bool>(&motor, &k.batch_before)
            && !read::<bool>(&state, &k.batch_dirty);
        let f: PackedFloat64Array = read(&state, &k.f);
        let f = f.as_slice();
        if let Some(mut node) = held::<Node3D>(c, &k.body_node) {
            if together && resident {
                self.waiting.push((node, slot));
            } else if node.get_global_position() != feet(f) {
                node.set_global_position(feet(f));
            }
        }
        if !c.get(&k.capsule).is_nil() {
            let _ = c.call(&k.apply_collider, &[state.to_variant()]);
        }
        write(c, &k.ev_side, 0i64);
        let before = c.get(&k.before_surface);
        if state.get(&k.surface) != before || state.get(&k.modifiers) != c.get(&k.last_modifiers) {
            let crouched = state.call(&k.is_crouched, &[]);
            let _ = c.call(&k.report_changes, &[crouched, before]);
        }
        let replaying: bool = read(c, &k.replaying);
        let side: i64 = read(c, &k.ev_side);
        let step = held::<Object>(c, &k.tunables).map(|t| read::<f64>(&t, &k.step_height));
        if let (true, Some(step)) = (resident && self.slots, step) {
            let entity: i64 = read(c, &k.event_entity);
            let told = [entity as f64, f64::from(u8::from(replaying)), step, slot as f64];
            self.ticks.bind().record(&mut self.events, &[told]);
        } else {
            let _ = c.call(&k.record_row, &[self.events.to_variant()]);
        }
        let _ = self.events.call(&k.mark_side, &[(side | SIDE_SIMULATED).to_variant()]);
        if replaying {
            return Some(());
        }
        let airborne = if f[MODE] == MODE_AIR {
            read::<f64>(&state, &k.airborne_time) + delta
        } else {
            0.0
        };
        write(&mut state, &k.airborne_time, airborne);
        if read::<bool>(c, &k.observe_stats) {
            let command = c.get(&k.current_command);
            let previous = c.get(&k.stats_previous);
            if let Some(mut stats) = held::<Object>(c, &k.stats) {
                let args = [state.to_variant(), command, previous.clone(), delta.to_variant()];
                let _ = stats.call(&k.observe, &args);
            }
            if (previous.is_nil() || !read::<bool>(&motor, &k.perf_caches))
                && let Some(mut command) = held::<Object>(c, &k.current_command)
            {
                let copy = command.call(&k.duplicate_command, &[]);
                c.set(&k.stats_previous, &copy);
            }
        }
        Some(())
    }

    /// Puts the nodes of the rows ended together where their motors ended.
    fn place_waiting(&mut self) {
        if self.waiting.is_empty() {
            return;
        }
        self.n.place_calls += 1;
        self.n.place_rows += self.waiting.len() as i64;
        for (mut node, slot) in std::mem::take(&mut self.waiting) {
            let to = self
                .native
                .as_ref()
                .and_then(|native| native.bind().resident_cols(slot).map(feet));
            if let Some(to) = to.filter(|&to| node.get_global_position() != to) {
                node.set_global_position(to);
                self.n.place_moved += 1;
            }
        }
    }

    /// Ends rows `from` up to `to` in one pass; answers the first one left, `from` when it took none.
    fn end_native(&mut self, from: usize, to: usize) -> usize {
        self.place_waiting();
        let at = self.clock();
        let said = self.ticks.bind_mut().finish_rows(
            self.roster.clone(),
            self.batch.clone(),
            self.events.clone(),
            self.tick,
            from as i64,
            to as i64,
        );
        self.n.end_us += at.map_or(0, |t| t.elapsed().as_micros() as i64);
        self.n.ends += i64::from(said.y);
        self.n.native_ends += i64::from(said.y);
        self.n.place_calls += i64::from(said.z > 0);
        self.n.place_rows += i64::from(said.z);
        self.n.place_moved += i64::from(said.w);
        said.x as usize
    }

    /// Offers the game's own native call the rows from `from` on: `[next, waits, ended]`, `None` when it took none.
    fn run_active(&mut self, active: &Callable, from: usize) -> Option<[i64; 3]> {
        self.place_waiting();
        let said = active.call(&[
            self.ticks.to_variant(),
            self.events.to_variant(),
            (from as i64).to_variant(),
        ]);
        let said: PackedInt64Array = said.try_to().ok()?;
        let said = said.as_slice();
        if said.len() < 5 || said[2] == 0 {
            return None;
        }
        self.n.ends += said[2];
        self.n.native_ends += said[2];
        self.n.place_calls += i64::from(said[3] > 0);
        self.n.place_rows += said[3];
        self.n.place_moved += said[4];
        Some([said[0], said[1], said[2]])
    }

    /// Points a controller's tick end at the event table, as row `i`.
    fn open_events(&self, c: &mut Object3, i: usize) {
        c.set(&self.k.event_rows, &self.events.to_variant());
        write(c, &self.k.event_entity, i as i64);
    }

    fn shut_events(&self, c: &mut Object3) {
        c.set(&self.k.event_rows, &Variant::nil());
    }

    /// The controller's tick end of row `i`, its motor answer written.
    fn end_controller(&mut self, i: usize, c: &mut Object3, together: bool) {
        if self.plain[i] != 0 {
            let _ = self.end_plain(i, c, together);
        } else {
            self.place_waiting();
            let _ = c.call(&self.k.end_tick, &[self.tick.to_variant(), self.deltas[i].to_variant()]);
        }
    }

    fn answered(&mut self, row: i32) -> bool {
        yes(&mut self.batch, &self.k.answered, &[row.to_variant()])
    }

    fn pushed(&self, c: &Object3) -> bool {
        read::<Vector3>(c, &self.k.external_velocity) != Vector3::ZERO
    }

    /// Ends the motor row and the controller of row `i`; the batch's answer whether the hull world knows its rest.
    fn end_row(&mut self, i: usize, c: &mut Object3) -> bool {
        let row = self.rows[i];
        if self.ends && self.plain[i] != 0 && self.answered(row) && self.end_native(i, i + 1) > i {
            return yes(&mut self.batch, &self.k.told, &[row.to_variant()]);
        }
        let told = yes(&mut self.batch, &self.k.finish, &[row.to_variant()]);
        self.end_controller(i, c, false);
        told
    }

    /// Every row's part after the starts, in order; the rows that ran a motor tick.
    fn finish(&mut self, live: &Callable, post: &Callable) -> i64 {
        let k = self.k;
        let n = self.controllers.len();
        let span: Callable = read_call(&self.roster, &k.span);
        let span_post: Callable = read_call(&self.roster, &k.span_post);
        let active: Callable = read_call(&self.roster, &k.active);
        let spans = span.is_valid() && span_post.is_valid();
        let rests = spans && read::<bool>(&self.roster, &k.span_rests);
        if spans {
            let mut zero = PackedByteArray::new();
            zero.resize(n);
            write(&mut self.roster, &k.span_rows, zero);
        }
        let actives = self.ends && active.is_valid();
        let mut motored = 0;
        let mut faults = 0;
        let mut i = 0;
        while i < n {
            let row = self.rows[i];
            let Some(mut c) = self.controllers[i].clone().filter(|_| row != ABSENT) else {
                i += 1;
                continue;
            };
            if spans && (row >= 0 || rests) {
                // The game marks later rows from its hooks, in place.
                let marked: PackedByteArray = read(&self.roster, &k.span_rows);
                if marked.get(i).is_some_and(|m| m != 0) {
                    let to = self.run_span(i, marked.as_slice(), rests, &span, &span_post);
                    if to > i {
                        motored += self.rows[i..to].iter().filter(|&&r| r >= 0).count() as i64;
                        i = to;
                        continue;
                    }
                }
            }
            if actives
                && row >= 0
                && self.plain[i] != 0
                && self.answered(row)
                && let Some([next, waits, ended]) = self.run_active(&active, i)
            {
                motored += ended;
                i = usize::try_from(next).unwrap_or(n).max(i);
                if waits != 0 && i < n {
                    if let Some(mut c) = self.controllers[i].clone() {
                        self.open_events(&mut c, i);
                        self.tell(post, i, waits == 2);
                        self.shut_events(&mut c);
                    }
                    i += 1;
                }
                continue;
            }
            if !live.call(&[(i as i64).to_variant()]).try_to().unwrap_or(false) {
                faults += 1;
                if row >= 0 {
                    let _ = self.batch.call(&k.skip, &[row.to_variant()]);
                }
                i += 1;
                continue;
            }
            self.open_events(&mut c, i);
            let mut told = false;
            if row >= 0 {
                motored += 1;
                faults += i64::from(self.pushed(&c));
                told = self.end_row(i, &mut c);
            }
            self.tell(post, i, told);
            self.shut_events(&mut c);
            i += 1;
        }
        add(&mut self.roster, &k.faults, faults);
        motored
    }

    fn tell(&self, post: &Callable, i: usize, told: bool) {
        let _ = post.call(&[(i as i64).to_variant(), self.rows[i].to_variant(), told.to_variant()]);
    }

    /// The neighbouring marked rows from `from` on whose answers are ready: the game's part before, the tick ends, the
    /// game's part after. Answers the row the run ends before.
    fn run_span(
        &mut self,
        from: usize,
        marked: &[u8],
        rests: bool,
        span: &Callable,
        span_post: &Callable,
    ) -> usize {
        let k = self.k;
        let most = self.controllers.len().min(from + SPAN_ROWS).min(marked.len());
        let mut limit = from;
        let mut first = -1;
        let mut next = -1;
        while limit < most && marked[limit] != 0 {
            let row = self.rows[limit];
            let Some(c) = &self.controllers[limit] else {
                break;
            };
            if row >= 0 {
                if (next >= 0 && row != next) || self.pushed(c) {
                    break;
                }
                if first < 0 {
                    first = row;
                }
                next = row + 1;
            } else if row != NO_MOTOR
                || !rests
                || held::<Object>(c, &k.state).is_none_or(|s| read::<bool>(&s, &k.batch_dirty))
            {
                break;
            }
            limit += 1;
        }
        if first >= 0 {
            let ready = whole(&mut self.batch, &k.ready_to, &[first.to_variant(), next.to_variant()]);
            if ready < i64::from(next) {
                limit = from;
                while i64::from(self.rows[limit]) < ready {
                    limit += 1;
                }
            }
        }
        if limit == from {
            return from;
        }
        let to = span.call(&[(from as i64).to_variant(), (limit as i64).to_variant()]);
        let to = usize::try_from(to.try_to::<i64>().unwrap_or(0)).unwrap_or(0).min(limit);
        let mut i = from;
        while i < to {
            if self.rows[i] >= 0 {
                if self.ends && self.plain[i] != 0 {
                    let taken = self.end_native(i, to);
                    if taken > i {
                        i = taken;
                        continue;
                    }
                }
                if let Some(mut c) = self.controllers[i].clone() {
                    self.open_events(&mut c, i);
                    let _ = self.batch.call(&k.finish, &[self.rows[i].to_variant()]);
                    self.end_controller(i, &mut c, true);
                    self.shut_events(&mut c);
                }
            }
            i += 1;
        }
        self.place_waiting();
        if to > from {
            let _ = span_post.call(&[(from as i64).to_variant(), (to as i64).to_variant()]);
            return to;
        }
        from
    }

    /// A lane's whole tick in one pass of the roster tick; its LANE_ bits, `None` when it may not be offered.
    fn walk(&mut self, delta: f64) -> Option<i64> {
        let k = self.k;
        if !self.slots || !self.flat {
            return None;
        }
        let flags = self.roster_flags();
        if flags < 0 || flags & LANE_NEEDS != LANE_NEEDS {
            return None;
        }
        let server = self.events.call(&k.native_table, &[]).try_to().ok()?;
        let mut c = self.controllers.first()?.clone()?;
        self.open_events(&mut c, 0);
        let at = self.clock();
        let took = self.ticks.bind_mut().walk_row(
            self.roster.clone(),
            self.batch.clone(),
            self.events.clone(),
            server,
            self.tick,
            delta,
            flags,
        );
        self.n.begin_us += at.map_or(0, |t| t.elapsed().as_micros() as i64);
        self.shut_events(&mut c);
        if took == 0 {
            return Some(0);
        }
        self.n.begins += 1;
        self.n.native_begins += 1;
        let opened = took & LANE_OPENED != 0;
        let ran = took & LANE_RAN != 0;
        let _ = self.batch.call(&k.count_lane, &[opened.to_variant(), ran.to_variant()]);
        if took & LANE_ENDED != 0 {
            let placed = i64::from(took & LANE_PLACED != 0);
            self.n.ends += 1;
            self.n.native_ends += 1;
            self.n.lanes += 1;
            self.n.place_calls += placed;
            self.n.place_rows += placed;
            self.n.place_moved += i64::from(took & LANE_MOVED != 0);
        }
        self.take_back();
        Some(took)
    }

    /// What a lane's tick has left after `took`; whether it ticked.
    fn rest(&mut self, took: i64, offer: bool) -> bool {
        if took == 0 {
            self.begin_filled(offer);
        }
        if self.rows.first().is_none_or(|&row| row < 0) {
            return false;
        }
        let Some(mut c) = self.controllers[0].clone() else {
            return false;
        };
        self.open_events(&mut c, 0);
        let _ = self.end_row(0, &mut c);
        self.shut_events(&mut c);
        true
    }

    /// Adds the pass's counts to the batch script's.
    fn count(mut self) {
        let k = self.k;
        let n = &self.n;
        for (name, by) in [
            (&k.roster_begins, n.begins),
            (&k.roster_ends, n.ends),
            (&k.native_begins, n.native_begins),
            (&k.native_ends, n.native_ends),
            (&k.native_lanes, n.lanes),
            (&k.native_begin_us, n.begin_us),
            (&k.native_end_us, n.end_us),
            (&k.place_calls, n.place_calls),
            (&k.place_rows, n.place_rows),
            (&k.place_moved, n.place_moved),
        ] {
            if by != 0 {
                add(&mut self.roster, name, by);
            }
        }
    }
}

fn read_call(of: &Object3, name: &StringName) -> Callable {
    of.get(name).try_to().unwrap_or_else(|_| Callable::invalid())
}

/// Each row of [param events] in order: its controller's motor events, then the signals its tick end held. A row whose
/// entity [param find] has no controller for has its events passed over.
fn emit_rows(k: &Keys, events: &mut Object3, find: impl Fn(i64) -> Option<Object3>) {
    // A handler may run another tick on the table: walk what it held.
    let rows: PackedFloat64Array = read(&*events, &k.rows);
    let sides: PackedInt32Array = read(&*events, &k.side);
    let ints: PackedInt32Array = read(&*events, &k.ints);
    let count = read::<i64>(&*events, &k.count).max(0) as usize;
    let row_count = read::<i64>(&*events, &k.row_count).max(0) as usize;
    let entity_of =
        |cursor: usize| (cursor < count).then(|| ints.get(cursor * EVENT_INTS)).flatten().map(i64::from);
    let mut cursor = 0;
    for r in 0..row_count {
        let entity = rows.get(r * EVENT_IN).unwrap_or(-1.0) as i64;
        let Some(mut c) = find(entity).filter(|c| c.is_instance_valid()) else {
            while entity_of(cursor) == Some(entity) {
                cursor += 1;
            }
            continue;
        };
        if entity_of(cursor) == Some(entity) {
            let args = [events.to_variant(), (cursor as i64).to_variant()];
            cursor = usize::try_from(whole(&mut c, &k.dispatch_events, &args)).unwrap_or(cursor);
        }
        emit_side(k, &mut c, sides.get(r).map_or(0, i64::from));
    }
}

/// Emits what event row `side` holds for `c`: its surface change, the modifiers added and removed, and `simulated`.
fn emit_side(k: &Keys, c: &mut Object3, side: i64) {
    if side & SIDE_SURFACE != 0 {
        let args = [c.get(&k.ev_surface_from), c.get(&k.ev_surface_to)];
        let _ = c.emit_signal(&k.surface_changed, &args);
    }
    if side & SIDE_MODIFIERS != 0 {
        for (ids, signal) in [(&k.ev_added, &k.modifier_added), (&k.ev_removed, &k.modifier_removed)] {
            let ids = list(c, ids);
            for id in ids.iter().flat_map(|ids| ids.iter_shared()) {
                let _ = c.emit_signal(signal, &[id]);
            }
        }
    }
    if side & SIDE_SIMULATED != 0 && c.has_connections(&k.simulated) {
        let args = [c.get(&k.tick), c.get(&k.state)];
        let _ = c.emit_signal(&k.simulated, &args);
    }
}

/// The loops of one `GSFpsControllerBatch`. It holds nothing of a tick, so a hook may run another batch's.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimControllerBatch {
    k: Keys,
    base: Option<Gd<EngineScript>>,
    motor: Option<Gd<EngineScript>>,
}

impl GSSimControllerBatch {
    fn pass(&self, roster: Object3, mut batch: Object3, mut events: Object3, tick: i64) -> Option<Pass<'_>> {
        let k = &self.k;
        let controllers: Vec<Option<Object3>> = list(&roster, &k.controllers)?
            .iter_shared()
            .map(|c| c.try_to::<Option<Object3>>().ok().flatten())
            .collect();
        let n = controllers.len();
        let mut deltas = read::<PackedFloat64Array>(&roster, &k.deltas).to_vec();
        let mut rows = read::<PackedInt32Array>(&roster, &k.rows).to_vec();
        let mut plain = read::<PackedByteArray>(&roster, &k.plain).to_vec();
        deltas.resize(n, -1.0);
        rows.resize(n, ABSENT);
        plain.resize(n, 0);
        let slots = yes(&mut events, &k.slots_ready, &[]);
        let ends = slots && batch.call(&k.roster_flags, &[]).try_to().unwrap_or(-1i64) >= 0;
        let profile = self.motor.as_ref().is_some_and(|m| read::<bool>(m, &k.profile));
        Some(Pass {
            ticks: held(&roster, &k.ticks)?,
            native: batch.call(&k.native, &[]).try_to().ok(),
            base: self.base.clone(),
            hooked: read(&roster, &k.hooked),
            timed: read(&roster, &k.native_timers),
            n: Counts::default(),
            waiting: Vec::new(),
            flat: !profile,
            k,
            roster,
            batch,
            events,
            tick,
            controllers,
            deltas,
            rows,
            plain,
            slots,
            ends,
        })
    }
}

#[godot_api]
impl GSSimControllerBatch {
    /// [param base] is GSFpsController's own script, [param motor] GSFpsMotor's.
    #[func]
    fn setup(&mut self, base: Gd<EngineScript>, motor: Gd<EngineScript>) {
        crate::calls::hit("GSSimControllerBatch.setup");
        self.base = Some(base);
        self.motor = Some(motor);
    }

    /// `GSFpsControllerBatch.tick`: every row of [param roster], its delta asked of [param pre]. Answers the motor ticks.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn tick(
        &self,
        roster: Gd<Object>,
        batch: Gd<Object>,
        tick: i64,
        events: Gd<Object>,
        pre: Callable,
        live: Callable,
        post: Callable,
    ) -> i64 {
        crate::calls::hit("GSSimControllerBatch.tick");
        let Some(mut pass) = self.pass(roster, batch, events, tick) else {
            return 0;
        };
        pass.begin_asked(&pre);
        pass.ends = pass.slots && pass.roster_flags() >= 0;
        let motored = pass.finish(&live, &post);
        pass.count();
        motored
    }

    /// `GSFpsControllerBatch.tick_filled`: [method tick] with every row's delta filled beforehand.
    #[func]
    fn filled(
        &self,
        roster: Gd<Object>,
        batch: Gd<Object>,
        tick: i64,
        events: Gd<Object>,
        live: Callable,
        post: Callable,
    ) -> i64 {
        crate::calls::hit("GSSimControllerBatch.filled");
        let Some(mut pass) = self.pass(roster, batch, events, tick) else {
            return 0;
        };
        pass.begin_filled(true);
        let motored = pass.finish(&live, &post);
        pass.count();
        motored
    }

    /// `GSFpsControllerBatch.tick_one`: a lane's one controller, start to end. False when it does not tick.
    #[func]
    fn one(&self, roster: Gd<Object>, batch: Gd<Object>, tick: i64, events: Gd<Object>, delta: f64) -> bool {
        crate::calls::hit("GSSimControllerBatch.one");
        let Some(mut pass) = self.pass(roster, batch, events, tick) else {
            return false;
        };
        let took = pass.walk(delta);
        let ticked = match took {
            Some(took) if took & LANE_ENDED != 0 => true,
            _ => pass.rest(took.unwrap_or(0), took.is_none()),
        };
        pass.count();
        ticked
    }

    /// `GSFpsControllerBatch.tick_rest`: what is left of a lane's tick after [param took]. [param offer] off: the row was
    /// refused already.
    #[func]
    fn rest(
        &self,
        roster: Gd<Object>,
        batch: Gd<Object>,
        tick: i64,
        events: Gd<Object>,
        took: i64,
        offer: bool,
    ) -> bool {
        crate::calls::hit("GSSimControllerBatch.rest");
        let Some(mut pass) = self.pass(roster, batch, events, tick) else {
            return false;
        };
        let ticked = pass.rest(took, offer);
        pass.count();
        ticked
    }

    /// [method dispatch] for a table the caller derived and clears: a row's entity is an index into [param ids], and
    /// [param players] has each id's player, whose `controller` is told.
    #[func]
    fn dispatch_players(&self, mut events: Gd<Object>, ids: AnyArray, players: AnyDictionary) {
        crate::calls::hit("GSSimControllerBatch.dispatch_players");
        let k = &self.k;
        let players = crate::any_dict::read(players);
        emit_rows(k, &mut events, |entity| {
            let id = ids.get(usize::try_from(entity).ok()?)?;
            let player = players.get(&id)?.try_to::<Option<Gd<Object>>>().ok()??;
            if !player.is_instance_valid() {
                return None;
            }
            held(&player, &k.controller)
        });
    }

    /// Emits every event row of [param events] in order: its controller's motor events, then the signals its tick end held.
    /// [param controllers] by entity; one gone since has its events passed over. Answers the events derived.
    #[func]
    fn dispatch(&self, controllers: AnyArray, mut events: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimControllerBatch.dispatch");
        let k = &self.k;
        let derived = whole(&mut events, &k.derive, &[]);
        emit_rows(k, &mut events, |entity| {
            let c = controllers.get(usize::try_from(entity).ok()?)?;
            c.try_to::<Option<Gd<Object>>>().ok().flatten()
        });
        let _ = events.call(&k.clear, &[]);
        derived
    }
}
