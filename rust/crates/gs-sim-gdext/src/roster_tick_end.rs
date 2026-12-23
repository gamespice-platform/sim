//! The tick end of `GSSimRosterTick` (`batch_apply_cols`, then `_end_plain`): a plain player's answered columns published once
//! into its state, its motor's and controller's bookkeeping, the scene nodes and the event rows.

use crate::roster_tick::{
    AIR, COLS, GROUND, GSSimRosterTick, MODE, YAW, add, field, is, packed, put, vec3,
};
use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;

/// Values of a row's answer.
const OUT: usize = 45;
/// `GSFpsTickEvents`' row, and the side bit of a simulated tick.
const EVENT_IN: usize = 18;
const SIDE_SIMULATED: i32 = 4;
/// Bits of a row's answer (`batch_apply_cols`).
const OUT_REUSED: i64 = 2;
const OUT_SURFACE: i64 = 4;
const OUT_SETTLED: i64 = 8;
const OUT_BAD: i64 = 16;
const OUT_COUNTED: i64 = 32;
const OUT_EVENTS: i64 = 64;

impl GSSimRosterTick {
    pub(crate) fn finish(
        &mut self,
        roster: &Gd<Object>,
        batch: &mut Gd<Object>,
        events: &mut Gd<Object>,
        tick: i64,
        from: usize,
        to: usize,
    ) -> Option<Vector4i> {
        let controllers: AnyArray = field(roster, &self.k.controllers)?;
        let rows: PackedInt32Array = field(roster, &self.k.rows)?;
        let plain: PackedByteArray = field(roster, &self.k._plain)?;
        let deltas: PackedFloat64Array = field(roster, &self.k.deltas)?;
        let motors: AnyArray = field(batch, &self.k._motors)?;
        let states: AnyArray = field(batch, &self.k._states)?;
        let cols_new: AnyArray = field(batch, &self.k._cols_new)?;
        let stage: PackedByteArray = field(batch, &self.k._stage)?;
        let sent_p: PackedVector3Array = field(batch, &self.k._sent_position)?;
        let sent_v: PackedVector3Array = field(batch, &self.k._sent_velocity)?;
        let out: PackedFloat64Array = field(batch, &self.k._out)?;
        let out_from: i64 = field(batch, &self.k._out_from)?;
        let out_to: i64 = field(batch, &self.k._out_to)?;
        let to = to.min(controllers.len()).min(self.rows.len());
        let mut nodes: Vec<(Gd<Node3D>, Vector3)> = Vec::new();
        let mut told: Vec<[f64; 4]> = Vec::new();
        let mut last = -1i64;
        let mut i = from;
        while i < to {
            let row = i64::from(rows.as_slice()[i]);
            if row < 0 {
                i += 1;
                continue;
            }
            let r = row as usize;
            if row < out_from || row >= out_to || plain.as_slice()[i] == 0 {
                break;
            }
            if i64::from(stage.as_slice()[r]) != self.ready {
                break;
            }
            let at = (row - out_from) as usize * OUT;
            let Some(answer) = out.as_slice().get(at..at + OUT) else {
                break;
            };
            let Ok(mut c) = controllers.at(i).try_to::<Gd<Object>>() else {
                break;
            };
            let held = self.rows[i].as_ref().is_some_and(|e| {
                is(&motors.at(r), e.motor.instance_id()) && is(&states.at(r), e.state.instance_id())
            });
            if !held {
                break;
            }
            let sent = (sent_p.as_slice()[r], sent_v.as_slice()[r]);
            let Some(event) = self.end(
                i,
                &mut c,
                answer,
                &cols_new.at(r),
                sent,
                tick,
                deltas.as_slice()[i],
                &mut nodes,
            ) else {
                break;
            };
            told.push(event);
            last = row;
            i += 1;
        }
        if last >= 0 {
            put(batch, &self.k._applied_row, last);
            put(batch, &self.k._applied_at, (last - out_from) * OUT as i64);
        }
        self.record(events, &told);
        let placed = nodes.len();
        let mut moved = 0;
        for (mut node, p) in nodes {
            if node.get_global_position() != p {
                node.set_global_position(p);
                moved += 1;
            }
        }
        Some(Vector4i::new(
            i as i32,
            told.len() as i32,
            placed as i32,
            moved,
        ))
    }

    /// Row `i`'s motor answer and controller tick end; its event marker, or `None` with nothing written when the script has
    /// to end it (a write since the tick start, a rare flag, a change to report).
    #[allow(clippy::too_many_arguments)]
    fn end(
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
        if flags & OUT_EVENTS == 0 || flags & (OUT_COUNTED | OUT_BAD) != 0 {
            return None;
        }
        let new: PackedFloat64Array = cols.try_to().ok()?;
        let n = new.as_slice();
        let tunables: Gd<Object> = field(c, &self.k.tunables)?;
        let step_height = self.tun(&tunables)?.step_height;
        let k = &self.k;
        let e = self.rows[i].as_mut()?;
        let (m, s) = (&mut e.motor, &mut e.state);
        if !is(&c.get(&k.motor), m.instance_id()) || !is(&c.get(&k.state), s.instance_id()) {
            return None;
        }
        let f: PackedFloat64Array = field(s, &k._f)?;
        if n.len() != COLS
            || f.len() != COLS
            || vec3(f.as_slice(), 0) != sent.0
            || vec3(f.as_slice(), 3) != sent.1
            || !field::<bool>(m, &k.batch_before)?
            || !field::<bool>(m, &k.batch_states)?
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
        let done = [20, 21, 22].map(|o| (out[o] as i64).to_variant());
        body.call(&k.native_batch_done, &done);
        let yaw = f.as_slice()[YAW];
        if n[YAW] == yaw {
            s.set(&k._f, cols);
        } else {
            let mut own = packed(n);
            own.as_mut_slice()[YAW] = yaw;
            put(s, &k._f, own);
        }
        put(m, &k.view_turn, out[39]);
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
            body.call(&k.end_tick, &[]);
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
            c.call(&k._apply_collider, &[s.to_variant()]);
        }
        if !replaying {
            let air = if n[MODE] as i64 == AIR {
                field::<f64>(s, &k.airborne_time).unwrap_or(0.0) + delta
            } else {
                0.0
            };
            put(s, &k.airborne_time, air);
        }
        if observes && let Some(mut stats) = field::<Gd<Object>>(c, &k.stats) {
            let args = [
                s.to_variant(),
                c.get(&k.current_command),
                c.get(&k._stats_previous),
                delta.to_variant(),
            ];
            stats.call(&k.observe, &args);
        }
        Some([
            i as f64,
            f64::from(u8::from(replaying)),
            step_height,
            slot as f64,
        ])
    }

    /// `record_slot` and `mark_side` of every row a pass ended.
    fn record(&self, events: &mut Gd<Object>, told: &[[f64; 4]]) {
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
            let o = (first + j) * EVENT_IN;
            into[o..o + 3].copy_from_slice(&e[..3]);
            into[o + 3] = -1.0;
            into[o + 4] = e[3];
        }
        side.as_mut_slice()[first..count].fill(SIDE_SIMULATED);
        put(events, &k.rows, rows);
        put(events, &k.side, side);
        put(events, &k.row_count, count as i64);
        add(events, &k.slot_rows, told.len() as i64);
    }
}
