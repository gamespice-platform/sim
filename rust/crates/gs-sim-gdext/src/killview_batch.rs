//! `GSSimKillViewBatch`: the kill-cam rows of every player due this tick, in one call, from state that already lives here.
//!
//! Position, velocity, mode and crouch come from the player's resident motor row, a lent weapon's cone from its loan
//! (both through `GSSimPlayerState`); the held weapon, ammo, shot, hit and recoil values and the body's sizes are
//! written on change ([method write]). Each row goes into the player's own `GSSimKillViewTrack`, the bits
//! `GSKillViewRing.record` stores from the script's eye and aux floats.

use crate::killview::{AUX, GSSimKillViewTrack, row_head};
use crate::killview_roster::Watched;
use crate::player_state::GSSimPlayerState;
use crate::roster_tick::is;
use godot::prelude::*;
use gs_sim_hold::euler_yxz;
use gs_sim_math::Vec3;
use gs_sim_motor::cols::YAW;
use gs_sim_players::state::ALIVE;
use gs_sim_players::table::{COL_CROUCH, COL_MODE, COL_POSITION, COL_VELOCITY};
use gs_sim_weapon::{Posture, loans::Loan, spread_with};
use std::f64::consts::PI;

/// Floats of [method GSSimKillViewBatch.write]: aux 0..11 (spread, flags' ground and crouch bits and speed ignored),
/// then fov, stand height, crouch height, radius.
const HELD: usize = AUX + 4;
/// Floats per row of [method GSSimKillViewBatch.record]: handle, yaw, pitch, spread.
const ROW: usize = 4;
/// Floats per row of [method GSSimKillViewBatch.record_told]: handle, spread.
const ROW_TOLD: usize = 2;
const SPREAD: usize = 6;
const FLAGS: usize = 10;
const SPEED: usize = 11;
const GROUNDED: f32 = 1.0;
const CROUCHED: f32 = 2.0;

pub(crate) struct Eye {
    track: Gd<GSSimKillViewTrack>,
    slot: usize,
    aux: [f32; AUX],
    /// fov, stand height, crouch height, radius; `None` until written.
    body: Option<[f64; 4]>,
    /// The objects [method GSSimKillViewBatch.take] reads him from.
    pub(crate) watched: Option<Watched>,
}

/// One server's players; [method setup] names the state table and the ground mode first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillViewBatch {
    state: Option<Gd<GSSimPlayerState>>,
    ground: i64,
    eyes: Vec<Option<Eye>>,
    /// What the last [method take] stored, and of those the ones along a told view.
    pub(crate) took: Vector2i,
}

#[godot_api]
impl GSSimKillViewBatch {
    /// The layout level: callers check it, as [method write]'s and [method record]'s rows are theirs to build.
    #[constant]
    const API: i64 = 1;

    /// Reads players from [param state]; [param ground] is `GSFpsState.Mode.GROUND`. Drops every tracked player.
    #[func]
    fn setup(&mut self, state: Gd<GSSimPlayerState>, ground: i64) {
        crate::calls::hit("GSSimKillViewBatch.setup");
        self.state = Some(state);
        self.ground = ground;
        self.eyes.clear();
    }

    /// Records state table row [param slot] into [param track] from now on: the handle, or -1 for a slot below 0.
    #[func]
    fn track(&mut self, track: Gd<GSSimKillViewTrack>, slot: i64) -> i64 {
        crate::calls::hit("GSSimKillViewBatch.track");
        let Ok(slot) = usize::try_from(slot) else {
            return -1;
        };
        let eye = Some(Eye {
            track,
            slot,
            aux: [0.0; AUX],
            body: None,
            watched: None,
        });
        let at = match self.eyes.iter().position(Option::is_none) {
            Some(free) => {
                self.eyes[free] = eye;
                free
            }
            None => {
                self.eyes.push(eye);
                self.eyes.len() - 1
            }
        };
        at as i64
    }

    /// The ids of the living players whose turn it is, in roster order: `id mod turns == turn`, everybody at 1 or less.
    #[func]
    fn due(&self, turns: i64, turn: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimKillViewBatch.due");
        self.living(turns, turn).iter().map(|&(id, _)| id).collect()
    }

    /// Forgets [param handle]; it may be handed out again.
    #[func]
    fn untrack(&mut self, handle: i64) {
        crate::calls::hit("GSSimKillViewBatch.untrack");
        if let Some(eye) = at_mut(&mut self.eyes, handle) {
            *eye = None;
        }
    }

    /// [param handle]'s values that changed: 12 aux floats, then fov, stand height, crouch height and radius. The aux
    /// spread and speed are ignored and the flags hold the signed-recoil bit alone. False when it is not tracked.
    #[func]
    fn write(&mut self, handle: i64, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimKillViewBatch.write");
        let Some(Some(eye)) = at_mut(&mut self.eyes, handle) else {
            return false;
        };
        let row = row.as_slice();
        if row.len() != HELD {
            return false;
        }
        for (out, v) in eye.aux.iter_mut().zip(row) {
            *out = *v as f32;
        }
        eye.body = Some([row[AUX], row[AUX + 1], row[AUX + 2], row[AUX + 3]]);
        true
    }

    /// Stores one sample at [param time] per row of [param rows] (handle, yaw, pitch and the cone, -1 where the
    /// weapon's state is lent here). Returns the row numbers it left for the script: a player with no synced motor
    /// row, or a cone only the script knows.
    #[func]
    fn record(&mut self, time: f64, cursor: Vector2, rows: PackedFloat64Array) -> PackedInt32Array {
        crate::calls::hit("GSSimKillViewBatch.record");
        let rows = rows.as_slice().as_chunks::<ROW>().0;
        let told = rows.iter().map(|row| (row[0] as i64, row[3]));
        self.store(time, cursor, told, |i, _, _, _| {
            Some([rows[i][1], rows[i][2]])
        })
    }

    /// [method record] for rows of handle and cone: the view is the motor row's yaw and the pitch told for [param tick]
    /// (`GSSimPlayerState.tell_pitches`). A player told none is left too.
    #[func]
    fn record_told(
        &mut self,
        time: f64,
        cursor: Vector2,
        tick: i64,
        rows: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimKillViewBatch.record_told");
        let rows = rows.as_slice().as_chunks::<ROW_TOLD>().0;
        let told = rows.iter().map(|row| (row[0] as i64, row[1]));
        self.store(time, cursor, told, |_, state, slot, cols| {
            told_view(state, slot, tick, cols)
        })
    }
}

impl GSSimKillViewBatch {
    pub(crate) fn eye_mut(&mut self, handle: i64) -> Option<&mut Eye> {
        at_mut(&mut self.eyes, handle)?.as_mut()
    }

    pub(crate) fn table_id(&self) -> Option<InstanceId> {
        self.state.as_ref().map(|s| s.instance_id())
    }

    /// The handle and objects of the player in state table row `slot` recorded into `track`.
    pub(crate) fn watched_at(&self, slot: usize, track: &Variant) -> Option<(i64, &Watched)> {
        self.eyes.iter().enumerate().find_map(|(handle, eye)| {
            let eye = eye.as_ref()?;
            let his = eye.slot == slot && is(track, eye.track.instance_id());
            his.then_some((handle as i64, eye.watched.as_ref()?))
        })
    }

    /// The id and row of the living players whose turn it is, in roster order ([method due]).
    pub(crate) fn living(&self, turns: i64, turn: i64) -> Vec<(i64, usize)> {
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        let table = state.bind();
        let states = table.states();
        let rows = states.roster().iter().filter_map(|&slot| {
            let id = states.id(slot)?;
            let up = states.cols(slot)?[ALIVE] != 0.0;
            (up && (turns <= 1 || id.rem_euclid(turns) == turn)).then_some((id, slot))
        });
        rows.collect()
    }

    /// One sample per (handle, cone) of `rows`, seen along `view(row number, state, slot, motor row)`'s yaw and pitch.
    /// The row numbers it could not take.
    pub(crate) fn store(
        &mut self,
        time: f64,
        cursor: Vector2,
        rows: impl Iterator<Item = (i64, f64)>,
        view: impl Fn(usize, &GSSimPlayerState, usize, &[f64]) -> Option<[f64; 2]>,
    ) -> PackedInt32Array {
        let Some(state) = self.state.as_mut() else {
            return (0..rows.count() as i32).collect();
        };
        let mut left = PackedInt32Array::new();
        let mut state = state.bind_mut();
        let motor = state.motor.clone();
        let motor = motor.as_ref().map(|m| m.bind());
        for (i, (handle, cone)) in rows.enumerate() {
            let taken = at_mut(&mut self.eyes, handle)
                .and_then(Option::as_mut)
                .and_then(|eye| {
                    let body = eye.body?;
                    let motor = motor.as_ref()?;
                    let cols = motor.resident_cols(motor.keyed_slot(eye.slot))?;
                    let [yaw, pitch] = view(i, &state, eye.slot, cols)?;
                    let cone = if cone >= 0.0 {
                        cone
                    } else {
                        lent_cone(state.loans.get_mut(eye.slot)?)?
                    };
                    let seen = Seen::of(cols, &body, self.ground)?;
                    let mut aux = eye.aux;
                    aux[SPREAD] = cone as f32;
                    aux[FLAGS] += seen.flags;
                    aux[SPEED] = seen.speed;
                    let head = row_head(
                        eye_basis(yaw, pitch),
                        seen.eye,
                        body[0],
                        [cursor.x, cursor.y],
                    );
                    eye.track.bind_mut().ring.push(time, &head, &aux);
                    Some(())
                });
            if taken.is_none() {
                left.push(i as i32);
            }
        }
        left
    }
}

/// The motor row's yaw and the pitch told for `tick`.
pub(crate) fn told_view(
    state: &GSSimPlayerState,
    slot: usize,
    tick: i64,
    cols: &[f64],
) -> Option<[f64; 2]> {
    Some([*cols.get(YAW)?, state.views.pitch(slot, tick)?])
}

fn at_mut(eyes: &mut [Option<Eye>], handle: i64) -> Option<&mut Option<Eye>> {
    eyes.get_mut(usize::try_from(handle).ok()?)
}

/// `GSWeaponHitscan.spread_now` of a lent state, without taking it back: the settled cone after a rested tick, else the
/// last one a tick computed. `None` when no tick ran, as the script's own last value then stands.
fn lent_cone(loan: &Loan) -> Option<f64> {
    if loan.rested {
        return Some(spread_with(
            &loan.tuning,
            &Posture::SETTLED,
            &loan.frame,
            &loan.state,
        ));
    }
    loan.shown.filter(|cone| *cone >= 0.0)
}

/// `Basis.from_euler(Vector3(deg_to_rad(pitch), deg_to_rad(yaw), 0.0))`.
fn eye_basis(yaw: f64, pitch: f64) -> [Vec3; 3] {
    let rad = |d: f64| (d * (PI / 180.0)) as f32;
    euler_yxz(Vec3::new(rad(pitch), rad(yaw), 0.0))
}

/// What a motor row says of the view: `GSFpsMotor.eye_position`, the stance bits and `horizontal_speed()`.
struct Seen {
    eye: [f32; 3],
    flags: f32,
    speed: f32,
}

impl Seen {
    fn of(cols: &[f64], body: &[f64; 4], ground: i64) -> Option<Self> {
        let crouch = *cols.get(COL_CROUCH)?;
        let [_, stand, low, radius] = *body;
        let height = stand + (low - stand) * crouch.clamp(0.0, 1.0);
        let up = (height - radius * 0.5) as f32;
        let at = |i: usize| cols[COL_POSITION + i] as f32;
        let (vx, vz) = (cols[COL_VELOCITY] as f32, cols[COL_VELOCITY + 2] as f32);
        let mut flags = 0.0;
        if cols[COL_MODE] as i64 == ground {
            flags += GROUNDED;
        }
        if crouch > 0.001 {
            flags += CROUCHED;
        }
        Some(Self {
            eye: [at(0) + 0.0 * up, at(1) + up, at(2) + 0.0 * up],
            flags,
            speed: (vx * vx + vz * vz).sqrt(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_motor_row_gives_the_eye_the_stance_and_the_speed() {
        let mut cols = vec![0.0; COL_CROUCH + 1];
        cols[COL_POSITION] = 1.0;
        cols[COL_POSITION + 1] = 2.0;
        cols[COL_POSITION + 2] = 3.0;
        cols[COL_VELOCITY] = 3.0;
        cols[COL_VELOCITY + 1] = 9.0;
        cols[COL_VELOCITY + 2] = 4.0;
        cols[COL_MODE] = 1.0;
        cols[COL_CROUCH] = 0.5;
        let s = Seen::of(&cols, &[83.6, 2.0, 1.0, 0.5], 1).unwrap();
        assert_eq!(s.eye, [1.0, 3.25, 3.0]);
        assert_eq!((s.flags, s.speed), (GROUNDED + CROUCHED, 5.0));
        cols[COL_CROUCH] = 0.0;
        let s = Seen::of(&cols, &[83.6, 2.0, 1.0, 0.5], 0).unwrap();
        assert_eq!((s.eye[1], s.flags), (3.75, 0.0));
        assert!(Seen::of(&cols[..COL_CROUCH], &[0.0; 4], 0).is_none());
    }

    #[test]
    fn a_level_view_north_is_the_identity() {
        let b = eye_basis(0.0, 0.0);
        assert_eq!((b[0].x, b[1].y, b[2].z), (1.0, 1.0, 1.0));
        assert_eq!((b[0].z, b[1].z), (0.0, 0.0));
    }
}
