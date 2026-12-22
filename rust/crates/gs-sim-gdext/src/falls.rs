//! `GSSimFalls`: how fast each living player of the server's resident table fell as the tick began, for Fatal Contact's
//! `_resolve_stomps`.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_players::falls::Falls;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFalls {
    falls: Falls,
}

#[godot_api]
impl GSSimFalls {
    #[constant]
    const API: i64 = 1;

    /// Starts a tick: the vertical speed of every living player of [param state]'s roster, off their resident motor
    /// rows. Returns the ids whose row is missing or out of date: the caller owes [method tell] for each.
    #[func]
    fn note(&mut self, state: Gd<GSSimPlayerState>) -> PackedInt64Array {
        crate::calls::hit("GSSimFalls.note");
        let mut owed = PackedInt64Array::new();
        self.falls.clear();
        state.bind().each_current(|s, current| {
            if !s.alive {
                return;
            }
            // The script's velocity is a Vector3: rounded to f32 once, as it reads it.
            let up = current.then(|| f64::from(s.velocity[1] as f32));
            self.falls.note(s.id, up);
            if up.is_none() {
                owed.push(s.id);
            }
        });
        owed
    }

    /// The vertical speed of a player [method note] could not read; they keep their place in the order.
    #[func]
    fn tell(&mut self, id: i64, up: f64) -> bool {
        crate::calls::hit("GSSimFalls.tell");
        self.falls.tell(id, up)
    }

    /// Who fell at [param least] metres a second or faster, in the roster's order.
    #[func]
    fn fallers(&self, least: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimFalls.fallers");
        self.falls.at_least(least).map(|(id, _)| id).collect()
    }

    /// The speeds of [method fallers], row for row.
    #[func]
    fn speeds(&self, least: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimFalls.speeds");
        self.falls.at_least(least).map(|(_, fall)| fall).collect()
    }
}
