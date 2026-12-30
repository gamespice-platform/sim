//! `GSSimBotMind` roaming: walking the route the script was given, holding a goal's post, and
//! the hunt's nearest enemy (`gs_sim_brain::roam`). No engine calls: worker-safe.

use crate::bots::{GSSimBotSenses, Packed};
use crate::brain::{GSSimBotMind, gv, v3};
use godot::prelude::*;
use gs_sim_brain::act;
use gs_sim_brain::aim::View;
use gs_sim_brain::memory::NOWHERE;
use gs_sim_brain::num::Vec3;
use gs_sim_brain::roam::{Roam, nearest_enemy, roam};
use std::sync::Arc;

impl GSSimBotMind {
    /// The nearest living enemy to `here` among `bodies`, `NOWHERE` for none; `None` when they
    /// are not all there to read.
    pub(crate) fn prey_in(&self, bodies: &Packed, here: Vec3) -> Option<Vec3> {
        let t = &bodies.table;
        if bodies.positions.len() != t.ids.len() {
            return None;
        }
        let rows = t
            .ids
            .iter()
            .zip(&t.teams)
            .zip(&t.alive)
            .zip(&bodies.positions);
        let rows = rows.map(|(((&id, &team), &alive), &at)| (id, team as i64, alive, at));
        Some(nearest_enemy(self.me, here, rows))
    }

    /// [`Self::roam`]'s answer, `None` with nothing changed when the script must roam.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn roam_row(
        &mut self,
        mode: i64,
        eye: Vector3,
        here: Vector3,
        to: Vector3,
        face: Vector3,
        mut v: View,
        now: f64,
        dt: f64,
        glance: f64,
        mut counter: i64,
        turn: [f64; 3],
    ) -> Option<[f64; 6]> {
        let (dest, waypoint) = match mode {
            0 => (NOWHERE, v3(to)),
            1 | 2 => (v3(to), NOWHERE),
            _ => return None,
        };
        let what = roam(v3(here), dest, mode == 2, waypoint, |to| {
            self.step_to(v3(here), to)
        })?;
        let (steer, at, passed) = match what {
            Roam::Hold if v3(face) == NOWHERE => (act::mode::HOLD, (f64::NAN, 0.0), -1.0),
            Roam::Hold => (act::mode::HOLD, (face.x as f64, face.z as f64), -1.0),
            Roam::Walk(dir, n) => (act::mode::WALK, (dir.x as f64, dir.y as f64), n as f64),
        };
        let inp = act::Input {
            mode: steer,
            eye: v3(eye),
            at,
            now,
            dt,
            id: self.me.0,
            glance,
            turn,
            rate: 0.0,
        };
        let legs = act::step(
            &mut self.aim,
            &mut v,
            &mut self.glance,
            &mut counter,
            &inp,
            self.brain_key,
        )
        .unwrap_or_default();
        Some([
            v.yaw,
            v.pitch,
            counter as f64,
            legs.x as f64,
            legs.y as f64,
            passed,
        ])
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// The script's route: `_route_goal`, `_route` and `_route_rides`. Call it whenever the
    /// script asked for a route or passed a corner itself.
    #[func]
    pub(crate) fn road_load(
        &mut self,
        goal: Vector3,
        corners: PackedVector3Array,
        rides: PackedInt32Array,
    ) {
        crate::calls::hit("GSSimBotMind.road_load");
        let corners = corners.as_slice().iter().map(|&p| v3(p));
        self.road.load(v3(goal), corners, rides.as_slice());
    }

    /// `GSBotBrain._roam` after its pickups, with the turn, on [`Self::road_load`]'s route.
    /// `mode` 0 walks to the waypoint `to`, 1 holds at the goal `to` facing `face`
    /// (`Vector3.INF`: none) or walks there, 2 always walks to the goal. The body is the one
    /// [`Self::set_rules`] named; the rest is as in [`Self::steer_step`]. Returns yaw, pitch,
    /// the counter, the legs x y and the corners passed (-1: it holds), or an empty array with
    /// nothing changed when the script must pick a waypoint, ask for a route or take a ride.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn roam(
        &mut self,
        mode: i64,
        eye: Vector3,
        here: Vector3,
        to: Vector3,
        face: Vector3,
        yaw: f64,
        pitch: f64,
        now: f64,
        dt: f64,
        glance: f64,
        counter: i64,
        prediction: f64,
        turn_smooth: f64,
        turn_rate: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.roam");
        let turn = [prediction, turn_smooth, turn_rate];
        let view = View { yaw, pitch };
        self.roam_row(
            mode, eye, here, to, face, view, now, dt, glance, counter, turn,
        )
        .map_or_else(PackedFloat64Array::new, |row| {
            PackedFloat64Array::from(&row[..])
        })
    }

    /// `GSBotBrain._nearest_enemy` for the body [`Self::set_rules`] named: the nearest living
    /// enemy to `here` in `senses`, or when null in [`Self::hold_senses`]'s bodies.
    /// `Vector3.INF` for none, x NaN when there are no bodies to read (the script then looks).
    #[func]
    pub(crate) fn nearest_enemy(
        &self,
        senses: Option<Gd<GSSimBotSenses>>,
        here: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimBotMind.nearest_enemy");
        let unread = Vector3::new(f32::NAN, f32::NAN, f32::NAN);
        let bodies = match senses {
            Some(s) => s.bind().share(),
            None => match &self.held {
                Some(held) => Arc::clone(held),
                None => return unread,
            },
        };
        self.prey_in(&bodies, v3(here)).map_or(unread, gv)
    }
}
