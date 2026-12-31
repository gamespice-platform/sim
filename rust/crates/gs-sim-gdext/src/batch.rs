//! `GSSimMotorBatch`: a run of players' whole motor ticks in one call, so a server's players'
//! loop crosses into native code once per run instead of once per player.
//!
//! Each row is `GSSimFpsBody.motor_tick` to the bit, in roster order: a body in hulls mode 3
//! gathers from the hull world as the single call does, and once it has ticked the world holds
//! its new feet, as the game's `moved` after that player's tick would. The old feet are kept so
//! the caller can take rows back when a player ends its tick somewhere else.
//!
//! Since gs-player-controller 49 the players' columns stay here between ticks
//! ([`GSSimMotorBatch::slot_add`], `gs_sim_motor::slots`): the script writes a player's state only
//! when it changed it ([`GSSimMotorBatch::slot_push`]) and reads back one packed array per run.

use crate::hulls::GSSimHullWorld;
use crate::motor::{FULL_TUN_LEN, GSSimFpsBody, TICK_IN_LEN, TICK_OUT_LEN, TICK_TUN_LEN};
use crate::motor_state::GSSimMotorState;
use godot::prelude::*;
use gs_sim_motor::Vec3 as V3;
use gs_sim_motor::answers::Answers;
use gs_sim_motor::cols;
use gs_sim_motor::crouch;
use gs_sim_motor::places::Places;
use gs_sim_motor::slots::{Row, Slots};
use gs_sim_motor::state::{self as mstate, Rest};

const _: () = assert!(TICK_IN_LEN == cols::ROW_IN && TICK_OUT_LEN == cols::ROW_OUT);
const _: () = assert!(TICK_TUN_LEN + FULL_TUN_LEN == crouch::TUN_AT);

/// Per row in [`GSSimMotorBatch::run`]'s `meta`: hulls mode (0 or 3), collision mask, pass-out
/// mask; [`GSSimMotorBatch::run_rows`] adds the row's timers flags (`tick_into`'s `timers`).
const META_LEN: usize = 3;
const ROWS_META_LEN: usize = 4;
/// Values per ticked row in [`GSSimMotorBatch::run_slots`]'s answer: the tick's answer, then the
/// row's new columns.
const SLOT_STRIDE: usize = cols::ROW_OUT + crouch::COLS_LEN;

/// A row's body and tunables, as a run ticks it.
type Src = (Gd<GSSimFpsBody>, PackedFloat64Array);
/// Per state row: the columns and height its crouch left, when it changed any.
type Crouched = Option<(Vec<f64>, f64)>;

/// A resident row's tick as the event rows read it (gs-player-controller 55): its columns as the
/// player's tick started (as the loop began, or as [`GSSimMotorBatch::slot_push_before`] wrote
/// them), and its new columns and the motor's answer from its last run. Each half counts only in
/// the loop ([`GSSimMotorBatch::begin`]) whose stamp it holds.
#[derive(Default)]
pub(crate) struct SlotTick {
    pub(crate) before_at: u64,
    pub(crate) before: Vec<f64>,
    pub(crate) after_at: u64,
    pub(crate) new: Vec<f64>,
    out: Vec<f64>,
    /// The script's state moved on from the columns ([`GSSimMotorBatch::slot_stale`]).
    pub(crate) stale: bool,
}

/// A resident player's native side beside its columns.
pub(crate) struct SlotData {
    pub(crate) body: Gd<GSSimFpsBody>,
    pub(crate) tun: PackedFloat64Array,
    state: Gd<GSSimMotorState>,
    pub(crate) tick: SlotTick,
    /// The player's row in the resident state table ([`GSSimMotorBatch::slot_key`]), or -1.
    key: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMotorBatch {
    /// Row, world, slot and the feet the world held before the row ran.
    moved: Vec<(usize, Gd<GSSimHullWorld>, i64, V3)>,
    out: Vec<f64>,
    /// [`Self::run_cols`]'s input rows, kept between calls.
    cols_in: Vec<f64>,
    /// [`Self::run_slots`]'s extra values with its `ROW_FILL` rows' heights filled, kept between
    /// calls.
    extra_in: Vec<f64>,
    /// Row, state and the rest stamp it held before [`Self::run_states`] ticked the row.
    rests: Vec<(usize, Gd<GSSimMotorState>, Rest)>,
    /// The players' resident rows ([`Self::slot_add`]).
    pub(crate) slots: Slots<SlotData>,
    /// Motor slot per state table row ([`Self::slot_key`]), -1 for none.
    by_key: Vec<i64>,
    /// Players' loops begun ([`Self::begin`]); stamps a [`SlotTick`].
    pub(crate) tick: u64,
    /// The map's volumes ([`Self::set_places`]).
    pub(crate) places: Places,
    /// What the loop's rows answered: a row taken back whose question did not change is not
    /// ticked again.
    answers: Answers,
    rows: i64,
    runs: i64,
}

impl GSSimMotorBatch {
    /// Slot `slot`'s resident columns (empty until the script first writes them), for the server
    /// tick's player table.
    pub(crate) fn resident_cols(&self, slot: i64) -> Option<&[f64]> {
        let row = self.slots.get(usize::try_from(slot).ok()?)?;
        row.synced().then_some(&row.cols[..])
    }

    /// Whether slot `slot`'s columns are what the script's state holds: written once, and no change said since.
    pub(crate) fn is_current(&self, slot: i64) -> bool {
        usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.get(s))
            .is_some_and(|r| r.synced() && !r.data.tick.stale)
    }

    /// The motor slot of state table row `key` ([`Self::slot_key`]), or -1.
    pub(crate) fn keyed_slot(&self, key: usize) -> i64 {
        self.by_key.get(key).copied().unwrap_or(-1)
    }

    /// [`Self::slot_push`], for another kernel's write that leaves the script's state the same.
    pub(crate) fn rewrite(&mut self, slot: i64, cols: &[f64]) -> bool {
        let tick = self.tick;
        if cols.len() != crouch::COLS_LEN {
            return false;
        }
        let Some(r) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.get_mut(s))
        else {
            return false;
        };
        // A write in the loop changes the columns after the player's tick started: those stay its before.
        keep_before(r, tick);
        r.data.tick.stale = false;
        r.cols.clear();
        r.cols.extend_from_slice(cols);
        true
    }

    /// [`Self::slot_push_before`]: writes `slot`'s columns as its player's tick starts.
    pub(crate) fn push_before(&mut self, slot: i64, cols: &[f64]) -> bool {
        let tick = self.tick;
        if cols.len() != crouch::COLS_LEN {
            return false;
        }
        let Some(r) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.get_mut(s))
        else {
            return false;
        };
        r.cols.clear();
        r.cols.extend_from_slice(cols);
        let t = &mut r.data.tick;
        t.before.clear();
        t.before.extend_from_slice(cols);
        t.before_at = tick;
        t.stale = false;
        true
    }

    /// Row `key` no longer has motor slot `slot` (it keeps a later one).
    fn unkey(&mut self, key: i64, slot: i64) {
        if let Some(s) = usize::try_from(key)
            .ok()
            .and_then(|k| self.by_key.get_mut(k))
            && *s == slot
        {
            *s = -1;
        }
    }

    /// Slot `slot`'s tick in this loop, for the server tick's event rows: its columns before
    /// (as its first run found them), its new columns and the motor's answer (its last run).
    /// `None` unless the row ran in this loop.
    pub(crate) fn slot_tick(&self, slot: i64) -> Option<(&[f64], &[f64], &[f64])> {
        let t = &self.slots.get(usize::try_from(slot).ok()?)?.data.tick;
        (t.before_at == self.tick && t.after_at == self.tick && !t.before.is_empty()).then_some((
            &t.before[..],
            &t.new[..],
            &t.out[..],
        ))
    }
}

#[godot_api]
impl GSSimMotorBatch {
    /// Starts a players' loop: forgets the feet kept for [`Self::rollback`].
    #[func]
    pub(crate) fn begin(&mut self) {
        crate::calls::hit("GSSimMotorBatch.begin");
        self.moved.clear();
        self.rests.clear();
        self.slots.begin();
        self.answers.begin();
        self.tick += 1;
    }

    /// Ticks rows `from` to `to` (exclusive) in order: `bodies` the `GSSimFpsBody` per row,
    /// `tuns` its tunables, `meta` three values per row, `input` `motor_tick`'s state per row.
    /// Answers `motor_tick`'s values per row ticked; shorter than asked when a row has no native
    /// answer (the rows before it stand, that row and the ones after are the caller's).
    #[func]
    fn run(
        &mut self,
        bodies: VarArray,
        tuns: VarArray,
        meta: PackedInt64Array,
        input: PackedFloat64Array,
        from: i64,
        to: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMotorBatch.run");
        let src = var_src(&bodies, &tuns, from, to);
        self.ticks(&src, meta.as_slice(), META_LEN, input.as_slice(), from);
        PackedFloat64Array::from(&self.out[..])
    }

    /// [`Self::run`] with four values per row in `meta`, the fourth `tick_into`'s `timers`: a row
    /// may leave its clocks and cooldowns to this call; gs-player-controller 31 and later call it.
    #[func]
    fn run_rows(
        &mut self,
        bodies: VarArray,
        tuns: VarArray,
        meta: PackedInt64Array,
        input: PackedFloat64Array,
        from: i64,
        to: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMotorBatch.run_rows");
        let src = var_src(&bodies, &tuns, from, to);
        self.ticks(&src, meta.as_slice(), ROWS_META_LEN, input.as_slice(), from);
        PackedFloat64Array::from(&self.out[..])
    }

    /// [`Self::run_rows`] over gs-player-controller 36's packed states: `cols` holds each row's
    /// `GSFpsState` columns (a `PackedFloat64Array`, `GSFpsStateColumns` layout), `extra` 27
    /// values per row (the row's 12..38: height, rest ok, rest position, delta, buttons,
    /// previous buttons, move, yaw, the effect and tunable values). Answers the same 45 values
    /// per row ticked, and puts each ticked row's new columns at its index in `into`, written as
    /// the script's apply writes the state; `cols` stays as it was, so rows taken back run again
    /// from it. A row past the end of `cols`, `extra` or `into` ends the run.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn run_cols(
        &mut self,
        bodies: VarArray,
        tuns: VarArray,
        meta: PackedInt64Array,
        cols: VarArray,
        extra: PackedFloat64Array,
        into: VarArray,
        from: i64,
        to: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMotorBatch.run_cols");
        self.cols_run(&bodies, &tuns, &meta, &cols, &extra, into, None, from, to);
        PackedFloat64Array::from(&self.out[..])
    }

    /// [`Self::run_cols`] with each row's `GSSimMotorState` in `states` (gs-player-controller 38):
    /// the row's rest ok and rest position come from its state's rest stamp, `extra[13]` holding
    /// only the script's part (`gs_sim_motor::state::ROW_SCRIPT_OK`, `ROW_REUSE`), and a ticked
    /// row stamps its state's rest where the end check settled (else drops it); a row taken back
    /// gets its stamp back. An answer whose counters are not all zero has flag 32. A row with bit 4
    /// in `extra[13]` (`ROW_CONSTS`, gs-player-controller 40) takes its values 23..38 from its
    /// state's kept ones (`GSSimMotorState.set_consts`). A row with bit 8 (`ROW_EVENTS`,
    /// gs-player-controller 42) gets flag 64 and a bit per change its tick made
    /// (`gs_sim_motor::state::events`: 128 mode, 256 height, 512 slide, 1024 wall run). A row
    /// with bit 16 (`ROW_CROUCH`, gs-player-controller 43) has its crouch run here before its tick
    /// (`gs_sim_motor::crouch::row`), its columns 30 and 31 the crouch fraction and held flag, its
    /// tun the crouch's six values at 75; events compare with the columns before the crouch. A row
    /// without a state, or a crouching one without those, ends the run.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn run_states(
        &mut self,
        bodies: VarArray,
        tuns: VarArray,
        meta: PackedInt64Array,
        cols: VarArray,
        extra: PackedFloat64Array,
        into: VarArray,
        states: VarArray,
        from: i64,
        to: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMotorBatch.run_states");
        self.cols_run(
            &bodies,
            &tuns,
            &meta,
            &cols,
            &extra,
            into,
            Some(&states),
            from,
            to,
        );
        PackedFloat64Array::from(&self.out[..])
    }

    /// Keeps a player's row here across ticks (gs-player-controller 49): its body, tunables
    /// (`run_rows`' tun) and motor state. Answers its slot; the row ticks once the script wrote its
    /// columns ([`Self::slot_push`]). A removed slot is given to a later player.
    #[func]
    pub(crate) fn slot_add(
        &mut self,
        body: Gd<GSSimFpsBody>,
        state: Gd<GSSimMotorState>,
        tun: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimMotorBatch.slot_add");
        self.slots.add(SlotData {
            body,
            tun,
            state,
            tick: SlotTick::default(),
            key: -1,
        }) as i64
    }

    /// Names the player at `slot` by its row in the resident state table (`GSSimPlayerState`'s
    /// slot; -1 for none), so the table finds this motor row by itself. The name goes when the slot
    /// is removed. False when there is no such row.
    #[func]
    pub(crate) fn slot_key(&mut self, slot: i64, key: i64) -> bool {
        crate::calls::hit("GSSimMotorBatch.slot_key");
        let Some(row) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.get_mut(s))
        else {
            return false;
        };
        let old = std::mem::replace(&mut row.data.key, key);
        self.unkey(old, slot);
        if let Ok(k) = usize::try_from(key) {
            if self.by_key.len() <= k {
                self.by_key.resize(k + 1, -1);
            }
            self.by_key[k] = slot;
        }
        true
    }

    /// Drops a player's row; false when there was none.
    #[func]
    pub(crate) fn slot_remove(&mut self, slot: i64) -> bool {
        crate::calls::hit("GSSimMotorBatch.slot_remove");
        let Some(data) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.remove(s))
        else {
            return false;
        };
        self.unkey(data.key, slot);
        true
    }

    /// Writes a player's columns (its whole `GSFpsState` columns, gs-player-controller 43's 32
    /// values): the script's write when something other than the motor changed the state (a
    /// teleport, a spawn, an outside velocity). False when there is no such row or `cols` is not
    /// 32 values long.
    #[func]
    pub(crate) fn slot_push(&mut self, slot: i64, cols: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimMotorBatch.slot_push");
        self.rewrite(slot, cols.as_slice())
    }

    /// Says that the script's state changed since its columns were last written or answered (gs-player-controller 72);
    /// the next write or run of the row ends it. False when there is no such row.
    #[func]
    pub(crate) fn slot_stale(&mut self, slot: i64) -> bool {
        crate::calls::hit("GSSimMotorBatch.slot_stale");
        let row = usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.get_mut(s));
        let known = row.is_some();
        if let Some(r) = row {
            r.data.tick.stale = true;
        }
        known
    }

    /// [`Self::slot_push`] at the player's tick start (gs-player-controller 55): these columns are
    /// also its before for the server tick's event rows (`GSSimServerTick.derive_slots`).
    #[func]
    fn slot_push_before(&mut self, slot: i64, cols: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimMotorBatch.slot_push_before");
        self.push_before(slot, cols.as_slice())
    }

    /// Sets a player's tunables (when its motor's changed); false when there is no such row.
    #[func]
    pub(crate) fn slot_tun(&mut self, slot: i64, tun: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimMotorBatch.slot_tun");
        let Some(row) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.get_mut(s))
        else {
            return false;
        };
        row.data.tun = tun;
        true
    }

    /// A player's columns as held here (empty before the first [`Self::slot_push`]).
    #[func]
    fn slot_cols(&self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimMotorBatch.slot_cols");
        usize::try_from(slot)
            .ok()
            .and_then(|s| self.slots.get(s))
            .map(|r| PackedFloat64Array::from(&r.cols[..]))
            .unwrap_or_default()
    }

    /// Players' rows held.
    #[func]
    fn slot_count(&self) -> i64 {
        crate::calls::hit("GSSimMotorBatch.slot_count");
        self.slots.len() as i64
    }

    /// Values per ticked row in [`Self::run_slots`]'s answer.
    #[func]
    fn slot_stride(&self) -> i64 {
        crate::calls::hit("GSSimMotorBatch.slot_stride");
        SLOT_STRIDE as i64
    }

    /// [`Self::run_states`] over the resident rows: `slots` the slot per row, `meta` four values
    /// per row, `extra` 27 per row. The rows' columns, bodies, tunables and motor states are the
    /// slots'; each ticked row's new columns stay in its slot (taken back with the row by
    /// [`Self::rollback`]). Answers [`Self::slot_stride`] values per row ticked: the tick's 45
    /// values (flags as `run_states` gives them), then the row's 32 new columns, for the
    /// script's state. A row whose slot is gone or has no columns ends the run.
    #[func]
    fn run_slots(
        &mut self,
        slots: PackedInt64Array,
        meta: PackedInt64Array,
        extra: PackedFloat64Array,
        from: i64,
        to: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMotorBatch.run_slots");
        self.slots_run(
            slots.as_slice(),
            meta.as_slice(),
            extra.as_slice(),
            None,
            from,
            to,
        )
    }

    /// [`Self::run_slots`] answering only the tick's 45 values per row ticked, each row's new
    /// columns set at its index in `into` as a packed array of their own (gs-player-controller
    /// 63), so the script takes a row's state columns without cutting them out of the answer.
    #[func]
    fn run_slots_into(
        &mut self,
        slots: PackedInt64Array,
        meta: PackedInt64Array,
        extra: PackedFloat64Array,
        mut into: VarArray,
        from: i64,
        to: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMotorBatch.run_slots_into");
        self.slots_run(
            slots.as_slice(),
            meta.as_slice(),
            extra.as_slice(),
            Some(&mut into),
            from,
            to,
        )
    }

    /// Takes rows `from` and later back: the hull world holds again the feet it held before
    /// each of them ran. The caller ticks them again or by itself.

    #[func]
    pub(crate) fn rollback(&mut self, from: i64) {
        crate::calls::hit("GSSimMotorBatch.rollback");
        while let Some((row, _, _, _)) = self.moved.last() {
            if (*row as i64) < from {
                break;
            }
            if let Some((_, mut world, slot, old)) = self.moved.pop() {
                world.bind_mut().set_feet(slot, old);
            }
        }
        while let Some((row, _, _)) = self.rests.last() {
            if (*row as i64) < from {
                break;
            }
            if let Some((_, mut state, old)) = self.rests.pop() {
                state.bind_mut().rest = old;
            }
        }
        self.slots.rollback(usize::try_from(from).unwrap_or(0));
    }

    /// Whether [`Self::run_states`] runs a row's crouch (`ROW_CROUCH`, gs-player-controller 43).
    #[func]
    fn crouch_rows(&self) -> bool {
        crate::calls::hit("GSSimMotorBatch.crouch_rows");
        true
    }

    /// The row bit ([`mstate::ROW_FILL`]) with which [`Self::run_slots`] fills a row's height
    /// from its columns and answers the command's yaw (gs-player-controller 62).
    #[func]
    fn row_fill(&self) -> i64 {
        crate::calls::hit("GSSimMotorBatch.row_fill");
        mstate::ROW_FILL
    }

    /// The row bit ([`mstate::ROW_STAND_HULLS`]) with which a crouching row's stand-up test sees
    /// hulls resting on the walker's (gs-player-controller 89).
    #[func]
    fn stand_hulls(&self) -> i64 {
        crate::calls::hit("GSSimMotorBatch.stand_hulls");
        mstate::ROW_STAND_HULLS
    }

    /// Whether one of `boxes` (the hulls a walker sees, `AABB`s) rests at or above `at` and meets
    /// the box of `height` centred there: the hull half of a stand-up test run outside the batch
    /// (a predicted or refilled tick, gs-player-controller 89).
    #[func]
    fn hull_above(&self, boxes: VarArray, at: Vector3, height: f64, radius: f64) -> bool {
        crate::calls::hit("GSSimMotorBatch.hull_above");
        let v = |p: Vector3| V3::new(p.x, p.y, p.z);
        let boxes = boxes.iter_shared().map(|b| {
            let b = b.try_to::<Aabb>().unwrap_or_default();
            (v(b.position), v(b.size))
        });
        crouch::hull_above(boxes, v(at), height, radius)
    }

    /// Rows ticked and `run` calls since the last reset.
    #[func]
    fn counters(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimMotorBatch.counters");
        PackedInt64Array::from(&[self.rows, self.runs][..])
    }

    /// Rows of [`Self::counters`] answered from the same loop's earlier tick of the row: taken back
    /// for another player's move that did not reach them.
    #[func]
    fn reused_rows(&self) -> i64 {
        crate::calls::hit("GSSimMotorBatch.reused_rows");
        self.answers.reused
    }

    #[func]
    fn reset_counters(&mut self) {
        crate::calls::hit("GSSimMotorBatch.reset_counters");
        self.answers.reused = 0;
        self.rows = 0;
        self.runs = 0;
    }
}

impl GSSimMotorBatch {
    /// Ticks `src`'s rows in order, `src[i]` row `first + i`: fills [`Self::out`].
    fn ticks(&mut self, src: &[Src], mp: &[i64], stride: usize, ip: &[f64], first: i64) {
        self.out.clear();
        self.runs += 1;
        let first = usize::try_from(first).unwrap_or(0);
        let to = (first + src.len())
            .min(mp.len() / stride)
            .min(ip.len() / TICK_IN_LEN);
        for (row, (body, tun)) in (first..to).zip(src) {
            let m = &mp[row * stride..(row + 1) * stride];
            let timers = if stride > META_LEN { m[META_LEN] } else { 0 };
            let sp = &ip[row * TICK_IN_LEN..(row + 1) * TICK_IN_LEN];
            let at = self.out.len();
            let id = body.instance_id().to_i64();
            let mut body = body.clone();
            let mut b = body.bind_mut();
            let tp = tun.as_slice();
            let Some(has_hulls) = b.gather(m[0], sp) else {
                break;
            };
            self.answers.ask(&[id, m[0], m[1], m[2], timers], [sp, tp]);
            if has_hulls {
                for h in b.gathered() {
                    let (p, s) = (h.pos, h.size);
                    self.answers.ask_box([p.x, p.y, p.z, s.x, s.y, s.z]);
                }
            }
            if !self.answers.answer(row, &mut self.out) {
                if !b.tick_gathered(sp, tp, has_hulls, (m[1], m[2]), timers, &mut self.out) {
                    break;
                }
                self.answers.keep(row, &self.out[at..]);
            }
            debug_assert_eq!(self.out.len(), at + TICK_OUT_LEN);
            self.rows += 1;
            if m[0] != 3 {
                continue;
            }
            let Some((mut world, slot)) = b.hull_world() else {
                continue;
            };
            let mut w = world.bind_mut();
            if let Some(old) = w.feet(slot) {
                let o = &self.out[at..];
                w.set_feet(slot, V3::new(o[0] as f32, o[1] as f32, o[2] as f32));
                drop(w);
                self.moved.push((row, world, slot, old));
            }
        }
    }

    /// [`Self::run_cols`] and [`Self::run_states`] (`states` given): fills [`Self::out`].
    #[allow(clippy::too_many_arguments)]
    fn cols_run(
        &mut self,
        bodies: &VarArray,
        tuns: &VarArray,
        meta: &PackedInt64Array,
        cols: &VarArray,
        extra: &PackedFloat64Array,
        mut into: VarArray,
        states: Option<&VarArray>,
        from: i64,
        to: i64,
    ) {
        let ep = extra.as_slice();
        let first = usize::try_from(from).unwrap_or(0);
        let mut last = usize::try_from(to)
            .unwrap_or(0)
            .min(cols.len())
            .min(into.len())
            .min(ep.len() / cols::EXTRA_LEN);
        if let Some(st) = states {
            last = last.min(st.len());
        }
        let src = var_src(bodies, tuns, from, last as i64);
        // The rows' columns (and states), kept for the answer; a row without them ends the run.
        let mut held = Vec::with_capacity(src.len());
        let mut held_states = Vec::new();
        let mut held_crouch: Vec<Crouched> = Vec::new();
        let mp = meta.as_slice();
        let mut input = std::mem::take(&mut self.cols_in);
        input.clear();
        input.resize(last.max(first) * TICK_IN_LEN, 0.0);
        for (row, (body, tun)) in (first..last).zip(&src) {
            let Some(c) = cols
                .get(row)
                .and_then(|v| v.try_to::<PackedFloat64Array>().ok())
                .filter(|c| c.len() >= cols::STRIDE)
            else {
                break;
            };
            let e = &ep[row * cols::EXTRA_LEN..(row + 1) * cols::EXTRA_LEN];
            let r = &mut input[row * TICK_IN_LEN..(row + 1) * TICK_IN_LEN];
            cols::fill_row(c.as_slice(), e, r);
            if let Some(st) = states {
                let Some(state) = st
                    .get(row)
                    .and_then(|v| v.try_to::<Gd<GSSimMotorState>>().ok())
                else {
                    break;
                };
                let Some(m) = mp.get(row * ROWS_META_LEN..(row + 1) * ROWS_META_LEN) else {
                    break;
                };
                let ahead = !held.is_empty();
                let Some(crouched) = state_row(&state, body, tun, m, c.as_slice(), e, r, ahead)
                else {
                    break;
                };
                let last_of_run = resizes(m, c.as_slice(), &crouched);
                held_states.push(state);
                held_crouch.push(crouched);
                if last_of_run {
                    held.push(c);
                    break;
                }
            }
            held.push(c);
        }
        self.ticks(&src[..held.len()], mp, ROWS_META_LEN, &input, from);
        self.cols_in = input;
        let mut new = Vec::new();
        for (i, c) in held.iter().enumerate().take(self.out.len() / TICK_OUT_LEN) {
            let row = first + i;
            let e = &ep[row * cols::EXTRA_LEN..(row + 1) * cols::EXTRA_LEN];
            let o = &mut self.out[i * TICK_OUT_LEN..(i + 1) * TICK_OUT_LEN];
            let crouched = held_crouch.get(i).and_then(Option::as_ref);
            answer_cols(c.as_slice(), crouched, e, o, &mut new);
            if let Some(state) = held_states.get_mut(i) {
                let old = state_answer(state, c.as_slice(), crouched, &new, e, o);
                self.rests.push((row, state.clone(), old));
            }
            into.set(row, &PackedFloat64Array::from(&new[..]).to_variant());
        }
    }

    /// [`Self::run_slots`]: ticks the slots' rows, keeps their new columns, answers
    /// [`SLOT_STRIDE`] values per row ticked; with `into` ([`Self::run_slots_into`]) the tick's
    /// values per row only, the new columns set in `into` at the row's index.
    pub(crate) fn slots_run(
        &mut self,
        slots: &[i64],
        mp: &[i64],
        ep: &[f64],
        mut into: Option<&mut VarArray>,
        from: i64,
        to: i64,
    ) -> PackedFloat64Array {
        let first = usize::try_from(from).unwrap_or(0);
        let mut last = usize::try_from(to)
            .unwrap_or(0)
            .min(slots.len())
            .min(ep.len() / cols::EXTRA_LEN)
            .min(mp.len() / ROWS_META_LEN);
        if let Some(a) = into.as_deref() {
            last = last.min(a.len());
        }
        let mut src = Vec::with_capacity(last.saturating_sub(first));
        let mut held: Vec<(usize, Crouched)> = Vec::with_capacity(src.capacity());
        let mut input = std::mem::take(&mut self.cols_in);
        input.clear();
        input.resize(last.max(first) * TICK_IN_LEN, 0.0);
        let mut ex = std::mem::take(&mut self.extra_in);
        ex.clear();
        ex.extend_from_slice(&ep[..last * cols::EXTRA_LEN]);
        for row in first..last {
            let Some(slot) = usize::try_from(slots[row]).ok() else {
                break;
            };
            if let Some(r) = self.slots.get_mut(slot) {
                keep_before(r, self.tick);
            }
            let Some(sr) = self
                .slots
                .get(slot)
                .filter(|r| r.cols.len() == crouch::COLS_LEN)
            else {
                break;
            };
            let e = &mut ex[row * cols::EXTRA_LEN..(row + 1) * cols::EXTRA_LEN];
            if e[1] as i64 & mstate::ROW_FILL != 0
                && mstate::fill_height(sr.data.tun.as_slice(), &sr.cols, e).is_none()
            {
                break;
            }
            let e = &*e;
            let m = &mp[row * ROWS_META_LEN..(row + 1) * ROWS_META_LEN];
            let r = &mut input[row * TICK_IN_LEN..(row + 1) * TICK_IN_LEN];
            cols::fill_row(&sr.cols, e, r);
            let d = &sr.data;
            let opened = e[1] as i64 & mstate::ROW_BODY != 0;
            if opened {
                d.body.clone().bind_mut().body.begin_tick();
            }
            let ahead = !held.is_empty();
            let crouched = state_row(&d.state, &d.body, &d.tun, m, &sr.cols, e, r, ahead);
            let Some(crouched) = crouched else {
                if opened {
                    d.body.clone().bind_mut().body.end_tick();
                }
                break;
            };
            let last_of_run = resizes(m, &sr.cols, &crouched);
            src.push((d.body.clone(), d.tun.clone()));
            held.push((slot, crouched));
            if last_of_run {
                break;
            }
        }
        self.ticks(&src, mp, ROWS_META_LEN, &input, from);
        for (i, (body, _)) in src.iter().enumerate() {
            if ex[(first + i) * cols::EXTRA_LEN + 1] as i64 & mstate::ROW_BODY != 0 {
                body.clone().bind_mut().body.end_tick();
            }
        }
        self.cols_in = input;
        let ticked = held.len().min(self.out.len() / TICK_OUT_LEN);
        let stride = if into.is_some() {
            cols::ROW_OUT
        } else {
            SLOT_STRIDE
        };
        let mut answer = Vec::with_capacity(ticked * stride);
        let mut new = Vec::new();
        for (i, (slot, crouched)) in held.iter().enumerate().take(ticked) {
            let row = first + i;
            let e = &ex[row * cols::EXTRA_LEN..(row + 1) * cols::EXTRA_LEN];
            let o = &mut self.out[i * TICK_OUT_LEN..(i + 1) * TICK_OUT_LEN];
            let Some(sr) = self.slots.get(*slot) else {
                break;
            };
            let mut state = sr.data.state.clone();
            answer_cols(&sr.cols, crouched.as_ref(), e, o, &mut new);
            if e[1] as i64 & mstate::ROW_FILL != 0 {
                mstate::fill_yaw(e, &mut new);
            }
            let old = state_answer(&mut state, &sr.cols, crouched.as_ref(), &new, e, o);
            self.rests.push((row, state, old));
            self.slots.ticked(row, *slot, &new);
            if let Some(r) = self.slots.get_mut(*slot) {
                let t = &mut r.data.tick;
                t.new.clear();
                t.new.extend_from_slice(&new);
                t.out.clear();
                t.out.extend_from_slice(o);
                t.after_at = self.tick;
                t.stale = false;
            }
            answer.extend_from_slice(o);
            match into.as_deref_mut() {
                Some(a) => a.set(row, &PackedFloat64Array::from(&new[..]).to_variant()),
                None => answer.extend_from_slice(&new),
            }
        }
        self.extra_in = ex;
        PackedFloat64Array::from(&answer[..])
    }
}

/// Keeps `r`'s columns as its before in loop `tick` unless it has one there already: the first
/// write or run of the loop finds them as the loop began. A row never written has none yet: a
/// player added in the loop gets the columns its first run finds.
fn keep_before(r: &mut Row<SlotData>, tick: u64) {
    let t = &mut r.data.tick;
    if t.before_at != tick && !r.cols.is_empty() {
        t.before.clear();
        t.before.extend_from_slice(&r.cols);
        t.before_at = tick;
    }
}

/// Rows `from` to `to`'s bodies and tunables from the script's arrays, up to the first row
/// without them (the run ends there).
fn var_src(bodies: &VarArray, tuns: &VarArray, from: i64, to: i64) -> Vec<Src> {
    let from = usize::try_from(from).unwrap_or(0);
    let to = usize::try_from(to).unwrap_or(0);
    let mut src = Vec::with_capacity(to.saturating_sub(from));
    for row in from..to {
        let (Some(bv), Some(tv)) = (bodies.get(row), tuns.get(row)) else {
            break;
        };
        let (Ok(body), Ok(tun)) = (
            bv.try_to::<Gd<GSSimFpsBody>>(),
            tv.try_to::<PackedFloat64Array>(),
        ) else {
            break;
        };
        src.push((body, tun));
    }
    src
}

/// A state row's input past its columns: its kept values, its crouch when it asks for one
/// (`ROW_CROUCH`), then its rest stamp. `None` ends the run before the row: it lacks the crouch
/// columns or tun, or (`ahead`: the run holds earlier rows) it has to see where they end up.
#[allow(clippy::too_many_arguments)]
fn state_row(
    state: &Gd<GSSimMotorState>,
    body: &Gd<GSSimFpsBody>,
    tun: &PackedFloat64Array,
    m: &[i64],
    c: &[f64],
    e: &[f64],
    r: &mut [f64],
    ahead: bool,
) -> Option<Crouched> {
    let st = state.bind();
    mstate::fill_consts(st.consts.as_ref(), e, r);
    let crouched = if e[1] as i64 & mstate::ROW_CROUCH != 0 {
        crouch_row(body, tun, m, c, e, r, ahead)?
    } else {
        None
    };
    match &crouched {
        Some((cc, height)) => st.rest.fill_row(cc, &with_height(e, *height), r),
        None => st.rest.fill_row(c, e, r),
    }
    Some(crouched)
}

/// `e` with the height its crouch left.
fn with_height(e: &[f64], height: f64) -> [f64; cols::EXTRA_LEN] {
    let mut ex = [0.0; cols::EXTRA_LEN];
    ex.copy_from_slice(e);
    ex[0] = height;
    ex
}

/// A row's new columns into `new`, from its columns (or the ones its crouch left) and answer.
fn answer_cols(
    c: &[f64],
    crouched: Option<&(Vec<f64>, f64)>,
    e: &[f64],
    o: &[f64],
    new: &mut Vec<f64>,
) {
    let ex;
    let (base, e) = match crouched {
        Some((cc, height)) => {
            ex = with_height(e, *height);
            (cc.as_slice(), &ex[..])
        }
        None => (c, e),
    };
    new.clear();
    new.resize(base.len(), 0.0);
    cols::apply_out(base, e, o, new);
}

/// A state row after its tick: its rest stamped where the end check settled, its answer's flags
/// (counted, events). Answers the stamp it held before, for [`GSSimMotorBatch::rollback`].
fn state_answer(
    state: &mut Gd<GSSimMotorState>,
    c: &[f64],
    crouched: Option<&(Vec<f64>, f64)>,
    new: &[f64],
    e: &[f64],
    o: &mut [f64],
) -> Rest {
    let ex;
    let e_used = match crouched {
        Some((_, height)) => {
            ex = with_height(e, *height);
            &ex[..]
        }
        None => e,
    };
    let old = state.bind().rest;
    state.bind_mut().rest.after(new, e_used, o);
    let mut flags = o[12] as i64;
    if mstate::counted(o) {
        flags |= mstate::OUT_COUNTED;
    }
    if e[1] as i64 & mstate::ROW_EVENTS != 0 {
        flags |= mstate::events(c, new);
    }
    o[12] = flags as f64;
    old
}

/// Whether the row's crouch changes a hull's height. It is then the last of its run: the game's
/// turn resizes the hull before a later player gathers it.
fn resizes(m: &[i64], c: &[f64], crouched: &Crouched) -> bool {
    m[0] == 3
        && crouched
            .as_ref()
            .is_some_and(|(cc, _)| cc[crouch::FRACTION] != c[crouch::FRACTION])
}

/// A `ROW_CROUCH` row's crouch ([`crouch::row`]) through its own body: `None` when the row lacks
/// the crouch columns or tun, or its stand-up test needs rows still ahead of the game (`ahead`, with a hull near).
fn crouch_row(
    body: &Gd<GSSimFpsBody>,
    tun: &PackedFloat64Array,
    m: &[i64],
    c: &[f64],
    e: &[f64],
    r: &mut [f64],
    ahead: bool,
) -> Option<Crouched> {
    if c.len() < crouch::COLS_LEN {
        return None;
    }
    let t = crouch::Tun::read(tun.as_slice())?;
    let mut body = body.clone();
    let mut b = body.bind_mut();
    // Bit 128 on a hull-world row: hulls resting on the walker's own block standing up too.
    let hulls = e[1] as i64 & mstate::ROW_STAND_HULLS != 0 && m[0] == 3;
    let mut unanswered = false;
    let row = crouch::row(&t, c, e, r, |at, h, radius| {
        if b.crouch_overlaps(at, h, radius, m[1], m[2]) {
            return true;
        }
        if !hulls {
            return false;
        }
        if b.gather(m[0], c).is_none() {
            unanswered = true;
            return true;
        }
        let boxes = b.gathered().iter().map(|s| (s.pos, s.size));
        // Earlier rows of this run have not moved in the hull world yet: with a hull near enough
        // to get there, the answer waits for them.
        if ahead {
            unanswered = crouch::hull_near(boxes, at, h, radius);
            return unanswered;
        }
        crouch::hull_above(boxes, at, h, radius)
    });
    (!unanswered).then_some(row)
}
