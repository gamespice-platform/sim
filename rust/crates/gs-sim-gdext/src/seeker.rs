//! `GSSimSeeker`: the lock a guided launcher builds and the triggers of directional mines, each one call a tick.

use std::collections::HashMap;

use godot::prelude::*;
use gs_sim_weapon::homing::{Lock, cone_pick};

use crate::player_state::GSSimPlayerState;

fn points_of(points: &PackedVector3Array) -> Vec<[f32; 3]> {
    points.as_slice().iter().map(|v| [v.x, v.y, v.z]).collect()
}

/// One player of the resident table, as a mine senses it.
pub(crate) struct Sensed {
    pub id: i64,
    pub team: i64,
    pub alive: bool,
    pub position: [f64; 3],
}

/// Everyone on the resident table.
pub(crate) fn sensed(state: &Gd<GSSimPlayerState>) -> Vec<Sensed> {
    let table = state.bind();
    let motor = table.motor.as_ref().map(|m| m.bind());
    let states = table.states();
    let mut out = Vec::new();
    for &row in states.roster() {
        let cols = motor
            .as_ref()
            .and_then(|m| m.resident_cols(m.keyed_slot(row)));
        if let Some(s) = states.sense(row, cols) {
            out.push(Sensed {
                id: s.id,
                team: s.team,
                alive: s.alive,
                position: s.position,
            });
        }
    }
    out
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSeeker {
    locks: HashMap<i64, Lock>,
}

#[godot_api]
impl GSSimSeeker {
    /// One tick of [param shooter]'s lock: the mark of [param ids] nearest the middle of its cone, counted while it
    /// stays the same one. The id once it has been held [param need] ticks, else -1. Walls are not looked at here: the
    /// caller leaves out who cannot be seen, or checks the one id it gets back.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn lock(
        &mut self,
        shooter: i64,
        from: Vector3,
        forward: Vector3,
        cos_half: f64,
        range: f64,
        points: PackedVector3Array,
        ids: PackedInt64Array,
        need: i64,
    ) -> i64 {
        crate::calls::hit("GSSimSeeker.lock");
        let pick = cone_pick(
            [from.x, from.y, from.z],
            [forward.x, forward.y, forward.z],
            cos_half,
            range,
            &points_of(&points),
        );
        let lock = self.locks.entry(shooter).or_default();
        lock.step(pick.and_then(|i| ids.get(i)));
        lock.locked(need).unwrap_or(-1)
    }

    /// Who [param shooter] is locking onto, or -1.
    #[func]
    fn mark(&self, shooter: i64) -> i64 {
        crate::calls::hit("GSSimSeeker.mark");
        self.locks.get(&shooter).and_then(|l| l.mark).unwrap_or(-1)
    }

    /// How far the lock has come, 0 to 1, for the HUD.
    #[func]
    pub(crate) fn progress(&self, shooter: i64, need: i64) -> f64 {
        crate::calls::hit("GSSimSeeker.progress");
        let ticks = self.locks.get(&shooter).map_or(0, |l| l.ticks);
        (ticks as f64 / need.max(1) as f64).min(1.0)
    }

    #[func]
    pub(crate) fn forget(&mut self, shooter: i64) {
        crate::calls::hit("GSSimSeeker.forget");
        self.locks.remove(&shooter);
    }

    /// The directional mines that go off this tick: `[mine, victim]` index pairs for every mine with one of
    /// [param points] inside its cone.
    #[func]
    fn trips(
        &self,
        mines: PackedVector3Array,
        facings: PackedVector3Array,
        cos_half: f64,
        range: f64,
        points: PackedVector3Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimSeeker.trips");
        let points = points_of(&points);
        let mut out: Vec<i32> = Vec::new();
        for (i, (at, facing)) in mines.as_slice().iter().zip(facings.as_slice()).enumerate() {
            let at = [at.x, at.y, at.z];
            let facing = [facing.x, facing.y, facing.z];
            if let Some(victim) = cone_pick(at, facing, cos_half, range, &points) {
                out.extend([i as i32, victim as i32]);
            }
        }
        PackedInt32Array::from(out.as_slice())
    }

    /// [method trips] off the server's resident player table: `[mine, victim id]` pairs for every living player inside a
    /// mine's cone, leaving out its owner and, with a side, the owner's side. Points are the feet raised by [param lift].
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn trips_table(
        &self,
        mines: PackedVector3Array,
        facings: PackedVector3Array,
        owners: PackedInt64Array,
        teams: PackedInt64Array,
        cos_half: f64,
        range: f64,
        state: Gd<GSSimPlayerState>,
        lift: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimSeeker.trips_table");
        let mut out: Vec<i64> = Vec::new();
        for s in sensed(&state) {
            if !s.alive {
                continue;
            }
            let p = s.position;
            let point = [p[0] as f32, (p[1] + lift) as f32, p[2] as f32];
            let cones = mines.as_slice().iter().zip(facings.as_slice());
            for (i, (at, facing)) in cones.enumerate() {
                let own = owners.get(i) == Some(s.id);
                let side = teams.get(i).unwrap_or(0);
                if own || (side > 0 && side == s.team) {
                    continue;
                }
                let at = [at.x, at.y, at.z];
                let facing = [facing.x, facing.y, facing.z];
                if cone_pick(at, facing, cos_half, range, &[point]).is_some() {
                    out.extend([i as i64, s.id]);
                }
            }
        }
        PackedInt64Array::from(out.as_slice())
    }
}
