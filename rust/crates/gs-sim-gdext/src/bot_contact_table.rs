//! Packed contacts are published once per tick. Only contacts a reader actually asks for
//! are written onto their persistent views. Several brains can ask for a row at once.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use crate::names::{names, read, write};
use godot::prelude::*;

names!(Keys {
    version,
    views,
    ids,
    positions,
    velocities,
    floats,
    teams,
    flags,
    points,
    eyes,
    alive,
    id,
    eye_height,
    aim_height,
    team,
    position,
    velocity,
    view_yaw,
    view_pitch,
    grounded,
    sliding,
    wall_running,
    air_jump_ready,
    health
});
thread_local! { static KEYS: Keys = Keys::default(); }

#[derive(Default)]
struct Index {
    ids: PackedInt64Array,
    by_id: HashMap<i64, usize>,
    synced: Vec<bool>,
    all: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotContactTable {
    index: Mutex<Index>,
    base: Base<RefCounted>,
}

type Table = Gd<GSSimBotContactTable>;

#[godot_api]
impl GSSimBotContactTable {
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    pub(crate) fn take(
        mut this: Table,
        version: i64,
        views: VarArray,
        ids: PackedInt64Array,
        positions: PackedVector3Array,
        velocities: PackedVector3Array,
        floats: PackedFloat64Array,
        teams: PackedInt32Array,
        flags: PackedInt32Array,
        points: PackedVector3Array,
        eyes: PackedVector3Array,
        alive: PackedByteArray,
    ) {
        let bound = this.clone();
        let table = bound.bind();
        let mut index = table.index.lock().unwrap_or_else(PoisonError::into_inner);
        if index.ids != ids {
            index.by_id.clear();
            for (row, &id) in ids.as_slice().iter().enumerate() {
                index.by_id.insert(id, row);
            }
            index.ids = ids.clone();
        }
        index.synced.resize(ids.len(), false);
        index.synced.fill(false);
        index.all = ids.is_empty();
        KEYS.with(|k| {
            write(&mut this, &k.version, version);
            write(&mut this, &k.views, views);
            write(&mut this, &k.ids, ids);
            write(&mut this, &k.positions, positions);
            write(&mut this, &k.velocities, velocities);
            write(&mut this, &k.floats, floats);
            write(&mut this, &k.teams, teams);
            write(&mut this, &k.flags, flags);
            write(&mut this, &k.points, points);
            write(&mut this, &k.eyes, eyes);
            write(&mut this, &k.alive, alive);
        });
    }

    /// Runs `f` on the rows' "view already written" marks, under the views' lock.
    pub(crate) fn with_synced<T>(&self, f: impl FnOnce(&mut Vec<bool>) -> T) -> T {
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut index.synced)
    }

    #[func]
    fn reset_index(&self) {
        crate::calls::hit("GSSimBotContactTable.reset_index");
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        index.ids.clear();
        index.by_id.clear();
        index.synced.clear();
        index.all = true;
    }

    #[func]
    fn add_index(&self, id: i64) {
        crate::calls::hit("GSSimBotContactTable.add_index");
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        let row = index.ids.len();
        index.ids.push(id);
        index.by_id.insert(id, row);
        index.synced.push(true);
    }

    #[func]
    pub(crate) fn row_of(&self, id: i64) -> i64 {
        crate::calls::hit("GSSimBotContactTable.row_of");
        let index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        index.by_id.get(&id).map_or(-1, |&row| row as i64)
    }

    #[func(gd_self)]
    pub(crate) fn contact(this: Table, row: i64) -> Option<Gd<Object>> {
        view(&this, usize::try_from(row).ok()?)
    }

    #[func(gd_self)]
    pub(crate) fn contact_by_id(this: Table, id: i64) -> Option<Gd<Object>> {
        let row = this.bind().row_of(id);
        view(&this, usize::try_from(row).ok()?)
    }

    #[func(gd_self)]
    pub(crate) fn contacts(this: Table) -> VarArray {
        let table = this.bind();
        let mut index = table.index.lock().unwrap_or_else(PoisonError::into_inner);
        KEYS.with(|k| {
            let views: VarArray = read(&this, &k.views);
            if !index.all {
                let columns = Columns::read(&this, k);
                for (row, synced) in index.synced.iter_mut().enumerate() {
                    if !*synced && let Some(mut contact) = object_at(&views, row) {
                        *synced = columns.apply(&mut contact, row, k);
                    }
                }
                index.all = index.synced.iter().all(|&set| set);
            }
            views
        })
    }

    #[func(gd_self)]
    pub(crate) fn live_enemy(this: Table, row: i64, me: Gd<Object>) -> bool {
        KEYS.with(|k| {
            let Ok(i) = usize::try_from(row) else {
                return false;
            };
            let ids: PackedInt64Array = read(&this, &k.ids);
            let flags: PackedInt32Array = read(&this, &k.flags);
            let teams: PackedInt32Array = read(&this, &k.teams);
            if flags.get(i).unwrap_or(0) & 1 == 0 || ids.get(i) == Some(read(&me, &k.id)) {
                return false;
            }
            let ours: i64 = read(&me, &k.team);
            let other = teams.get(i).unwrap_or(0);
            ours == 0 || other == 0 || ours != i64::from(other)
        })
    }
}

fn object_at(views: &VarArray, row: usize) -> Option<Gd<Object>> {
    views.get(row)?.try_to().ok()
}

fn view(table: &Table, row: usize) -> Option<Gd<Object>> {
    let bound = table.bind();
    let mut index = bound.index.lock().unwrap_or_else(PoisonError::into_inner);
    KEYS.with(|k| {
        let views: VarArray = read(table, &k.views);
        let mut contact = object_at(&views, row)?;
        let synced = index.synced.get_mut(row)?;
        if !*synced {
            *synced = Columns::read(table, k).apply(&mut contact, row, k);
        }
        Some(contact)
    })
}

struct Columns {
    ids: PackedInt64Array,
    flags: PackedInt32Array,
    teams: PackedInt32Array,
    positions: PackedVector3Array,
    velocities: PackedVector3Array,
    floats: PackedFloat64Array,
}

impl Columns {
    fn read(table: &Table, k: &Keys) -> Self {
        Self {
            ids: read(table, &k.ids),
            flags: read(table, &k.flags),
            teams: read(table, &k.teams),
            positions: read(table, &k.positions),
            velocities: read(table, &k.velocities),
            floats: read(table, &k.floats),
        }
    }

    fn apply(&self, view: &mut Gd<Object>, row: usize, k: &Keys) -> bool {
        let (Some(id), Some(bits), Some(team), Some(at), Some(velocity), Some(values)) = (
            self.ids.get(row),
            self.flags.get(row),
            self.teams.get(row),
            self.positions.get(row),
            self.velocities.get(row),
            self.floats.as_slice().get(row * 5..row * 5 + 5),
        ) else {
            return false;
        };
        write(view, &k.id, id);
        write(view, &k.eye_height, values[0]);
        write(view, &k.aim_height, values[1]);
        write(view, &k.alive, bits & 1 != 0);
        write(view, &k.team, team);
        write(view, &k.position, at);
        write(view, &k.velocity, velocity);
        write(view, &k.view_yaw, values[2]);
        write(view, &k.view_pitch, values[3]);
        write(view, &k.grounded, bits & 2 != 0);
        write(view, &k.sliding, bits & 4 != 0);
        write(view, &k.wall_running, bits & 8 != 0);
        write(view, &k.air_jump_ready, bits & 16 != 0);
        write(view, &k.health, values[4]);
        true
    }
}
