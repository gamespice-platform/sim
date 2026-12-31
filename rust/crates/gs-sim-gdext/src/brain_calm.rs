//! `GSSimBotMind` choosing what a bot with nobody in sight does (`GSBotBrain._act`): its
//! style's phase, else its search or listen, else its roam, in one call. It stops where the
//! script must answer a query. No engine calls: worker-safe.

use crate::brain::{GSSimBotMind, v3};
use godot::prelude::*;
use gs_sim_brain::aim::View;
use gs_sim_brain::recall::Kind;

/// What [`GSSimBotMind::act_calm`] answers first, beside `style_lead`'s 1 to 4.
mod code {
    pub const ROAM: f64 = 0.0;
    pub const RECALLED: f64 = 5.0;
    pub const ROAMED: f64 = 6.0;
    pub const FETCHED: f64 = 7.0;
}

/// [`GSSimBotMind::act_calm`]'s flags.
mod flag {
    pub const STYLE: i64 = 1;
    pub const FREE: i64 = 2;
    pub const TETHERED: i64 = 4;
    /// `think_act`'s: look over the weapons on the floor before roaming.
    pub const FETCH: i64 = 2048;
    /// `think_act`'s: pick the next waypoint where the last is reached.
    pub const PICK: i64 = 4096;
}

/// The profile values a calm bot acts with ([`GSSimBotMind::set_calm`]).
#[derive(Clone, Copy, Default)]
pub(crate) struct Calm {
    pub(crate) memory: f64,
    pub(crate) turn: [f64; 3],
    glance: f64,
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// The profile's values for [`Self::act_calm`]; call it when one changed.
    #[func]
    pub(crate) fn set_calm(
        &mut self,
        memory: f64,
        prediction: f64,
        turn_smooth: f64,
        turn_rate: f64,
        glance: f64,
    ) {
        crate::calls::hit("GSSimBotMind.set_calm");
        self.calm = Calm {
            memory,
            turn: [prediction, turn_smooth, turn_rate],
            glance,
        };
    }

    /// `GSBotBrain._act` with nobody in sight. `flags`: 1 a style is active, 2 it may start a
    /// phase on its own, 4 a goal ties the bot down (no search, no listening). `mode`, `to` and
    /// `face` are [`Self::roam`]'s, -1 when the script must roam. Returns 19 values: 0 what (0
    /// the script roams and nothing but the style changed, 1 to 4 [`Self::style_lead`]'s whole
    /// answer, 5 [`Self::recall`]'s answer from 4 on, 6 [`Self::roam`]'s from 4 on), 1 the
    /// style's counter, 2 its phase, 3 the phases begun.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn act_calm(
        &mut self,
        flags: i64,
        mode: i64,
        eye: Vector3,
        here: Vector3,
        seen_vel: Vector3,
        to: Vector3,
        face: Vector3,
        yaw: f64,
        pitch: f64,
        now: f64,
        dt: f64,
        style_counter: i64,
        counter: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.act_calm");
        let view = View { yaw, pitch };
        let row = self.calm_row(
            flags & !(flag::FETCH | flag::PICK),
            mode,
            eye,
            here,
            seen_vel,
            to,
            face,
            view,
            now,
            dt,
            style_counter,
            counter,
        );
        PackedFloat64Array::from(&row[..])
    }
}

impl GSSimBotMind {
    /// [`Self::act_calm`]'s work and answer; with [`flag::FETCH`] also 7, a weapon to fetch: its
    /// place from 4 on, then whether to hold use there.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn calm_row(
        &mut self,
        flags: i64,
        mode: i64,
        eye: Vector3,
        here: Vector3,
        seen_vel: Vector3,
        to: Vector3,
        face: Vector3,
        view: View,
        now: f64,
        dt: f64,
        style_counter: i64,
        counter: i64,
    ) -> [f64; 19] {
        let Calm {
            memory,
            turn,
            glance,
        } = self.calm;
        let mut a = [0.0; 19];
        a[1] = style_counter as f64;
        if flags & flag::STYLE != 0 {
            let free = flags & flag::FREE != 0;
            a = self.lead_row(v3(eye), v3(here), view, now, dt, free, style_counter, turn);
            if a[0] != code::ROAM {
                return a;
            }
        }
        if flags & flag::TETHERED == 0 {
            let (kind, row) = self.recall_row(eye, here, seen_vel, view, now, dt, memory, turn);
            if kind != Kind::Roam {
                a[0] = code::RECALLED;
                a[4..13].copy_from_slice(&row);
                return a;
            }
        }
        if flags & flag::FETCH != 0
            && let Some(f) = self.fetch(eye, here, now)
        {
            a[0] = code::FETCHED;
            a[4..7].copy_from_slice(&[f.at.x as f64, f.at.y as f64, f.at.z as f64]);
            a[7] = if f.press { 1.0 } else { 0.0 };
            return a;
        }
        let (mut mode, mut to, mut counter) = (mode, to, counter);
        if flags & flag::PICK != 0
            && mode == 0
            && let Some((at, next)) = self.pick_place(here, to, counter)
        {
            // A fresh pick is walked to however near it is, as in script: mode 2 asks nothing of it.
            (mode, to, counter) = (2, at, next);
        }
        if let Some(row) = self.roam_row(
            mode, eye, here, to, face, view, now, dt, glance, counter, turn,
        ) {
            a[0] = code::ROAMED;
            a[4..10].copy_from_slice(&row);
        }
        a
    }
}
