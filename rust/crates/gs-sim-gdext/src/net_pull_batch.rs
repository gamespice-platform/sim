//! `GSSimFpsNetPullBatch`: every player's net pull in one call a tick: `GSSimFpsNetPack.pull` (movement and
//! the sub-quantum hold) and `GSSimFpsWeaponNet.pull` (weapon integers and the held weapon's wire number) over
//! flat rows (gs-sim-motor's `net_pull_batch`). Same integers as those per-player calls, bit for bit. Holds the
//! weapon wire table a game hands it with `set_wire_ids`. `pull_apply` also writes the answers onto the players'
//! net objects, so a server's whole pull is one call with no per-field script. `track` and `pull_resident` keep each
//! player's weapon row, wire widths and last written fields here, so a tick hands over his movement alone.

use std::collections::HashMap;

use godot::prelude::*;
use gs_sim_motor::cols::STRIDE;
use gs_sim_motor::net_pull_batch::{
    APPLY_EXTRA, Applied, FIELD_COUNT, Fields, HeldView, LOOSE_STRIDE, MOVE_EXTRA, OUT_STRIDE,
    RESIDENT_COLUMNS, Resident, WEAPON_STRIDE, applied, players, pull_all,
};
use gs_sim_motor::weapon_net::weapon_code;

/// Every carrier's replicated movement and weapon integers in one call.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFpsNetPullBatch {
    wire: HashMap<StringName, i64>,
    /// [`FIELDS`] as names, made on the first [method pull_apply].
    names: Vec<StringName>,
    /// Tracked players by handle; an untracked handle is reused.
    rows: Vec<Option<Tracked>>,
    free: Vec<usize>,
}

/// One tracked player: his net object and what is kept for it between ticks.
struct Tracked {
    net: Gd<Object>,
    id: StringName,
    row: Resident,
}

/// Values in [method write_weapon]'s row: the weapon row, then `[fitted, reloading, switching]`.
const WEAPON_WRITE: usize = WEAPON_STRIDE + 3;

/// The net object's properties [method pull_apply] writes, in [`GSSimFpsNetPullBatch::write`]'s order.
const FIELDS: [&str; 19] = [
    "net_position",
    "net_velocity",
    "net_yaw",
    "net_pitch",
    "net_crouch",
    "net_flags",
    "net_modifiers",
    "net_timers2",
    "net_slot",
    "net_fitted",
    "net_fire_mode",
    "net_magazine",
    "net_reserve",
    "net_reloading",
    "net_switching",
    "net_fire_seq",
    "net_fire_kind",
    "net_charge",
    "net_weapon",
];

#[godot_api]
impl GSSimFpsNetPullBatch {
    /// The fewest state columns (`GSFpsState._f`) a movement row may carry; [method pull] pulls nobody below it.
    #[func]
    fn min_columns(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.min_columns");
        STRIDE as i64
    }

    /// Floats in one player's movement row after its state columns: `[crouch_held, stamina, stamina_exhausted,
    /// stamina_delay_left, pitch, held_velocity x, y, z, held_yaw, held_pitch, max_speed, velocity_bits, yaw_bits,
    /// pitch_bits]` (booleans 0 or 1; see `GSSimFpsNetPack.pull`).
    #[func]
    fn move_extra(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.move_extra");
        MOVE_EXTRA as i64
    }

    /// Floats in one player's weapon row: `[current_slot, has_slot, fire_mode_index, magazine, reserve,
    /// fire_seq, fire_kind, charge_shown, windup]` (see `GSSimFpsWeaponNet.pull`).
    #[func]
    fn weapon_stride(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.weapon_stride");
        WEAPON_STRIDE as i64
    }

    /// Integers in one player's output row (see [method pull]).
    #[func]
    fn out_stride(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.out_stride");
        OUT_STRIDE as i64
    }

    /// The weapon wire table: [param ids]'s index is an id's wire number. Replaces the last one.
    #[func]
    fn set_wire_ids(&mut self, ids: Array<StringName>) {
        crate::calls::hit("GSSimFpsNetPullBatch.set_wire_ids");
        self.wire.clear();
        for (i, id) in ids.iter_shared().enumerate() {
            self.wire.insert(id, i as i64);
        }
        for t in self.rows.iter_mut().flatten() {
            t.row.code = weapon_code(t.id.is_empty(), self.wire.get(&t.id).copied());
        }
    }

    /// One row of [method out_stride] integers per player, in order: `[net_flags, net_timers2, hold, net_slot,
    /// net_fire_mode, net_magazine, net_reserve, net_fire_seq, net_fire_kind, net_charge, net_weapon]`, for the
    /// players that [param moves] (rows of [param columns] state columns then [method move_extra]), [param weapons]
    /// and [param weapon_ids] (each held def's id, `&""` for none) all have whole rows for. `hold` is
    /// `GSSimFpsNetPack.pull`'s.
    #[func]
    fn pull(
        &self,
        moves: PackedFloat64Array,
        columns: i64,
        weapons: PackedFloat64Array,
        weapon_ids: Array<StringName>,
        timer_scale: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFpsNetPullBatch.pull");
        let codes: Vec<i64> = weapon_ids
            .iter_shared()
            .map(|id| weapon_code(id.is_empty(), self.wire.get(&id).copied()))
            .collect();
        PackedInt64Array::from(
            &pull_all(
                moves.as_slice(),
                columns.max(0) as usize,
                weapons.as_slice(),
                timer_scale,
                &codes,
            )[..],
        )
    }

    /// Floats per player in [method pull_apply]'s [param extras]: `[crouch_fraction, modifiers, fitted, reloading,
    /// switching]` (the packed modifiers and fitted code as whole numbers, booleans 0 or 1).
    #[func]
    fn apply_extra(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.apply_extra");
        APPLY_EXTRA as i64
    }

    /// [method pull], then writes each row's answers onto the net object of [param nets] in the same order, as the
    /// game's script apply does: `net_position`, `net_velocity`, `net_yaw` and `net_pitch` (the last three only
    /// where the sub-quantum hold lets them change), `net_crouch`, `net_flags`, `net_modifiers`, `net_timers2` and
    /// the weapon fields (`net_slot`, `net_fitted`, `net_fire_mode`, `net_magazine`, `net_reserve`,
    /// `net_reloading`, `net_switching`, `net_fire_seq`, `net_fire_kind`, `net_charge`, `net_weapon`). Returns how
    /// many players it wrote; on rows that do not cover every net (or [param extras] short of
    /// [method apply_extra] per net) it writes nobody, reports an error and returns -1.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn pull_apply(
        &mut self,
        nets: Array<Gd<Object>>,
        moves: PackedFloat64Array,
        columns: i64,
        weapons: PackedFloat64Array,
        weapon_ids: Array<StringName>,
        timer_scale: f64,
        extras: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.pull_apply");
        let columns = columns.max(0) as usize;
        let codes: Vec<i64> = weapon_ids
            .iter_shared()
            .map(|id| weapon_code(id.is_empty(), self.wire.get(&id).copied()))
            .collect();
        let n = nets.len();
        let (m, w, x) = (moves.as_slice(), weapons.as_slice(), extras.as_slice());
        if players(m, columns, w, &codes) != n || codes.len() != n || x.len() != n * APPLY_EXTRA {
            godot_error!(
                "GSSimFpsNetPullBatch.pull_apply: rows for {} players, {} weapon ids, {} extras do not match {} nets",
                players(m, columns, w, &codes),
                codes.len(),
                x.len(),
                n
            );
            return -1;
        }
        self.name_fields();
        let out = pull_all(m, columns, w, timer_scale, &codes);
        let stride = columns + MOVE_EXTRA;
        for (i, mut net) in nets.iter_shared().enumerate() {
            let row = &out[i * OUT_STRIDE..(i + 1) * OUT_STRIDE];
            let a = applied(
                &m[i * stride..(i + 1) * stride],
                columns,
                &x[i * APPLY_EXTRA..(i + 1) * APPLY_EXTRA],
                row,
            );
            self.write(&mut net, &a, row);
        }
        n as i64
    }

    /// Floats per player in [method pull_resident]'s [param loose]: `[pitch, stamina, stamina_exhausted,
    /// stamina_delay_left, modifiers]`.
    #[func]
    fn loose_stride(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.loose_stride");
        LOOSE_STRIDE as i64
    }

    /// The fewest state columns [method pull_resident] takes: it reads the crouch fraction and key from columns 30
    /// and 31.
    #[func]
    fn resident_columns(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.resident_columns");
        RESIDENT_COLUMNS as i64
    }

    /// Keeps a row for [param net] and returns its handle for the calls below. Write its weapon and wire before its
    /// first pull. The caller untracks it when the net goes, or when anything else writes the pull's fields on it.
    #[func]
    fn track(&mut self, net: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.track");
        let t = Some(Tracked {
            net,
            id: StringName::default(),
            row: Resident::new(weapon_code(true, None)),
        });
        match self.free.pop() {
            Some(h) => {
                self.rows[h] = t;
                h as i64
            }
            None => {
                self.rows.push(t);
                self.rows.len() as i64 - 1
            }
        }
    }

    /// Drops [param handle]'s row; the handle may be given out again. Nothing for one not tracked.
    #[func]
    fn untrack(&mut self, handle: i64) {
        crate::calls::hit("GSSimFpsNetPullBatch.untrack");
        if let Ok(h) = usize::try_from(handle)
            && self.rows.get_mut(h).and_then(Option::take).is_some()
        {
            self.free.push(h);
        }
    }

    /// Players tracked now.
    #[func]
    fn tracked(&self) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.tracked");
        (self.rows.len() - self.free.len()) as i64
    }

    /// [param handle]'s weapon until the next write: [method weapon_stride] values as in [method pull], then
    /// `[fitted, reloading, switching]`, and the held def's id (`&""` for none). False, keeping the old, for a
    /// handle not tracked or a row of another length.
    #[func]
    fn write_weapon(&mut self, handle: i64, row: PackedFloat64Array, id: StringName) -> bool {
        crate::calls::hit("GSSimFpsNetPullBatch.write_weapon");
        let code = weapon_code(id.is_empty(), self.wire.get(&id).copied());
        let w = row.as_slice();
        let Some(t) = self.tracked_mut(handle).filter(|_| w.len() == WEAPON_WRITE) else {
            return false;
        };
        t.row.weapon.copy_from_slice(&w[..WEAPON_STRIDE]);
        t.row.fitted = w[WEAPON_STRIDE] as i64;
        t.row.reloading = w[WEAPON_STRIDE + 1] != 0.0;
        t.row.switching = w[WEAPON_STRIDE + 2] != 0.0;
        t.row.code = code;
        t.id = id;
        true
    }

    /// [param handle]'s wire widths until the next write: `[max_speed, velocity_bits, yaw_bits, pitch_bits]`. False
    /// for a handle not tracked or a row of another length.
    #[func]
    fn write_wire(&mut self, handle: i64, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimFpsNetPullBatch.write_wire");
        let w = row.as_slice();
        let Some(t) = self.tracked_mut(handle).filter(|_| w.len() == 4) else {
            return false;
        };
        t.row.wire.copy_from_slice(w);
        true
    }

    /// [method pull_apply] for the tracked players of [param handles]: [param moves] is [param columns] state columns
    /// each, [param loose] [method loose_stride] values each, in the same order. Sets only the fields that differ
    /// from this row's last pull (all of them on its first). Returns how many players it wrote; on a handle not
    /// tracked or rows that do not fit it writes nobody, reports an error and returns -1.
    #[func]
    fn pull_resident(
        &mut self,
        handles: PackedInt64Array,
        moves: PackedFloat64Array,
        columns: i64,
        loose: PackedFloat64Array,
        timer_scale: f64,
    ) -> i64 {
        crate::calls::hit("GSSimFpsNetPullBatch.pull_resident");
        let columns = columns.max(0) as usize;
        let (hs, m, x) = (handles.as_slice(), moves.as_slice(), loose.as_slice());
        let n = hs.len();
        if columns < RESIDENT_COLUMNS
            || m.len() != n * columns
            || x.len() != n * LOOSE_STRIDE
            || hs.iter().any(|h| self.tracked_mut(*h).is_none())
        {
            godot_error!(
                "GSSimFpsNetPullBatch.pull_resident: {} floats of {} columns and {} loose do not fit {} tracked players",
                m.len(),
                columns,
                x.len(),
                n
            );
            return -1;
        }
        self.name_fields();
        let names = &self.names;
        for (i, h) in hs.iter().enumerate() {
            let Some(t) = self.rows[*h as usize].as_mut() else {
                continue;
            };
            let held = t.row.held().unwrap_or_else(|| read_held(&t.net, names));
            let (now, changed) = t.row.step(
                &m[i * columns..(i + 1) * columns],
                &x[i * LOOSE_STRIDE..(i + 1) * LOOSE_STRIDE],
                held,
                timer_scale,
            );
            write_changed(&mut t.net, names, &now, changed);
        }
        n as i64
    }
}

/// The held movement values on [param net] itself, for a row's first pull.
fn read_held(net: &Gd<Object>, names: &[StringName]) -> HeldView {
    let v = net.get(&names[1]).try_to::<Vector3>().unwrap_or_default();
    HeldView {
        velocity: [v.x, v.y, v.z],
        yaw: net.get(&names[2]).try_to::<f64>().unwrap_or_default(),
        pitch: net.get(&names[3]).try_to::<f64>().unwrap_or_default(),
    }
}

/// Sets the fields of [param f] whose bit in [param changed] is on, with the variant types the script's typed
/// properties hold ([`FIELDS`]' order).
fn write_changed(net: &mut Gd<Object>, names: &[StringName], f: &Fields, changed: u32) {
    let v3 = |p: [f32; 3]| Vector3::new(p[0], p[1], p[2]).to_variant();
    for (k, name) in names.iter().enumerate().take(FIELD_COUNT) {
        if changed >> k & 1 == 0 {
            continue;
        }
        let value = match k {
            0 => v3(f.position),
            1 => v3(f.velocity),
            2 => f.yaw.to_variant(),
            3 => f.pitch.to_variant(),
            4 => f.crouch.to_variant(),
            5 => f.flags.to_variant(),
            6 => f.modifiers.to_variant(),
            7 => f.timers2.to_variant(),
            8 => f.slot.to_variant(),
            9 => f.fitted.to_variant(),
            10 => f.fire_mode.to_variant(),
            11 => f.magazine.to_variant(),
            12 => f.reserve.to_variant(),
            13 => f.reloading.to_variant(),
            14 => f.switching.to_variant(),
            15 => f.fire_seq.to_variant(),
            16 => f.fire_kind.to_variant(),
            17 => f.charge.to_variant(),
            _ => f.weapon.to_variant(),
        };
        net.set(name, &value);
    }
}

impl GSSimFpsNetPullBatch {
    fn name_fields(&mut self) {
        if self.names.is_empty() {
            self.names = FIELDS.iter().map(|f| StringName::from(*f)).collect();
        }
    }

    fn tracked_mut(&mut self, handle: i64) -> Option<&mut Tracked> {
        self.rows.get_mut(usize::try_from(handle).ok()?)?.as_mut()
    }

    /// One player's fields, with the variant types the script's typed properties hold.
    fn write(&self, net: &mut Gd<Object>, a: &Applied, row: &[i64]) {
        let k = &self.names;
        let v3 = |p: [f32; 3]| Vector3::new(p[0], p[1], p[2]).to_variant();
        net.set(&k[0], &v3(a.position));
        if let Some(v) = a.velocity {
            net.set(&k[1], &v3(v));
        }
        if let Some(y) = a.yaw {
            net.set(&k[2], &y.to_variant());
        }
        if let Some(p) = a.pitch {
            net.set(&k[3], &p.to_variant());
        }
        net.set(&k[4], &a.crouch.to_variant());
        net.set(&k[5], &row[0].to_variant());
        net.set(&k[6], &a.modifiers.to_variant());
        net.set(&k[7], &row[1].to_variant());
        net.set(&k[8], &row[3].to_variant());
        net.set(&k[9], &a.fitted.to_variant());
        net.set(&k[10], &row[4].to_variant());
        net.set(&k[11], &row[5].to_variant());
        net.set(&k[12], &row[6].to_variant());
        net.set(&k[13], &a.reloading.to_variant());
        net.set(&k[14], &a.switching.to_variant());
        net.set(&k[15], &row[7].to_variant());
        net.set(&k[16], &row[8].to_variant());
        net.set(&k[17], &row[9].to_variant());
        net.set(&k[18], &row[10].to_variant());
    }
}
