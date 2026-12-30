//! The tick end of `GSSimRosterTick` (`batch_apply_cols`, then `_end_plain`): a plain player's answered columns published once
//! into its state, its motor's and controller's bookkeeping, the scene nodes and the event rows.

use crate::player_controller::controller_row;
use crate::roster_tick::{
    AIR, COLS, GROUND, GSSimRosterTick, MODE, Names, YAW, add, field, is, packed, put, vec3,
};
use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;

/// Values of a row's answer.
pub(crate) const OUT: usize = 45;
/// `GSFpsTickEvents`' row, and the side bit of a simulated tick.
pub(crate) const EVENT_IN: usize = 18;
const SIDE_SIMULATED: i32 = 4;
/// The counters of a row's answer, from its first value on (`_native_tick_flags`, `_native_full_counters`).
pub(crate) const COUNTS_TICK: usize = 13;
pub(crate) const COUNTS_FULL: usize = 40;
/// Bits of a row's answer (`batch_apply_cols`).
pub(crate) const OUT_REUSED: i64 = 2;
pub(crate) const OUT_SURFACE: i64 = 4;
pub(crate) const OUT_SETTLED: i64 = 8;
pub(crate) const OUT_BAD: i64 = 16;
pub(crate) const OUT_COUNTED: i64 = 32;
pub(crate) const OUT_EVENTS: i64 = 64;

/// The columns the controller batch and its motor batch hold for a pass over answered rows.
pub(crate) struct Ends {
    controllers: AnyArray,
    rows: PackedInt32Array,
    plain: PackedByteArray,
    deltas: PackedFloat64Array,
    motors: AnyArray,
    states: AnyArray,
    cols_new: AnyArray,
    stage: PackedByteArray,
    sent_p: PackedVector3Array,
    sent_v: PackedVector3Array,
    out: PackedFloat64Array,
    out_from: i64,
    out_to: i64,
}

/// Writes a tick's event row: a marker that names the motor slot its values come from.
pub(crate) fn marker(told: &[f64; 4], into: &mut [f64]) {
    into[..3].copy_from_slice(&told[..3]);
    into[3] = -1.0;
    into[4] = told[3];
}

/// Adds each of `by` to the counter of the same place in `names`.
pub(crate) fn count(m: &mut Gd<Object>, names: &[&StringName], by: &[f64]) {
    for (name, by) in names.iter().zip(by) {
        if *by as i64 != 0 {
            add(m, name, *by as i64);
        }
    }
}

impl Names {
    pub(crate) fn tick_counts(&self) -> [&StringName; 7] {
        [
            &self.depenetrated_ticks,
            &self.embedded_ticks,
            &self.lifted_ticks,
            &self.stuck_ticks,
            &self.duplicate_plane_ticks,
            &self.crease_leg_ticks,
            &self.split_leg_ticks,
        ]
    }

    pub(crate) fn full_counts(&self) -> [&StringName; 5] {
        [
            &self.slides,
            &self.launches,
            &self.dashes,
            &self.wall_runs,
            &self.wall_jumps,
        ]
    }
}

impl Ends {
    pub(crate) fn len(&self) -> usize {
        self.controllers.len().min(self.rows.len())
    }

    /// The motor row of roster row `i`; negative without one.
    pub(crate) fn row(&self, i: usize) -> i64 {
        i64::from(self.rows.as_slice()[i])
    }
}

/// What a pass ended and has not told yet: event markers and the nodes to put in place.
#[derive(Default)]
pub(crate) struct Ended {
    pub(crate) told: Vec<[f64; 4]>,
    pub(crate) nodes: Vec<(Gd<Node3D>, Vector3)>,
    pub(crate) placed: i32,
    pub(crate) moved: i32,
}

impl Ended {
    /// Puts the waiting nodes where their rows ended.
    pub(crate) fn place(&mut self) {
        for (mut node, p) in self.nodes.drain(..) {
            self.placed += 1;
            if node.get_global_position() != p {
                node.set_global_position(p);
                self.moved += 1;
            }
        }
    }
}

impl GSSimRosterTick {
    pub(crate) fn ends(&self, roster: &Gd<Object>, batch: &Gd<Object>) -> Option<Ends> {
        let k = &self.k;
        Some(Ends {
            controllers: field(roster, &k.controllers)?,
            rows: field(roster, &k.rows)?,
            plain: field(roster, &k._plain)?,
            deltas: field(roster, &k.deltas)?,
            motors: field(batch, &k._motors)?,
            states: field(batch, &k._states)?,
            cols_new: field(batch, &k._cols_new)?,
            stage: field(batch, &k._stage)?,
            sent_p: field(batch, &k._sent_position)?,
            sent_v: field(batch, &k._sent_velocity)?,
            out: field(batch, &k._out)?,
            out_from: field(batch, &k._out_from)?,
            out_to: field(batch, &k._out_to)?,
        })
    }

    /// Ends roster row `i`, which has a motor row; false with nothing written when the script has to.
    pub(crate) fn end_row(&mut self, i: usize, e: &Ends, tick: i64, ended: &mut Ended) -> bool {
        let row = e.row(i);
        if i >= self.rows.len()
            || row < e.out_from.max(0)
            || row >= e.out_to
            || e.plain.as_slice()[i] == 0
        {
            return false;
        }
        let r = row as usize;
        if i64::from(e.stage.as_slice()[r]) != self.ready {
            return false;
        }
        let at = (row - e.out_from) as usize * OUT;
        let Some(answer) = e.out.as_slice().get(at..at + OUT) else {
            return false;
        };
        let Ok(mut c) = e.controllers.at(i).try_to::<Gd<Object>>() else {
            return false;
        };
        let held = self.rows[i].as_ref().is_some_and(|h| {
            is(&e.motors.at(r), h.motor.instance_id_unchecked())
                && is(&e.states.at(r), h.state.instance_id_unchecked())
        });
        if !held {
            return false;
        }
        let event = self.end(
            i,
            &mut c,
            answer,
            &e.cols_new.at(r),
            (e.sent_p.as_slice()[r], e.sent_v.as_slice()[r]),
            tick,
            e.deltas.as_slice()[i],
            &mut ended.nodes,
        );
        ended.told.extend(event);
        event.is_some()
    }

    /// Tells `batch` that motor row `row` is the last one ended with its answer.
    pub(crate) fn applied(&self, batch: &mut Gd<Object>, e: &Ends, row: i64) {
        put(batch, &self.k._applied_row, row);
        put(batch, &self.k._applied_at, (row - e.out_from) * OUT as i64);
    }

    pub(crate) fn finish(
        &mut self,
        roster: &Gd<Object>,
        batch: &mut Gd<Object>,
        events: &mut Gd<Object>,
        tick: i64,
        from: usize,
        to: usize,
    ) -> Option<Vector4i> {
        let ends = self.ends(roster, batch)?;
        let to = to.min(ends.len()).min(self.rows.len());
        let mut ended = Ended::default();
        let mut last = -1i64;
        let mut i = from;
        while i < to {
            let row = ends.row(i);
            if row >= 0 {
                if !self.end_row(i, &ends, tick, &mut ended) {
                    break;
                }
                last = row;
            }
            i += 1;
        }
        if last >= 0 {
            self.applied(batch, &ends, last);
        }
        self.record(events, &ended.told);
        ended.place();
        Some(Vector4i::new(
            i as i32,
            ended.told.len() as i32,
            ended.placed,
            ended.moved,
        ))
    }

    /// Row `i`'s motor answer and controller tick end; its event marker, or `None` with nothing written when the script has
    /// to end it (a write since the tick start, a rare flag, a change to report).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn end(
        &mut self,
        i: usize,
        c: &mut Gd<Object>,
        out: &[f64],
        cols: &Variant,
        sent: (Vector3, Vector3),
        tick: i64,
        delta: f64,
        nodes: &mut Vec<(Gd<Node3D>, Vector3)>,
    ) -> Option<[f64; 4]> {
        let flags = out[12] as i64;
        if flags & OUT_EVENTS == 0 || flags & OUT_BAD != 0 {
            return None;
        }
        let new: PackedFloat64Array = cols.try_to().ok()?;
        let n = new.as_slice();
        let tunables: Gd<Object> = field(c, &self.k.tunables)?;
        let step_height = self.tun(&tunables)?.step_height;
        let k = &self.k;
        let e = self.rows[i].as_mut()?;
        let (m, s) = (&mut e.motor, &mut e.state);
        if !is(&c.get(&k.motor), m.instance_id_unchecked())
            || !is(&c.get(&k.state), s.instance_id_unchecked())
        {
            return None;
        }
        let f: PackedFloat64Array = field(s, &k._f)?;
        if n.len() != COLS
            || f.len() != COLS
            || vec3(f.as_slice(), 0) != sent.0
            || vec3(f.as_slice(), 3) != sent.1
            || !field::<bool>(m, &k.batch_before)?
            || !field::<bool>(m, &k.batch_states)?
            // The game's surface resolver names the ground in the script's end.
            || !m.get(&k.surfaces).is_nil()
        {
            return None;
        }
        let surface = if flags & OUT_SURFACE != 0 {
            StringName::default()
        } else {
            field(s, &k.surface)?
        };
        if surface != field::<StringName>(c, &k._before_surface)?
            || s.get(&k.modifiers) != c.get(&k._last_modifiers)
        {
            return None;
        }
        let replaying: bool = field(c, &k._replaying)?;
        let observes = !replaying && field::<bool>(c, &k.observe_stats)?;
        if observes && (!field::<bool>(m, &k.perf_caches)? || c.get(&k._stats_previous).is_nil()) {
            return None;
        }
        let mut body: Gd<Object> = field(m, &k.body)?;
        let slot: i64 = field(m, &k.batch_slot)?;
        // From here on the row is this one's: `batch_apply_cols`, then `_end_plain`.
        put(m, &k.batch_clocks, 0i64);
        put(m, &k._crouch_pending, false);
        crate::player_controller::bodies::batch_done(
            &mut body,
            [20, 21, 22].map(|o| out[o] as i64),
        );
        let yaw = f.as_slice()[YAW];
        if n[YAW] == yaw {
            s.set(&k._f, cols);
        } else {
            let mut own = packed(n);
            own.as_mut_slice()[YAW] = yaw;
            put(s, &k._f, own);
        }
        put(m, &k.view_turn, out[39]);
        if flags & OUT_COUNTED != 0 {
            count(m, &k.tick_counts(), &out[COUNTS_TICK..]);
            count(m, &k.full_counts(), &out[COUNTS_FULL..]);
        }
        if flags & OUT_SURFACE != 0 {
            put(s, &k.surface, surface.clone());
        }
        if flags & OUT_REUSED != 0 {
            add(m, &k.reused_ground_ticks, 1);
        }
        let mut rest = false;
        if flags & OUT_SETTLED != 0 {
            add(m, &k.settled_ground_ticks, 1);
            rest = n[MODE] as i64 == GROUND
                && field::<bool>(m, &k.reuse_settled_ground).unwrap_or(false);
            put(m, &k._rest_native, true);
            put(m, &k._rest_in_script, false);
            put(m, &k._rest_surface, surface);
            let id = ((n[11] as i64) << 32) | n[10] as i64;
            let ground = if id == 0 {
                Variant::nil()
            } else {
                m.call(&k._ground_node, &[id.to_variant()])
            };
            m.set(&k._rest_ground_node, &ground);
            if let Ok(Some(node)) = ground.try_to::<Option<Gd<Node3D>>>() {
                put(m, &k._rest_ground_xform, node.get_global_transform());
            }
        }
        put(m, &k._rest_valid, rest);
        if field::<bool>(m, &k._body_waits) == Some(true) {
            put(m, &k._body_waits, false);
        } else {
            crate::player_controller::bodies::end(&mut body);
        }
        put(s, &k.batch_dirty, false);
        put(m, &k.batch_slot_position, vec3(n, 0));
        put(m, &k.batch_slot_velocity, vec3(n, 3));
        put(m, &k.tick_events, flags);
        put(c, &k._tick, tick);
        put(c, &k.event_entity, i as i64);
        put(c, &k._ev_side, 0i64);
        if let Ok(Some(node)) = c.get(&k._body_node).try_to::<Option<Gd<Node3D>>>() {
            nodes.push((node, vec3(n, 0)));
        }
        if !c.get(&k._capsule).is_nil() {
            controller_row::collider(c, s);
        }
        if !replaying {
            let air = if n[MODE] as i64 == AIR {
                field::<f64>(s, &k.airborne_time).unwrap_or(0.0) + delta
            } else {
                0.0
            };
            put(s, &k.airborne_time, air);
        }
        if observes
            && let Some(mut stats) = field::<Gd<Object>>(c, &k.stats)
            && let Some(command) = field::<Gd<Object>>(c, &k.current_command)
        {
            controller_row::tell_stats(&mut stats, s, &command, &c.get(&k._stats_previous), delta);
        }
        Some([
            i as f64,
            f64::from(u8::from(replaying)),
            step_height,
            slot as f64,
        ])
    }

    /// `record_slot` and `mark_side` of every row a pass ended.
    pub(crate) fn record(&self, events: &mut Gd<Object>, told: &[[f64; 4]]) {
        if told.is_empty() {
            return;
        }
        let k = &self.k;
        let (Some(mut rows), Some(mut side)) = (
            field::<PackedFloat64Array>(events, &k.rows),
            field::<PackedInt32Array>(events, &k.side),
        ) else {
            return;
        };
        // The table lets go of its arrays meanwhile, so neither is copied to be written.
        put(events, &k.rows, PackedFloat64Array::new());
        put(events, &k.side, PackedInt32Array::new());
        let first = field::<i64>(events, &k.row_count).unwrap_or(0) as usize;
        let count = first + told.len();
        if rows.len() < count * EVENT_IN {
            rows.resize((rows.len() * 2).max(count * EVENT_IN));
        }
        if side.len() < count {
            side.resize((side.len() * 2).max(count));
        }
        let into = rows.as_mut_slice();
        for (j, e) in told.iter().enumerate() {
            marker(e, &mut into[(first + j) * EVENT_IN..][..EVENT_IN]);
        }
        side.as_mut_slice()[first..count].fill(SIDE_SIMULATED);
        put(events, &k.rows, rows);
        put(events, &k.side, side);
        put(events, &k.row_count, count as i64);
        add(events, &k.slot_rows, told.len() as i64);
    }
}
