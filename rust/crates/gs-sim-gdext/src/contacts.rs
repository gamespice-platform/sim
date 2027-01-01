//! `GSSimBotContacts`: a bot world's per-tick contact fields and sight rows, natively
//! (`gs_sim_contacts`). The script packs one record per player; [method fill] writes every
//! per-tick `GSBotContact` field and keeps the rows a native world's `set_rows` takes;
//! [method fill_changed] writes the fields a player keeps from tick to tick only when they change;
//! [method fill_table] writes no object at all, only packed columns for gs-bot's `GSBotContactTable`.
//! [method fill_arms] writes the weapon in hand (`weapon_class`, `magazine`) from interned classes.
//! [method fill_resident] keeps that table from tick to tick and works out only the rows whose
//! record changed; [method fill_resident_parts] takes the records as each player's head row and
//! its state's own column array, so the script copies no state, and only the changed rows' cells
//! of the getters' columns are written.
//! [method setup_views] is the batched view half of FC's per-bot `think_setup`: the bots' own
//! table rows written onto their contacts, last tick's recoil correction on the view, and the
//! teleport test (`gs_sim_contacts::setup`); [method setup_plan] its brain half, the steps not
//! already done (`gs_sim_contacts::plan`).
//! [method world_rows] reads the think tiers' rows and the near grid's cells off the filled table.
//! [method gather] reads the records off the players themselves (`contacts/gather.rs`);
//! [method arm] works out and writes the loadouts and weapons in hand it found moved (`contacts/arm.rs`).

mod arm;
mod gather;

use godot::prelude::*;
use gs_sim_contacts::plan::{Keys, Plan};
use gs_sim_contacts::resident::{Columns, Resident};
use gs_sim_contacts::setup::teleported;
use gs_sim_contacts::world::{Near, Table, TierRows, near_cells, tier_rows};
use gs_sim_contacts::{
    Arms, HEAD, ROW_AIR_JUMP, ROW_ALIVE, ROW_FLOATS, ROW_GROUNDED, ROW_SLIDING, ROW_WALL_RUNNING,
    STABLE, STRIDE, Stable, contact, lift,
};

/// The contact fields written, in [`GSSimBotContacts::fill`]'s order.
const FIELDS: [&str; 13] = [
    "eye_height",
    "aim_height",
    "alive",
    "team",
    "position",
    "velocity",
    "view_yaw",
    "view_pitch",
    "grounded",
    "sliding",
    "wall_running",
    "air_jump_ready",
    "health",
];

/// The [`FIELDS`] a [`Stable`] holds, in its order.
const KEPT: [usize; STABLE] = [0, 1, 2, 3, 8, 9, 10, 11, 12];

fn vec3(v: [f32; 3]) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

fn arr3(v: &Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn packed3(v: &[[f32; 3]]) -> PackedVector3Array {
    v.iter().map(|&p| vec3(p)).collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotContacts {
    names: Vec<StringName>,
    points: PackedVector3Array,
    eyes: PackedVector3Array,
    positions: PackedVector3Array,
    teams: PackedInt32Array,
    alive: PackedByteArray,
    velocities: PackedVector3Array,
    floats: PackedFloat64Array,
    flags: PackedInt32Array,
    /// Per contact slot: the object written there last and the kept fields it was given.
    kept: Vec<(InstanceId, Stable)>,
    /// The style classes [method intern_class] gave out, by index.
    classes: Vec<StringName>,
    /// `weapon_class` and `magazine`, named once.
    arm_names: Option<(StringName, StringName, StringName)>,
    /// Per contact slot: the object [method fill_arms] wrote there last and what it wrote.
    arms_kept: Vec<(InstanceId, (i32, u64))>,
    /// The last [method world_rows]' tier rows and near cells.
    tiers: TierRows,
    near: Near,
    /// The table [method fill_resident] keeps; forgotten by every other fill.
    resident: Resident,
    /// Whether every getter column (velocities, floats and flags too) was last written from [member resident]:
    /// [method fill] and [method fill_changed] write only points, eyes, positions, teams and alive, so a resident
    /// update after one of them takes every column even when the row count held.
    columns_resident: bool,
    /// [method fill_resident_parts]' records, put together again each call without a new buffer.
    scratch: Vec<f64>,
    /// `GSBotContactTable.floats`, named once.
    floats_name: Option<StringName>,
    /// What [method setup_plan] last asked of each bot.
    plan: Plan,
    /// What [method gather] keeps between calls.
    gather: gather::Gather,
    /// What [method arm] keeps between calls.
    armed: arm::Armed,
    /// [method setup_plan]'s teams, gathered each call without a new buffer.
    plan_teams: Vec<i32>,
}

impl GSSimBotContacts {
    /// The index of style class `name`, given out on its first ask.
    fn class_index(&mut self, name: StringName) -> i64 {
        if let Some(i) = self.classes.iter().position(|c| *c == name) {
            return i as i64;
        }
        self.classes.push(name);
        (self.classes.len() - 1) as i64
    }

    /// Writes each row's `weapon_class` and `magazine` onto its contact ([method fill_arms]' rules); false when a
    /// contact is no object. `rows` is one per contact, its classes interned.
    fn write_arms(&mut self, contacts: &VarArray, rows: &[Arms], changed_only: bool) -> bool {
        let (klass, mag, none) = self
            .arm_names
            .get_or_insert_with(|| {
                (
                    StringName::from("weapon_class"),
                    StringName::from("magazine"),
                    StringName::default(),
                )
            })
            .clone();
        let mut kept = Vec::with_capacity(rows.len());
        for (i, arms) in rows.iter().enumerate() {
            let Ok(mut obj) = contacts.at(i).try_to::<Gd<Object>>() else {
                self.arms_kept.clear();
                return false;
            };
            let now = arms.written();
            let id = obj.instance_id();
            let same = changed_only && self.arms_kept.get(i) == Some(&(id, now));
            if !same {
                let name = if now.0 < 0 {
                    &none
                } else {
                    &self.classes[now.0 as usize]
                };
                obj.set(&klass, &name.to_variant());
                obj.set(&mag, &arms.magazine().to_variant());
            }
            kept.push((id, now));
        }
        self.arms_kept = kept;
        true
    }
}

#[godot_api]
impl GSSimBotContacts {
    /// The floats in one player's record (head, then its `GSFpsState` columns).
    #[func]
    fn stride(&self) -> i64 {
        crate::calls::hit("GSSimBotContacts.stride");
        STRIDE as i64
    }

    /// Writes each of [param contacts] from its record in [param records] (one [method stride] each,
    /// in order): eye and aim heights, alive, team, position, velocity, view, motion flags and the
    /// health ratio, as the script's contact build does. Keeps the sight rows for [method points],
    /// [method eyes], [method positions], [method teams] and [method alive]. False when the
    /// records do not match the contacts or one is not an object.
    #[func]
    fn fill(
        &mut self,
        contacts: VarArray,
        records: PackedFloat64Array,
        eye: f64,
        aim: f64,
        launch_enabled: bool,
    ) -> bool {
        crate::calls::hit("GSSimBotContacts.fill");
        self.write(&contacts, &records, eye, aim, launch_enabled, false)
    }

    /// [method fill], with the fields a player keeps from tick to tick (eye and aim heights,
    /// alive, team, motion flags, health ratio) written only when they differ, to the bit, from
    /// what this object last wrote to the same contact in the same place; position, velocity and
    /// view are always written. Leaves the same contacts as [method fill] as long as only this
    /// object writes those fields: call [method forget] after anything else did.
    #[func]
    fn fill_changed(
        &mut self,
        contacts: VarArray,
        records: PackedFloat64Array,
        eye: f64,
        aim: f64,
        launch_enabled: bool,
    ) -> bool {
        crate::calls::hit("GSSimBotContacts.fill_changed");
        self.write(&contacts, &records, eye, aim, launch_enabled, true)
    }

    /// The columns of gs-bot's `GSBotContactTable` from [param records], with no object written:
    /// the sight rows as [method fill] keeps them, and [method velocities], [method floats]
    /// ([method row_floats] per row: eye and aim heights, view yaw and pitch, health ratio) and
    /// [method flags] (alive 1, grounded 2, sliding 4, wall running 8, air jump ready 16). The same
    /// values [method fill] writes, to the bit. False when the records are not whole.
    #[func]
    fn fill_table(
        &mut self,
        records: PackedFloat64Array,
        eye: f64,
        aim: f64,
        launch_enabled: bool,
    ) -> bool {
        crate::calls::hit("GSSimBotContacts.fill_table");
        self.kept.clear();
        self.resident.forget();
        let Some(cols) = Columns::of(records.as_slice(), eye, aim, launch_enabled) else {
            return false;
        };
        self.take_columns(&cols);
        true
    }

    /// [method fill_table], kept from call to call: a row whose record is, to the bit, the one in
    /// its place last call (with the same [param eye], [param aim] and [param launch_enabled])
    /// keeps its values, and only the others are worked out again; the columns are [method
    /// fill_table]'s on the same records, to the bit, whatever came before. Any other fill forgets
    /// the kept rows. The rows worked out; -1, with nothing kept, when the records are not whole.
    #[func]
    fn fill_resident(
        &mut self,
        records: PackedFloat64Array,
        eye: f64,
        aim: f64,
        launch_enabled: bool,
    ) -> i64 {
        crate::calls::hit("GSSimBotContacts.fill_resident");
        self.update_resident(records.as_slice(), eye, aim, launch_enabled)
    }

    /// [method fill_resident] on records given in parts: [param heads] holds each player's head
    /// ([method stride] less its state columns), and [param states] each player's state columns
    /// as their own array (`GSFpsState.columns()` itself, so the script copies nothing). The same
    /// table, to the bit, as [method fill_resident] on the records joined; -1, with nothing kept,
    /// when the parts are not whole.
    #[func]
    fn fill_resident_parts(
        &mut self,
        heads: PackedFloat64Array,
        states: VarArray,
        eye: f64,
        aim: f64,
        launch_enabled: bool,
    ) -> i64 {
        crate::calls::hit("GSSimBotContacts.fill_resident_parts");
        let n = states.len();
        let h = heads.as_slice();
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        let mut whole = h.len() == n * HEAD;
        for i in 0..n {
            if !whole {
                break;
            }
            let Ok(cols) = states.at(i).try_to::<PackedFloat64Array>() else {
                whole = false;
                break;
            };
            whole = cols.len() == STRIDE - HEAD;
            scratch.extend_from_slice(&h[i * HEAD..(i + 1) * HEAD]);
            scratch.extend_from_slice(cols.as_slice());
        }
        let wrote = if whole {
            self.update_resident(&scratch, eye, aim, launch_enabled)
        } else {
            self.kept.clear();
            self.resident.forget();
            -1
        };
        self.scratch = scratch;
        wrote
    }

    /// The batched view half of FC's per-bot `think_setup`, for the bots at [param rows] of the
    /// table [method fill_table] or [method fill_resident] filled and [param table] (gs-bot's
    /// `GSBotContactTable`) took: each row's contact in [param views] gets its fields from the
    /// row as the table's own view write gives them (once a tick: the table's `_synced` is
    /// marked), then, where [param turn] (three per bot: 1 or 0, yaw, pitch) says so, the view
    /// the bot meant, on the contact and in the table's own `floats` row (a kept think row reads
    /// the columns; [method floats] keeps the body's view). Per bot, 1 when it moved further than [param jump] since [param last]
    /// (`Vector3.INF`: no last think; see `gs_sim_contacts::setup::teleported`), else 0. Empty,
    /// with nothing written, when the arrays do not match, a row is out of the table or the
    /// table is not a `GSSimBotContactTable` of this size, or no whole `floats` for a turned view.
    #[func]
    pub(crate) fn setup_views(
        &mut self,
        mut table: Gd<Object>,
        views: VarArray,
        rows: PackedInt32Array,
        turn: PackedFloat64Array,
        last: PackedVector3Array,
        jump: f64,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimBotContacts.setup_views");
        let n = rows.len();
        let size = self.positions.len();
        let rows = rows.as_slice();
        if turn.len() != n * 3
            || last.len() != n
            || views.len() != size
            || self.floats.len() != size * ROW_FLOATS
            || rows.iter().any(|&r| r < 0 || r as usize >= size)
        {
            return PackedByteArray::new();
        }
        let floats_name = self
            .floats_name
            .get_or_insert_with(|| StringName::from("floats"))
            .clone();
        let Ok(columns_of) = table
            .clone()
            .try_cast::<crate::bot_contact_table::GSSimBotContactTable>()
        else {
            return PackedByteArray::new();
        };
        let mut marks = columns_of.bind().with_synced(|synced| synced.clone());
        if marks.len() != size {
            return PackedByteArray::new();
        }
        if self.names.is_empty() {
            self.names = FIELDS.iter().map(|f| StringName::from(*f)).collect();
        }
        let mut objs = Vec::with_capacity(n);
        for &r in rows {
            let Ok(obj) = views.at(r as usize).try_to::<Gd<Object>>() else {
                return PackedByteArray::new();
            };
            objs.push(obj);
        }
        let turn = turn.as_slice();
        let turns = (0..n).any(|j| turn[j * 3] != 0.0);
        // The table's array, not `self.floats`: a kept row must still find the body's view there.
        let mut columns = PackedFloat64Array::new();
        if turns {
            match table.get(&floats_name).try_to::<PackedFloat64Array>() {
                Ok(c) if c.len() == size * ROW_FLOATS => columns = c,
                _ => return PackedByteArray::new(),
            }
        }
        let last = last.as_slice();
        let mut out = PackedByteArray::new();
        out.resize(n);
        let flags = self.flags.as_slice();
        let floats = self.floats.as_slice();
        let teams = self.teams.as_slice();
        let positions = self.positions.as_slice();
        let velocities = self.velocities.as_slice();
        let k = &self.names;
        let hops = out.as_mut_slice();
        let turned: &mut [f64] = if turns {
            columns.as_mut_slice()
        } else {
            &mut []
        };
        for (j, (&r, obj)) in rows.iter().zip(objs.iter_mut()).enumerate() {
            let i = r as usize;
            if !marks[i] {
                // GSBotContactTable._write_view's order.
                let f = i * ROW_FLOATS;
                let bits = flags[i];
                obj.set(&k[0], &floats[f].to_variant());
                obj.set(&k[1], &floats[f + 1].to_variant());
                obj.set(&k[2], &(bits & ROW_ALIVE != 0).to_variant());
                obj.set(&k[3], &teams[i].to_variant());
                obj.set(&k[4], &positions[i].to_variant());
                obj.set(&k[5], &velocities[i].to_variant());
                obj.set(&k[6], &floats[f + 2].to_variant());
                obj.set(&k[7], &floats[f + 3].to_variant());
                obj.set(&k[8], &(bits & ROW_GROUNDED != 0).to_variant());
                obj.set(&k[9], &(bits & ROW_SLIDING != 0).to_variant());
                obj.set(&k[10], &(bits & ROW_WALL_RUNNING != 0).to_variant());
                obj.set(&k[11], &(bits & ROW_AIR_JUMP != 0).to_variant());
                obj.set(&k[12], &floats[f + 4].to_variant());
                marks[i] = true;
            }
            if turn[j * 3] != 0.0 {
                obj.set(&k[6], &turn[j * 3 + 1].to_variant());
                obj.set(&k[7], &turn[j * 3 + 2].to_variant());
                let f = i * ROW_FLOATS;
                turned[f + 2] = turn[j * 3 + 1];
                turned[f + 3] = turn[j * 3 + 2];
            }
            hops[j] = u8::from(teleported(arr3(&positions[i]), arr3(&last[j]), jump));
        }
        columns_of.bind().with_synced(|synced| *synced = marks);
        if turns {
            table.set(&floats_name, &columns.to_variant());
        }
        out
    }

    /// Whether [method setup_views] writes a turned view into the table's `floats` too: true. A
    /// library without this method leaves that write to its caller.
    #[func]
    fn turns_rows(&self) -> bool {
        crate::calls::hit("GSSimBotContacts.turns_rows");
        true
    }

    /// The brain steps of FC's per-bot setup still to take, for the bots [param ids] at table
    /// [param rows] (the last fill's), with input bits [param flags] (1: a brain or world not the
    /// one last planned, 2: settings that sync every tick): per bot 1 to register its brain, 2 to
    /// sync its settings, 4 to assign its role (on its row's team, above 0, while [param objective]
    /// is on). [param epoch] is the world's, bumped whenever a brain or role may have gone, and
    /// [param revision] the game settings'. Empty, with nothing remembered, when the arrays do not
    /// match or a row is out of the table (`gs_sim_contacts::plan`).
    #[func]
    pub(crate) fn setup_plan(
        &mut self,
        ids: PackedInt32Array,
        rows: PackedInt32Array,
        flags: PackedByteArray,
        epoch: i64,
        revision: i64,
        objective: bool,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimBotContacts.setup_plan");
        let n = ids.len();
        let teams = self.teams.as_slice();
        let rows = rows.as_slice();
        if rows.len() != n || rows.iter().any(|&r| r < 0 || r as usize >= teams.len()) {
            return PackedByteArray::new();
        }
        self.plan_teams.clear();
        self.plan_teams
            .extend(rows.iter().map(|&r| teams[r as usize]));
        let mut out = PackedByteArray::new();
        out.resize(n);
        let keys = Keys {
            epoch,
            revision,
            objective,
        };
        if !self.plan.step(
            ids.as_slice(),
            &self.plan_teams,
            flags.as_slice(),
            keys,
            out.as_mut_slice(),
        ) {
            return PackedByteArray::new();
        }
        out
    }

    /// [method fill_resident]'s rows kept as they were and rows worked out, over every call.
    #[func]
    fn resident_counts(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimBotContacts.resident_counts");
        PackedInt64Array::from(&[self.resident.reused as i64, self.resident.written as i64][..])
    }

    /// Floats per [method floats] row.
    #[func]
    fn row_floats(&self) -> i64 {
        crate::calls::hit("GSSimBotContacts.row_floats");
        ROW_FLOATS as i64
    }

    /// The last [method fill_table]'s velocities.
    #[func]
    pub(crate) fn velocities(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotContacts.velocities");
        self.velocities.clone()
    }

    /// The last [method fill_table]'s floats, [method row_floats] per row.
    #[func]
    pub(crate) fn floats(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotContacts.floats");
        self.floats.clone()
    }

    /// The last [method fill_table]'s flag bits per row.
    #[func]
    pub(crate) fn flags(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotContacts.flags");
        self.flags.clone()
    }

    /// The index of style class [param name] for [method fill_arms], the same for the same name.
    #[func]
    fn intern_class(&mut self, name: StringName) -> i64 {
        crate::calls::hit("GSSimBotContacts.intern_class");
        self.class_index(name)
    }

    /// Writes each of [param contacts]' weapon in hand, as the script's `_weapon_of` does:
    /// `weapon_class` is the [method intern_class] name at [param classes] (negative: `&""`) and
    /// `magazine` is `rounds / size` as f64 from [param rounds] (two ints per contact: the slot's
    /// rounds, the definition's magazine size), -1 with no weapon or no magazine. With
    /// [param changed_only], a contact is written only when it differs from what this object last
    /// wrote to the same object in the same place; pass false after anything else wrote them.
    /// False when the arrays do not match the contacts, a class was never interned or a contact
    /// is not an object.
    #[func]
    fn fill_arms(
        &mut self,
        contacts: VarArray,
        classes: PackedInt32Array,
        rounds: PackedInt64Array,
        changed_only: bool,
    ) -> bool {
        crate::calls::hit("GSSimBotContacts.fill_arms");
        let n = contacts.len();
        let (cl, ro) = (classes.as_slice(), rounds.as_slice());
        if cl.len() != n
            || ro.len() != n * 2
            || cl.iter().any(|&c| c as i64 >= self.classes.len() as i64)
        {
            self.arms_kept.clear();
            return false;
        }
        let arms: Vec<Arms> = cl
            .iter()
            .enumerate()
            .map(|(i, &class)| Arms {
                class,
                rounds: ro[i * 2],
                size: ro[i * 2 + 1],
            })
            .collect();
        self.write_arms(&contacts, &arms, changed_only)
    }

    /// Drops what [method fill_changed] remembers writing and what [method setup_plan] asked, so
    /// their next calls write every field and ask every step.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimBotContacts.forget");
        self.kept.clear();
        self.plan.forget();
    }

    /// The last [method fill]'s aim points (`position + UP * aim`).
    #[func]
    pub(crate) fn points(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotContacts.points");
        self.points.clone()
    }

    /// The last [method fill]'s eye points (`position + UP * eye`).
    #[func]
    pub(crate) fn eyes(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotContacts.eyes");
        self.eyes.clone()
    }

    /// The last [method fill]'s positions.
    #[func]
    pub(crate) fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotContacts.positions");
        self.positions.clone()
    }

    /// The last [method fill]'s teams (`PackedInt32Array`, as the rows take them).
    #[func]
    pub(crate) fn teams(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotContacts.teams");
        self.teams.clone()
    }

    /// The last [method fill]'s alive flags (1 or 0).
    #[func]
    pub(crate) fn alive(&self) -> PackedByteArray {
        crate::calls::hit("GSSimBotContacts.alive");
        self.alive.clone()
    }

    /// Reads the last [method fill_table]'s rows (their player ids [param ids], in order): with
    /// [param tiers], the think tiers' rows ([method tier_eyes] and [method tier_looks] of the live
    /// rows not in [param bots], [method tier_ids] and [method tier_at] of the live ones in it);
    /// with [param near_cell] above 0, the live rows by ground cell of that side ([method
    /// near_keys], [method near_starts], [method near_rows]). Unasked ones come back empty. The
    /// same values and order as FC's script `tier_rows` and `_near_refresh`. Returns all seven in
    /// one array, in that order (one call a tick instead of eight); empty when [param ids] is not
    /// one per row.
    #[func]
    pub(crate) fn world_rows(
        &mut self,
        ids: PackedInt64Array,
        bots: PackedInt64Array,
        tiers: bool,
        near_cell: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimBotContacts.world_rows");
        let positions: Vec<[f32; 3]> = self.positions.as_slice().iter().map(arr3).collect();
        let eyes: Vec<[f32; 3]> = self.eyes.as_slice().iter().map(arr3).collect();
        let t = Table {
            ids: ids.as_slice(),
            flags: self.flags.as_slice(),
            positions: &positions,
            eyes: &eyes,
            floats: self.floats.as_slice(),
        };
        self.tiers = TierRows::default();
        self.near = Near::default();
        if t.size().is_none() {
            return VarArray::new();
        }
        if tiers {
            let mut sorted = bots.as_slice().to_vec();
            sorted.sort_unstable();
            tier_rows(&t, &sorted, &mut self.tiers);
        }
        if near_cell > 0.0 {
            near_cells(&t, near_cell, &mut self.near);
        }
        let rows = [
            self.tier_eyes().to_variant(),
            self.tier_looks().to_variant(),
            self.tier_ids().to_variant(),
            self.tier_at().to_variant(),
            self.near_keys().to_variant(),
            self.near_starts().to_variant(),
            self.near_rows().to_variant(),
        ];
        VarArray::from(&rows[..])
    }

    /// The last [method world_rows]' live people's eyes.
    #[func]
    fn tier_eyes(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotContacts.tier_eyes");
        packed3(&self.tiers.eyes)
    }

    /// The last [method world_rows]' live people's view directions.
    #[func]
    fn tier_looks(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotContacts.tier_looks");
        packed3(&self.tiers.looks)
    }

    /// The last [method world_rows]' live bots' ids.
    #[func]
    fn tier_ids(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotContacts.tier_ids");
        self.tiers.ids.iter().map(|&id| id as i32).collect()
    }

    /// The last [method world_rows]' live bots' positions.
    #[func]
    fn tier_at(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotContacts.tier_at");
        packed3(&self.tiers.at)
    }

    /// The last [method world_rows]' near cells' keys, in the order a row first fell in them.
    #[func]
    fn near_keys(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimBotContacts.near_keys");
        PackedInt64Array::from(self.near.keys.as_slice())
    }

    /// Where each near cell's rows start in [method near_rows], and one past the last.
    #[func]
    fn near_starts(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotContacts.near_starts");
        PackedInt32Array::from(self.near.starts.as_slice())
    }

    /// The near cells' rows, cell after cell.
    #[func]
    fn near_rows(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotContacts.near_rows");
        PackedInt32Array::from(self.near.rows.as_slice())
    }
}

impl GSSimBotContacts {
    /// [method fill_resident] on joined records: the resident table brought to them, and only the
    /// rows it worked out written into the getters' columns (all of them when the row count moved).
    fn update_resident(
        &mut self,
        records: &[f64],
        eye: f64,
        aim: f64,
        launch_enabled: bool,
    ) -> i64 {
        self.kept.clear();
        let had = self.positions.len();
        let Some(wrote) = self.resident.update(records, eye, aim, launch_enabled) else {
            return -1;
        };
        // Every other fill forgets the kept rows, so an update that wrote none and kept the count
        // leaves the getters' columns as they are.
        let resident = std::mem::take(&mut self.resident);
        if !self.columns_resident || had != resident.columns().len() {
            self.take_columns(resident.columns());
        } else if wrote > 0 {
            self.take_rows(resident.columns(), resident.written_rows());
        }
        self.resident = resident;
        wrote as i64
    }

    /// Writes `rows` of `cols` into the packed getters, which hold `cols`' row count.
    fn take_rows(&mut self, cols: &Columns, rows: &[usize]) {
        let points = self.points.as_mut_slice();
        let eyes = self.eyes.as_mut_slice();
        let positions = self.positions.as_mut_slice();
        let velocities = self.velocities.as_mut_slice();
        let teams = self.teams.as_mut_slice();
        let alive = self.alive.as_mut_slice();
        let floats = self.floats.as_mut_slice();
        let flags = self.flags.as_mut_slice();
        for &i in rows {
            points[i] = vec3(cols.points[i]);
            eyes[i] = vec3(cols.eyes[i]);
            positions[i] = vec3(cols.positions[i]);
            velocities[i] = vec3(cols.velocities[i]);
            teams[i] = cols.teams[i];
            alive[i] = cols.alive[i];
            floats[i * ROW_FLOATS..(i + 1) * ROW_FLOATS]
                .copy_from_slice(&cols.floats[i * ROW_FLOATS..(i + 1) * ROW_FLOATS]);
            flags[i] = cols.flags[i];
        }
    }

    /// Hands `cols` to the packed getters.
    fn take_columns(&mut self, cols: &Columns) {
        self.columns_resident = true;
        self.points = packed3(&cols.points);
        self.eyes = packed3(&cols.eyes);
        self.positions = packed3(&cols.positions);
        self.velocities = packed3(&cols.velocities);
        self.teams = PackedInt32Array::from(cols.teams.as_slice());
        self.alive = PackedByteArray::from(cols.alive.as_slice());
        self.floats = PackedFloat64Array::from(cols.floats.as_slice());
        self.flags = PackedInt32Array::from(cols.flags.as_slice());
    }

    fn write(
        &mut self,
        contacts: &VarArray,
        records: &PackedFloat64Array,
        eye: f64,
        aim: f64,
        launch_enabled: bool,
        changed_only: bool,
    ) -> bool {
        self.resident.forget();
        self.columns_resident = false;
        let n = contacts.len();
        let r = records.as_slice();
        if r.len() != n * STRIDE {
            self.kept.clear();
            return false;
        }
        if self.names.is_empty() {
            self.names = FIELDS.iter().map(|f| StringName::from(*f)).collect();
        }
        let (mut points, mut eyes, mut positions) = (
            Vec::with_capacity(n),
            Vec::with_capacity(n),
            Vec::with_capacity(n),
        );
        let (mut teams, mut alive) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let mut kept = Vec::with_capacity(n);
        for (i, rec) in r.as_chunks::<STRIDE>().0.iter().enumerate() {
            let Ok(mut obj) = contacts.at(i).try_to::<Gd<Object>>() else {
                self.kept.clear();
                return false;
            };
            let c = contact(rec, launch_enabled);
            let now = Stable::of(&c, eye, aim);
            let id = obj.instance_id();
            let before = self
                .kept
                .get(i)
                .filter(|(was, _)| changed_only && *was == id)
                .map(|(_, s)| s);
            let mask = now.changed(before);
            let k = &self.names;
            let kept_values = [
                eye.to_variant(),
                aim.to_variant(),
                c.alive.to_variant(),
                c.team.to_variant(),
                c.grounded.to_variant(),
                c.sliding.to_variant(),
                c.wall_running.to_variant(),
                c.air_jump_ready.to_variant(),
                c.health.to_variant(),
            ];
            // FIELDS order: the kept fields before position (0..4), the moving ones, then the rest.
            for (j, &f) in KEPT.iter().enumerate().take(4) {
                if mask & (1 << j) != 0 {
                    obj.set(&k[f], &kept_values[j]);
                }
            }
            obj.set(&k[4], &vec3(c.position).to_variant());
            obj.set(&k[5], &vec3(c.velocity).to_variant());
            obj.set(&k[6], &c.view_yaw.to_variant());
            obj.set(&k[7], &c.view_pitch.to_variant());
            for (j, &f) in KEPT.iter().enumerate().skip(4) {
                if mask & (1 << j) != 0 {
                    obj.set(&k[f], &kept_values[j]);
                }
            }
            kept.push((id, now));
            points.push(vec3(lift(c.position, aim)));
            eyes.push(vec3(lift(c.position, eye)));
            positions.push(vec3(c.position));
            teams.push(c.team as i32);
            alive.push(u8::from(c.alive));
        }
        self.kept = kept;
        self.points = PackedVector3Array::from(points.as_slice());
        self.eyes = PackedVector3Array::from(eyes.as_slice());
        self.positions = PackedVector3Array::from(positions.as_slice());
        self.teams = PackedInt32Array::from(teams.as_slice());
        self.alive = PackedByteArray::from(alive.as_slice());
        true
    }
}
