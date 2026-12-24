//! [`GSSimWorld`]'s objectives: who stands on them is read straight off the players it runs.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_objective::Person;
use gs_sim_players::state::{ALIVE, POSITION, TEAM};
use gs_sim_world::Site;

use crate::objective::{GSSimObjectives, vec3};
use crate::world::{Bodies, GSSimWorld};

/// A player as the objectives know them.
pub(crate) struct Participant {
    id: i64,
    key: i64,
    value: i64,
    may_capture: bool,
    may_block: bool,
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// The objectives this world feeds. Null detaches them.
    #[func]
    fn set_objectives(&mut self, objectives: Option<Gd<GSSimObjectives>>) {
        crate::calls::hit("GSSimWorld.set_objectives");
        self.objectives = objectives;
        self.participants.clear();
    }

    /// Who takes part, in the script's participant order: player ids, the keys the objectives name them by, and
    /// `[capture value, may capture, may block]` each. Again whenever any of it changes. False without objectives.
    #[func]
    fn set_participants(
        &mut self,
        ids: PackedInt64Array,
        keys: PackedStringArray,
        rows: PackedInt64Array,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_participants");
        let Some(mut objectives) = self.objectives.clone() else {
            return false;
        };
        let (rows, rest) = rows.as_slice().as_chunks::<3>();
        if ids.len() != keys.len() || rows.len() != keys.len() || !rest.is_empty() {
            godot_error!("GSSimWorld: set_participants' arrays do not match");
            return false;
        }
        let mut objectives = objectives.bind_mut();
        self.participants.clear();
        for ((&id, key), row) in ids.as_slice().iter().zip(keys.as_slice()).zip(rows) {
            self.participants.push(Participant {
                id,
                key: objectives.number(&key.to_string()),
                value: row[0].max(0),
                may_capture: row[1] != 0,
                may_block: row[2] != 0,
            });
        }
        true
    }

    /// Hands the objectives the living: team and life from the player table, position from this tick's body, or the
    /// table's for one whose body did not run. For a host that then calls `advance_one` itself.
    #[func]
    fn feed_objectives(&mut self) -> bool {
        crate::calls::hit("GSSimWorld.feed_objectives");
        let (Some(mut objectives), Some(state)) = (self.objectives.clone(), self.state.clone())
        else {
            return false;
        };
        let state = state.bind();
        let Some(motor) = state.motor.clone() else {
            return false;
        };
        let bodies = Bodies(motor.bind());
        let table = state.states();
        let mut objectives = objectives.bind_mut();
        objectives.people.clear();
        for p in &self.participants {
            let Some(slot) = table.slot_of(p.id) else {
                continue;
            };
            let Some(row) = table.cols(slot) else {
                continue;
            };
            if row[ALIVE] == 0.0 {
                continue;
            }
            let at = match bodies.cols(slot) {
                Some(body) => &body[..3],
                None => &row[POSITION..POSITION + 3],
            };
            objectives.people.push(Person {
                key: p.key,
                at: Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32),
                team: row[TEAM] as i64,
                value: p.value,
                may_capture: p.may_capture,
                may_block: p.may_block,
            });
        }
        true
    }

    /// `GSSimObjectives.begin` with the living read off the player table instead of handed over: reads `objects` and
    /// returns the places whose teams and values the tick needs, for `set_rows` (their keys from `keys_at`). A living
    /// player whose body has no current row is asked for: `ask(id) -> Vector3`. `ready` is false afterwards when a
    /// participant has no row at all; begin with the script's own list then.
    #[func]
    fn begin_objectives(&mut self, objects: AnyArray, ask: Callable) -> PackedInt32Array {
        crate::calls::hit("GSSimWorld.begin_objectives");
        let none = PackedInt32Array::new();
        let (Some(mut objectives), Some(state)) = (self.objectives.clone(), self.state.clone())
        else {
            return none;
        };
        objectives.bind_mut().unread();
        let mut people = Vec::with_capacity(self.participants.len());
        let mut unplaced = Vec::new();
        {
            let state = state.bind();
            let Some(motor) = state.motor.clone() else {
                return none;
            };
            let bodies = Bodies(motor.bind());
            let table = state.states();
            for p in &self.participants {
                let Some((slot, row)) = table
                    .slot_of(p.id)
                    .and_then(|slot| Some((slot, table.cols(slot)?)))
                else {
                    return none;
                };
                if row[ALIVE] == 0.0 {
                    continue;
                }
                let at = bodies.cols(slot).map_or(Vec3::new(0.0, 0.0, 0.0), |b| {
                    Vec3::new(b[0] as f32, b[1] as f32, b[2] as f32)
                });
                if bodies.cols(slot).is_none() {
                    unplaced.push((people.len(), p.id));
                }
                people.push(Person {
                    key: p.key,
                    at,
                    team: 0,
                    value: 0,
                    may_capture: false,
                    may_block: false,
                });
            }
        }
        // Asked with nothing held: the script may read the motor to answer.
        for (i, id) in unplaced {
            match ask.call(&[id.to_variant()]).try_to::<Vector3>() {
                Ok(at) => people[i].at = vec3(at),
                Err(_) => return none,
            }
        }
        let mut objectives = objectives.bind_mut();
        if !objectives.load_all(&objects) {
            return none;
        }
        objectives.people = people;
        objectives.wanted()
    }

    /// [method feed_objectives] and the whole manager's tick; what was said waits in the objectives' `take_events`.
    #[func]
    fn step_objectives(&mut self, tick: i64) -> bool {
        crate::calls::hit("GSSimWorld.step_objectives");
        if !self.feed_objectives() {
            return false;
        }
        if let Some(mut objectives) = self.objectives.clone() {
            objectives.bind_mut().run(tick);
        }
        true
    }
}
