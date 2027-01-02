//! The torches of everybody else, on gs-flashlight's crowd.

use super::{ARMED, GSSimRoundFrame, Obj, PROPS, WATCHERS};
use crate::roster_tick::field;
use godot::builtin::{Basis, EulerOrder};
use godot::obj::InstanceId;
use godot::prelude::*;

impl GSSimRoundFrame {
    pub(super) fn shine(
        &mut self,
        players: &VarDictionary,
        own: Option<InstanceId>,
        own_eye: bool,
        allowed: bool,
        mut crowd: Obj,
    ) {
        if self.crowd != Some(crowd.instance_id()) {
            self.crowd = Some(crowd.instance_id());
            self.lit.clear();
            self.beams.clear();
        }
        let mut keys = VarArray::new();
        let mut now = Vec::new();
        let (mut origins, mut directions) = (Vec::new(), Vec::new());
        for (key, body) in players.iter_shared() {
            let Ok(body) = body.try_to::<Obj>() else {
                continue;
            };
            let id = body.instance_id();
            let shown = allowed
                && field(&body, &self.n.flashlight).unwrap_or(false)
                && !(own_eye && own == Some(id))
                && !(self.has(WATCHERS) && field(&body, &self.n.watching).unwrap_or(false))
                && self.is_alive(&body);
            if self.lit.insert(id, shown).unwrap_or(false) != shown {
                crowd.call(&self.n.set_lit, &[key.clone(), shown.to_variant()]);
            }
            if !shown {
                continue;
            }
            if let Some(state) = self.state_of(&body) {
                let at: Vector3 =
                    crate::fps_state::field(&state, "position").unwrap_or(Vector3::ZERO);
                origins.push(at + Vector3::new(0.0, self.eye_height(&body, &state) as f32, 0.0));
                directions.push(self.look(&state));
                keys.push(&key);
                now.push(id);
            }
        }
        if self.lit.len() > players.len() {
            let here: Vec<InstanceId> = players
                .iter_shared()
                .filter_map(|(_, body)| body.try_to::<Obj>().ok())
                .map(|body| body.instance_id())
                .collect();
            self.lit.retain(|id, _| here.contains(id));
        }
        if now != self.beams {
            self.beam_ids = crowd.call(&self.n.beam_ids, &[keys.to_variant()]);
            self.beams = now;
        }
        if self.beams.is_empty() {
            return;
        }
        crowd.call(
            &self.n.place_beams,
            &[
                self.beam_ids.clone(),
                PackedVector3Array::from(origins).to_variant(),
                PackedVector3Array::from(directions).to_variant(),
            ],
        );
    }

    /// How far above the feet a player looks from: their prop's, their crouch's, or a standing person's.
    pub(super) fn eye_height(&self, body: &Obj, state: &Obj) -> f64 {
        if self.has(PROPS)
            && let Some(disguise) = self.disguise_of(body)
        {
            return (self.standing(&disguise) * 0.8).clamp(0.2, 2.0);
        }
        if self.has(ARMED) {
            let crouch: f64 = crate::fps_state::field(state, "crouch_fraction").unwrap_or(0.0);
            return self.eye + (self.crouch_eye - self.eye) * crouch;
        }
        self.eye
    }

    fn look(&self, state: &Obj) -> Vector3 {
        let pitch: f64 = field(state, &self.n.pitch).unwrap_or(0.0);
        let yaw: f64 = crate::fps_state::field(state, "yaw").unwrap_or(0.0);
        let turn = Vector3::new(pitch.to_radians() as f32, yaw.to_radians() as f32, 0.0);
        -Basis::from_euler(EulerOrder::YXZ, turn).col_c()
    }
}
