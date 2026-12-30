//! `GSSimLivingPlayers`: the living players of the server's resident table as rows an NPC crowd reads, for Fatal
//! Contact's horde (who the zombies perceive, where the party stood, what the wave director is told).

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_players::living::{Hearing, Living, Walker};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLivingPlayers {
    living: Living,
    hearing: Hearing,
    raise: f32,
    /// The ids `names` was built for.
    named: Vec<i64>,
    names: VarArray,
    walkers: Vec<Walker>,
}

fn vector(p: [f32; 3]) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

fn vectors(rows: &[[f32; 3]]) -> PackedVector3Array {
    rows.iter().map(|&p| vector(p)).collect()
}

#[godot_api]
impl GSSimLivingPlayers {
    #[constant]
    const API: i64 = 1;

    /// How a player is heard: silent under [param still] m/s, else from [param quiet] to [param loud] as the speed
    /// goes from 0 to [param full], times [param crouched] when ducking. [param raise] lifts [method raised].
    #[func]
    pub(crate) fn configure(
        &mut self,
        raise: f64,
        still: f64,
        quiet: f64,
        loud: f64,
        full: f64,
        crouched: f64,
    ) {
        crate::calls::hit("GSSimLivingPlayers.configure");
        self.raise = raise as f32;
        self.hearing = Hearing {
            still,
            quiet,
            loud,
            full,
            crouched,
        };
    }

    /// Reads the living players of [param state]'s roster off their resident rows, in its order. False when one of
    /// them has no motor row that is up to date: the rows are then not to be used, the caller walks its objects.
    #[func]
    pub(crate) fn note(&mut self, state: Gd<GSSimPlayerState>) -> bool {
        crate::calls::hit("GSSimLivingPlayers.note");
        self.living.clear();
        let mut whole = true;
        let state = state.bind();
        let states = state.states();
        state.each_current(|s, current| {
            if !s.alive || !whole {
                return;
            }
            let vitals = states.slot_of(s.id).and_then(|slot| states.cols(slot));
            match vitals {
                Some(v) if current => self.living.note(&s, v, self.raise, &self.hearing),
                _ => whole = false,
            }
        });
        whole
    }

    /// The players' ids as StringNames, row for row. The same Array until who is living changes, and a new one then:
    /// `is_same` tells a reader its own tables still hold. Read only.
    #[func]
    pub(crate) fn names(&mut self) -> VarArray {
        crate::calls::hit("GSSimLivingPlayers.names");
        if self.named != self.living.ids {
            self.named.clone_from(&self.living.ids);
            self.names = self
                .named
                .iter()
                .map(|id| StringName::from(&id.to_string()).to_variant())
                .collect();
        }
        self.names.clone()
    }

    /// Where each stands (the feet).
    #[func]
    pub(crate) fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimLivingPlayers.positions");
        vectors(&self.living.feet)
    }

    /// The feet raised by [method configure]'s height.
    #[func]
    pub(crate) fn raised(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimLivingPlayers.raised");
        vectors(&self.living.raised)
    }

    #[func]
    pub(crate) fn loudness(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimLivingPlayers.loudness");
        PackedFloat64Array::from(self.living.loudness.as_slice())
    }

    /// Health over the maximum (at least 1).
    #[func]
    pub(crate) fn health(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimLivingPlayers.health");
        PackedFloat64Array::from(self.living.health.as_slice())
    }

    /// Reads the living players of [param state]'s roster as people who walk into things, lowest id first, their
    /// heights between [param stand] and [param duck]: `walker_feet`, `walker_velocities` and `walker_heights` answer.
    /// False when one of them has no motor row that is up to date (the values are then the last ones written).
    #[func]
    pub(crate) fn note_walkers(
        &mut self,
        state: Gd<GSSimPlayerState>,
        stand: f64,
        duck: f64,
    ) -> bool {
        crate::calls::hit("GSSimLivingPlayers.note_walkers");
        self.walkers.clear();
        let mut whole = true;
        state.bind().each_current(|s, current| {
            if s.alive {
                whole &= current;
                self.walkers.push(Walker::of(&s, stand, duck));
            }
        });
        self.walkers.sort_unstable_by_key(|w| w.id);
        whole
    }

    /// Where each of the last `note_walkers` stands.
    #[func]
    pub(crate) fn walker_feet(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimLivingPlayers.walker_feet");
        self.walkers.iter().map(|w| vector(w.feet)).collect()
    }

    /// How fast each of the last `note_walkers` goes.
    #[func]
    pub(crate) fn walker_velocities(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimLivingPlayers.walker_velocities");
        self.walkers.iter().map(|w| vector(w.velocity)).collect()
    }

    /// How tall each of the last `note_walkers` is now.
    #[func]
    pub(crate) fn walker_heights(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimLivingPlayers.walker_heights");
        self.walkers.iter().map(|w| w.height).collect()
    }
}
