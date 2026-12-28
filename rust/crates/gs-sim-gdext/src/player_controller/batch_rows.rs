//! `GSSimMotorRows`: the part of `GSFpsMotorBatch` between a row's start and its motor's own hooks, for the rows
//! `GSSimRosterTick` does not start or end itself: how far a run goes, the run, a row's answer written into its state and motor,
//! a stale row taken back and sent again, and the resident row a motor holds.
//!
//! The rows stay in the script batch, which a game and `GSSimRosterTick` read. Nothing here is borrowed while script runs.

use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::classes::Script;
use godot::prelude::*;

use crate::batch::GSSimMotorBatch;
use crate::roster_tick::{GROUND, MODE, Names, YAW, add, field, is, packed, put, vec3};
use crate::roster_tick_end::{
    COUNTS_FULL, COUNTS_TICK, OUT, OUT_BAD, OUT_COUNTED, OUT_EVENTS, OUT_REUSED, OUT_SETTLED,
    OUT_SURFACE, count,
};

type Obj = Gd<Object>;

/// `GSFpsMotor.BATCH_READY`, `BATCH_DONE`.
const READY: &str = "BATCH_READY";
const DONE: &str = "BATCH_DONE";
/// A row whose hull world hears from GameSpice Sim where its player came to rest.
const TOLD: i64 = 3;
/// `GSFpsMotorBatch._MOVED_LOOPS`.
const MOVED_LOOPS: i64 = 8;
/// Values of a whole row (`_IN`), its columns before the extra ones, and the clocks after them.
const ROW_IN: usize = 55;
const ROW_COLS: usize = 12;
const ROW_CLOCKS: usize = 39;
/// `GSFpsMotorBatch.COLS_EXTRA`.
const EXTRA: usize = 27;

crate::names::names!(Keys {
    _bodies,
    _tuns,
    _in,
    _cols,
    _loop,
    _native,
    _use_cols,
    _use_states,
    _use_finish,
    _stale_ok,
    _meta_len,
    _stride,
    _made,
    runs,
    retakes,
    stale,
    cols_runs,
    state_runs,
    finish_runs,
    pushes,
    unmarked,
    run,
    run_rows,
    run_cols,
    batch_moved_loop,
    batch_tun,
    batch_key,
    batch_sink,
    batch_sink_slot,
    batch_motor_state,
    batch_slot_release,
    batch_slot_name,
    batch_refill,
    batch_resume,
    batch_apply,
    batch_crouch_now,
    batch_rest_bits,
    _native_full_settle,
    _settle_surface,
});

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimMotorRows {
    k: Keys,
    #[init(val = Names::new())]
    n: Names,
    ready: i64,
    done: i64,
    clocks: usize,
    clock_count: usize,
}

/// Whether `f`'s feet and speed are still the ones row `r` was started with.
fn unmoved(
    f: &PackedFloat64Array,
    sent: &(PackedVector3Array, PackedVector3Array),
    r: usize,
) -> bool {
    f.len() >= 6
        && sent.0.get(r) == Some(vec3(f.as_slice(), 0))
        && sent.1.get(r) == Some(vec3(f.as_slice(), 3))
}

fn at(rows: &Variant, r: usize) -> Option<Obj> {
    rows.try_to::<AnyArray>().ok()?.get(r)?.try_to().ok()
}

#[godot_api]
impl GSSimMotorRows {
    /// `motor`: the script `GSFpsMotor`, for its stage numbers; `cols`: the state's column numbers.
    #[func]
    fn setup(&mut self, motor: Gd<Script>, cols: Gd<Script>) {
        crate::calls::hit("GSSimMotorRows.setup");
        let of = |s: &Gd<Script>, name: &str| -> i64 {
            s.clone()
                .get_script_constant_map()
                .get(&name.to_variant())
                .and_then(|v| v.try_to().ok())
                .unwrap_or(-1)
        };
        self.ready = of(&motor, READY);
        self.done = of(&motor, DONE);
        self.clocks = usize::try_from(of(&cols, "CLOCKS")).unwrap_or(0);
        self.clock_count = usize::try_from(of(&cols, "CLOCK_COUNT")).unwrap_or(0);
    }

    /// `_run`: ticks the rows from `row` on as far as one call may go.
    #[func]
    fn run(&self, mut batch: Obj, row: i64) {
        crate::calls::hit("GSSimMotorRows.run");
        self.run_from(&mut batch, row);
    }

    /// `answered`: whether `row`'s answer is in hand, running it when it waits unmoved.
    #[func]
    fn answered(&self, mut batch: Obj, row: i64) -> bool {
        crate::calls::hit("GSSimMotorRows.answered");
        let r = row.max(0) as usize;
        if self.stage(&batch, r) != self.ready {
            return false;
        }
        if !self.in_hand(&batch, row) {
            let Some(f) = self.columns(&batch, r) else {
                return false;
            };
            if !self.sent(&batch).is_some_and(|sent| unmoved(&f, &sent, r)) {
                return false;
            }
            self.run_from(&mut batch, row);
        }
        self.whole(&batch, &self.n._out_to) > row
    }

    /// `ready_to`: how far from `row` the answers are in hand and the hull world was told of them.
    #[func]
    fn ready_to(&self, batch: Obj, row: i64, limit: i64) -> i64 {
        crate::calls::hit("GSSimMotorRows.ready_to");
        if !self.flag(&batch, &self.k._use_states) || row < self.whole(&batch, &self.n._out_from) {
            return row;
        }
        let most = limit.min(self.whole(&batch, &self.n._out_to));
        let (Some(stage), Some(meta), Some(states), Some(sent)) = (
            field::<PackedByteArray>(&batch, &self.n._stage),
            field::<PackedInt64Array>(&batch, &self.n._meta),
            field::<AnyArray>(&batch, &self.n._states),
            self.sent(&batch),
        ) else {
            return row;
        };
        let wide = self.whole(&batch, &self.k._meta_len) as usize;
        let mut r = row;
        while r < most {
            let i = r as usize;
            if i64::from(stage.as_slice()[i]) != self.ready || meta.as_slice()[i * wide] != TOLD {
                break;
            }
            let f = states
                .at(i)
                .try_to::<Obj>()
                .ok()
                .and_then(|s| field(&s, &self.n._f));
            if !f.is_some_and(|f| unmoved(&f, &sent, i)) {
                break;
            }
            r += 1;
        }
        r
    }

    /// `finish`: ends `row`'s motor tick; whether the hull world holds where its player came to rest.
    #[func]
    fn finish(&self, mut batch: Obj, row: i64) -> bool {
        crate::calls::hit("GSSimMotorRows.finish");
        let (k, n) = (&self.k, &self.n);
        let r = row.max(0) as usize;
        let stage = self.stage(&batch, r);
        put(&mut batch, &n._applied_row, -1i64);
        if stage == self.done {
            return false;
        }
        let (Some(mut motor), Some(mut state)) =
            (at(&batch.get(&n._motors), r), at(&batch.get(&n._states), r))
        else {
            return false;
        };
        let command = field::<AnyArray>(&batch, &n._commands)
            .and_then(|c| c.get(r))
            .unwrap_or_default();
        let delta = field::<PackedFloat64Array>(&batch, &n._deltas)
            .and_then(|d| d.get(r))
            .unwrap_or(0.0);
        if stage == self.ready {
            let moved = !field::<PackedFloat64Array>(&state, &n._f)
                .zip(self.sent(&batch))
                .is_some_and(|(f, sent)| unmoved(&f, &sent, r));
            if moved {
                // Something moved the player between add and its turn: the row and the ones after it are redone from here.
                add(&mut batch, &k.stale, 1);
                self.back(&mut batch, row);
                self.send_again(&mut batch, r, &mut motor, &mut state, &command, delta);
            }
            if !self.in_hand(&batch, row) {
                self.run_from(&mut batch, row);
            }
            if row < self.whole(&batch, &n._out_to) {
                return self.apply_row(&mut batch, row, &mut motor, &mut state, &command);
            }
        }
        motor.call(
            &k.batch_resume,
            &[state.to_variant(), command, delta.to_variant()],
        );
        false
    }

    /// `_take_back`: rows `row` and later run again.
    #[func]
    fn take_back(&self, mut batch: Obj, row: i64) {
        crate::calls::hit("GSSimMotorRows.take_back");
        self.back(&mut batch, row);
    }

    /// `_push_before`: the resident row of `motor` holds `state` as its tick starts; its slot, or -1 when it has none.
    #[func]
    fn push_before(&self, mut batch: Obj, mut motor: Obj, mut state: Obj) -> i64 {
        crate::calls::hit("GSSimMotorRows.push_before");
        let n = &self.n;
        let slot = field::<i64>(&motor, &n.batch_slot).unwrap_or(-1);
        let Some(mut native) = self.native(&batch) else {
            return -1;
        };
        if slot < 0
            || !is(&motor.get(&n.batch_slot_owner), native.instance_id())
            || !is(&motor.get(&n.batch_slot_state), state.instance_id())
        {
            return -1;
        }
        if self.flag(&state, &n.batch_dirty) {
            let f: PackedFloat64Array = field(&state, &n._f).unwrap_or_default();
            native.bind_mut().push_before(slot, f.as_slice());
            put(&mut state, &n.batch_dirty, false);
            add(&mut batch, &self.k.pushes, 1);
            self.note_slot(&mut motor, &f);
        }
        slot
    }

    /// `_slot_for`: `motor`'s resident row, made or made again for another body or state, its tunables sent when they changed.
    #[func]
    fn slot_for(&self, mut batch: Obj, mut motor: Obj, mut state: Obj) -> i64 {
        crate::calls::hit("GSSimMotorRows.slot_for");
        let (k, n) = (&self.k, &self.n);
        let (Some(mut native), Some(tun)) =
            (self.native(&batch), field::<Obj>(&motor, &n.tunables))
        else {
            return -1;
        };
        let owner = native.instance_id();
        let revision = tun.get(&n.revision);
        let scale = motor.get(&n.max_speed_scale);
        let custom = self.flag(&motor, &n.batch_tun_custom);
        let mut slot = field::<i64>(&motor, &n.batch_slot).unwrap_or(-1);
        let body = motor.get(&n.batch_body);
        if slot < 0
            || !is(&motor.get(&n.batch_slot_owner), owner)
            || motor.get(&n.batch_slot_body) != body
            || !is(&motor.get(&n.batch_slot_state), state.instance_id())
        {
            motor.call(&k.batch_slot_release, &[]);
            let kept = motor.call(&k.batch_motor_state, &[]);
            let added = native.call("slot_add", &[body.clone(), kept, motor.get(&k.batch_tun)]);
            slot = added.try_to().unwrap_or(-1);
            put(&mut motor, &n.batch_slot, slot);
            motor.set(&n.batch_slot_owner, &native.to_variant());
            motor.set(&n.batch_slot_body, &body);
            motor.set(&n.batch_slot_state, &state.to_variant());
            if self.flag(&batch, &k._stale_ok) {
                state.set(&k.batch_sink, &native.to_variant());
                put(&mut state, &k.batch_sink_slot, slot);
            }
            if field::<i64>(&motor, &k.batch_key).unwrap_or(-1) >= 0 {
                motor.call(&k.batch_slot_name, &[]);
            }
            self.mark(&mut state);
            add(&mut batch, &k._made, 1);
        } else if !is(&motor.get(&n.batch_slot_tun_for), tun.instance_id())
            || motor.get(&n.batch_slot_tun_rev) != revision
            || motor.get(&n.batch_slot_tun_scale) != scale
            // A custom mode's tail (its pitch and volumes) is sent each tick, and the walker's tunables after it.
            || custom
            || self.flag(&motor, &n.batch_slot_tun_custom)
        {
            native.call("slot_tun", &[slot.to_variant(), motor.get(&k.batch_tun)]);
        } else if !self.flag(&state, &n.batch_dirty) {
            let f: PackedFloat64Array = field(&state, &n._f).unwrap_or_default();
            if f.len() >= 6
                && (field(&motor, &n.batch_slot_position) != Some(vec3(f.as_slice(), 0))
                    || field(&motor, &n.batch_slot_velocity) != Some(vec3(f.as_slice(), 3)))
            {
                add(&mut batch, &k.unmarked, 1);
                godot_error!(
                    "GSFpsMotorBatch: a state's columns changed without GSFpsState.batch_dirty; sent again"
                );
                self.mark(&mut state);
            }
        }
        motor.set(&n.batch_slot_tun_for, &tun.to_variant());
        motor.set(&n.batch_slot_tun_rev, &revision);
        motor.set(&n.batch_slot_tun_scale, &scale);
        put(&mut motor, &n.batch_slot_tun_custom, custom);
        slot
    }
}

impl GSSimMotorRows {
    fn flag(&self, of: &Obj, name: &StringName) -> bool {
        field(of, name).unwrap_or(false)
    }

    fn whole(&self, of: &Obj, name: &StringName) -> i64 {
        field(of, name).unwrap_or(0)
    }

    fn native(&self, batch: &Obj) -> Option<Gd<GSSimMotorBatch>> {
        field(batch, &self.k._native)
    }

    /// Row `r`'s stage; a row the batch does not have is done.
    fn stage(&self, batch: &Obj, r: usize) -> i64 {
        field::<PackedByteArray>(batch, &self.n._stage)
            .and_then(|s| s.get(r))
            .map_or(self.done, i64::from)
    }

    fn sent(&self, batch: &Obj) -> Option<(PackedVector3Array, PackedVector3Array)> {
        Some((
            field(batch, &self.n._sent_position)?,
            field(batch, &self.n._sent_velocity)?,
        ))
    }

    fn columns(&self, batch: &Obj, r: usize) -> Option<PackedFloat64Array> {
        field(&at(&batch.get(&self.n._states), r)?, &self.n._f)
    }

    fn in_hand(&self, batch: &Obj, row: i64) -> bool {
        row < self.whole(batch, &self.n._out_to) && row >= self.whole(batch, &self.n._out_from)
    }

    /// Marks a state the script changed; its setter-side call also tells the resident row.
    fn mark(&self, state: &mut Obj) {
        if !self.flag(state, &self.n.batch_dirty) {
            state.call(&self.n.mark_dirty, &[]);
        }
    }

    fn note_slot(&self, motor: &mut Obj, f: &PackedFloat64Array) {
        if f.len() >= 6 {
            put(motor, &self.n.batch_slot_position, vec3(f.as_slice(), 0));
            put(motor, &self.n.batch_slot_velocity, vec3(f.as_slice(), 3));
        }
    }

    fn back(&self, batch: &mut Obj, row: i64) {
        let from = self.whole(batch, &self.n._out_from);
        let to = self.whole(batch, &self.n._out_to);
        if row >= to || to <= from {
            return;
        }
        add(batch, &self.k.retakes, 1);
        if let Some(mut native) = self.native(batch) {
            native.bind_mut().rollback(row);
        }
        put(batch, &self.n._out_to, row.max(from));
    }

    fn run_from(&self, batch: &mut Obj, row: i64) {
        let (k, n) = (&self.k, &self.n);
        let (Some(mut native), Some(stage), Some(meta), Some(motors)) = (
            self.native(batch),
            field::<PackedByteArray>(batch, &n._stage),
            field::<PackedInt64Array>(batch, &n._meta),
            field::<AnyArray>(batch, &n._motors),
        ) else {
            return;
        };
        let count = self.whole(batch, &n._count);
        let wide = self.whole(batch, &k._meta_len).max(1) as usize;
        let now = self.whole(batch, &k._loop);
        // The loop's first run takes every row it can (a game reads the answers ahead). After a take-back a run ends at the
        // next player whose game keeps moving it (one riding a push volume): the rows after it would only be taken back again.
        let again = self.whole(batch, &n._out_to) > 0;
        let mut to = row;
        while to < count && i64::from(stage.as_slice()[to as usize]) == self.ready {
            let r = to as usize;
            to += 1;
            // A body outside the hull world does not tell it where it came to rest: the game does, before the next row.
            if meta.as_slice()[r * wide] != TOLD {
                break;
            }
            if again {
                let last = motors
                    .at(r)
                    .try_to::<Obj>()
                    .ok()
                    .and_then(|m| field::<i64>(&m, &k.batch_moved_loop))
                    .unwrap_or(0);
                if now - last <= MOVED_LOOPS {
                    break;
                }
            }
        }
        let ends = [row.to_variant(), to.to_variant()];
        let out: PackedFloat64Array = if self.flag(batch, &k._use_states) {
            let slots: PackedInt64Array = field(batch, &n._slots).unwrap_or_default();
            let extra: PackedFloat64Array = field(batch, &n._extra).unwrap_or_default();
            self.push_changed(batch, &mut native, &slots, row, to);
            add(batch, &k.cols_runs, 1);
            add(batch, &k.state_runs, 1);
            let mut into: Option<VarArray> = None;
            if self.flag(batch, &k._use_finish) {
                add(batch, &k.finish_runs, 1);
                into = field(batch, &n._cols_new);
            }
            native.bind_mut().slots_run(
                slots.as_slice(),
                meta.as_slice(),
                extra.as_slice(),
                into.as_mut(),
                row,
                to,
            )
        } else {
            let [from, end] = ends;
            let (bodies, tuns) = (batch.get(&k._bodies), batch.get(&k._tuns));
            let meta = meta.to_variant();
            let said = if self.flag(batch, &k._use_cols) {
                add(batch, &k.cols_runs, 1);
                let (cols, extra, new) = (
                    batch.get(&k._cols),
                    batch.get(&n._extra),
                    batch.get(&n._cols_new),
                );
                native.call(
                    &k.run_cols,
                    &[bodies, tuns, meta, cols, extra, new, from, end],
                )
            } else {
                let name = if wide > 3 { &k.run_rows } else { &k.run };
                native.call(name, &[bodies, tuns, meta, batch.get(&k._in), from, end])
            };
            said.try_to().unwrap_or_default()
        };
        let stride = self.whole(batch, &k._stride).max(1);
        let ran = out.len() as i64 / stride;
        put(batch, &n._out, out);
        put(batch, &n._out_from, row);
        put(batch, &n._out_to, row + ran);
        add(batch, &n.rows, ran);
        add(batch, &k.runs, 1);
    }

    /// Sends the states of rows `row` to `to` that script changed to their resident rows.
    fn push_changed(
        &self,
        batch: &mut Obj,
        native: &mut Gd<GSSimMotorBatch>,
        slots: &PackedInt64Array,
        row: i64,
        to: i64,
    ) {
        let Some(states) = field::<AnyArray>(batch, &self.n._states) else {
            return;
        };
        let mut sent = 0;
        for r in row..to {
            let slot = slots.get(r as usize).unwrap_or(-1);
            let Ok(mut state) = states.at(r as usize).try_to::<Obj>() else {
                continue;
            };
            if slot < 0 || !self.flag(&state, &self.n.batch_dirty) {
                continue;
            }
            let f: PackedFloat64Array = field(&state, &self.n._f).unwrap_or_default();
            native.bind_mut().rewrite(slot, f.as_slice());
            put(&mut state, &self.n.batch_dirty, false);
            sent += 1;
        }
        if sent > 0 {
            add(batch, &self.k.pushes, sent);
        }
    }

    /// `_refill_cols` and the clocks: a row whose player was moved since its start, filled from the state again.
    fn send_again(
        &self,
        batch: &mut Obj,
        r: usize,
        motor: &mut Obj,
        state: &mut Obj,
        command: &Variant,
        delta: f64,
    ) {
        let (k, n) = (&self.k, &self.n);
        let said = [state.to_variant(), command.clone(), delta.to_variant()];
        if self.flag(batch, &k._use_cols) {
            // The refill reads the state, so a crouch left to the batch is run first.
            motor.call(&k.batch_crouch_now, &said);
            let states = self.flag(batch, &k._use_states);
            let cols: PackedFloat64Array = if states {
                field(state, &n._f)
            } else {
                field::<AnyArray>(batch, &k._cols).and_then(|c| c.get(r)?.try_to().ok())
            }
            .unwrap_or_default();
            let mut extra: PackedFloat64Array = field(batch, &n._extra).unwrap_or_default();
            let e = r * EXTRA;
            let mut whole = [0.0; ROW_IN];
            whole[..ROW_COLS].copy_from_slice(&cols.as_slice()[..ROW_COLS]);
            whole[ROW_COLS..ROW_CLOCKS].copy_from_slice(&extra.as_slice()[e..e + EXTRA]);
            for i in 0..self.clock_count.min(ROW_IN - ROW_CLOCKS) {
                whole[ROW_CLOCKS + i] = cols.as_slice()[self.clocks + i];
            }
            // The motor writes into the array this variant holds.
            let filled = packed(&whole).to_variant();
            let [state_v, command_v, delta_v] = said;
            motor.call(
                &k.batch_refill,
                &[
                    state_v.clone(),
                    command_v,
                    delta_v,
                    filled.clone(),
                    0i64.to_variant(),
                ],
            );
            let filled: PackedFloat64Array = filled.try_to().unwrap_or_default();
            let into = &mut extra.as_mut_slice()[e..e + EXTRA];
            into.copy_from_slice(&filled.as_slice()[ROW_COLS..ROW_CLOCKS]);
            if self.flag(motor, &n.batch_states) {
                let bits = motor.call(&k.batch_rest_bits, &[state_v]);
                into[1] = bits.try_to::<i64>().unwrap_or(0) as f64;
            }
            put(batch, &n._extra, extra);
            if states {
                self.mark(state);
            } else if let Some(mut kept) = field::<VarArray>(batch, &k._cols) {
                kept.set(r, &state.get(&n._f));
            }
        } else {
            let [state_v, command_v, delta_v] = said;
            let input = batch.get(&k._in);
            motor.call(
                &k.batch_refill,
                &[
                    state_v,
                    command_v,
                    delta_v,
                    input.clone(),
                    (r as i64).to_variant(),
                ],
            );
            batch.set(&k._in, &input);
        }
        let wide = self.whole(batch, &k._meta_len) as usize;
        if wide > 3
            && let Some(mut meta) = field::<PackedInt64Array>(batch, &n._meta)
        {
            meta.as_mut_slice()[r * wide + 3] = self.whole(motor, &n.batch_clocks);
            put(batch, &n._meta, meta);
        }
    }

    /// Writes `row`'s answer into its state and motor; whether the hull world was told of it.
    fn apply_row(
        &self,
        batch: &mut Obj,
        row: i64,
        motor: &mut Obj,
        state: &mut Obj,
        command: &Variant,
    ) -> bool {
        let (k, n) = (&self.k, &self.n);
        let r = row as usize;
        let stride = self.whole(batch, &k._stride);
        let o = (row - self.whole(batch, &n._out_from)) * stride;
        put(batch, &n._applied_row, row);
        put(batch, &n._applied_at, o);
        let out: PackedFloat64Array = field(batch, &n._out).unwrap_or_default();
        let states = self.flag(batch, &k._use_states);
        if states {
            // The resident row holds the answered columns now; a write after this marks the state again.
            put(state, &n.batch_dirty, false);
        }
        let at = o as usize;
        if self.flag(batch, &k._use_cols) {
            let cols = if states && !self.flag(batch, &k._use_finish) {
                packed(&out.as_slice()[at + OUT..at + stride as usize]).to_variant()
            } else {
                field::<AnyArray>(batch, &n._cols_new)
                    .and_then(|c| c.get(r))
                    .unwrap_or_default()
            };
            self.apply(motor, state, &cols, &out.as_slice()[at..at + OUT]);
        } else {
            let args = [
                state.to_variant(),
                command.clone(),
                out.to_variant(),
                o.to_variant(),
            ];
            motor.call(&k.batch_apply, &args);
        }
        if states {
            let f: PackedFloat64Array = field(state, &n._f).unwrap_or_default();
            self.note_slot(motor, &f);
        } else {
            // Not through the setters, and no resident row took it: one kept from native_state on is stale now.
            self.mark(state);
        }
        let wide = self.whole(batch, &k._meta_len).max(1) as usize;
        field::<PackedInt64Array>(batch, &n._meta).and_then(|m| m.get(r * wide)) == Some(TOLD)
    }

    /// `batch_apply_cols`: the row's new columns `cols` and its answer `out` in the state and the motor.
    fn apply(&self, m: &mut Obj, s: &mut Obj, cols: &Variant, out: &[f64]) {
        let (k, n) = (&self.k, &self.n);
        let new: PackedFloat64Array = cols.try_to().unwrap_or_default();
        let Some(mut body) = field::<Obj>(m, &n.body) else {
            return;
        };
        put(m, &n.batch_clocks, 0i64);
        put(m, &n._crouch_pending, false);
        body.call(
            &n.native_batch_done,
            &[20, 21, 22].map(|i: usize| (out[i] as i64).to_variant()),
        );
        // The batch took the columns at add; the yaw is the one column the answer does not write, so the state's stays.
        let own: PackedFloat64Array = field(s, &n._f).unwrap_or_default();
        let yaw = own.get(YAW).unwrap_or(0.0);
        if new.get(YAW) == Some(yaw) {
            s.set(&n._f, cols);
        } else {
            let mut turned = packed(new.as_slice());
            turned.as_mut_slice()[YAW] = yaw;
            put(s, &n._f, turned);
        }
        put(m, &n._rest_valid, false);
        let flags = out[12] as i64;
        if flags & OUT_SURFACE != 0 {
            put(s, &n.surface, StringName::default());
        }
        put(m, &n.view_turn, out[39]);
        if self.flag(m, &n.batch_states) {
            if flags & OUT_EVENTS != 0 {
                put(m, &n.batch_events, flags);
            }
            if flags & OUT_COUNTED != 0 {
                self.counters(m, out);
            }
            if flags & OUT_REUSED != 0 {
                add(m, &n.reused_ground_ticks, 1);
            }
            if flags & OUT_BAD != 0 {
                godot_warn!("[gs_player_controller] velocity became non-finite; reset to zero");
            }
            if flags & OUT_SETTLED != 0 {
                self.settled(m, s, new.as_slice());
            }
        } else {
            self.counters(m, out);
            m.call(
                &k._native_full_settle,
                &[s.to_variant(), flags.to_variant()],
            );
        }
        if !m.get(&n.surfaces).is_nil() {
            // The game's resolver names the ground.
            m.call(&k._settle_surface, &[s.to_variant()]);
        }
        if self.flag(m, &n._body_waits) {
            put(m, &n._body_waits, false);
        } else {
            body.call(&n.end_tick, &[]);
        }
    }

    fn counters(&self, m: &mut Obj, out: &[f64]) {
        count(m, &self.n.tick_counts(), &out[COUNTS_TICK..]);
        count(m, &self.n.full_counts(), &out[COUNTS_FULL..]);
    }

    /// The rest stamp of a settled ground check, which the motor's native state holds.
    fn settled(&self, m: &mut Obj, s: &Obj, cols: &[f64]) {
        let n = &self.n;
        add(m, &n.settled_ground_ticks, 1);
        let rest = cols[MODE] as i64 == GROUND && self.flag(m, &n.reuse_settled_ground);
        put(m, &n._rest_valid, rest);
        put(m, &n._rest_native, true);
        put(m, &n._rest_in_script, false);
        let surface = s.get(&n.surface);
        m.set(&n._rest_surface, &surface);
        let id = ((cols[11] as i64) << 32) | cols[10] as i64;
        let ground = if id == 0 {
            Variant::nil()
        } else {
            m.call(&n._ground_node, &[id.to_variant()])
        };
        m.set(&n._rest_ground_node, &ground);
        if let Ok(Some(node)) = ground.try_to::<Option<Gd<Node3D>>>() {
            put(m, &n._rest_ground_xform, node.get_global_transform());
        }
    }
}
