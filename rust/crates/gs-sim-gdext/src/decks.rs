//! `GSSimDecks`: Smash Copter's platforms and stand-ins, a tick of all of them per call.
//!
//! Only the layout is held. Every moving number is handed in and handed back, because the script and its suites write
//! the decks directly. The bodies, signals and collapses stay in script.

use godot::builtin::VarArray;
use godot::prelude::*;
use gs_sim_decks::{
    Bot, Deck, Event, Living, LoadRules, Ring, Slab, StepRules, Turn, Vec2, add_load, add_prop, drive,
    normal, pose, step,
};
use gs_sim_math::Vec3;

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn vector3(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn vec2(v: Vector2) -> Vec2 {
    Vec2::new(v.x, v.y)
}

fn vector2(v: Vec2) -> Vector2 {
    Vector2::new(v.x, v.y)
}

fn row(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}

fn index(at: i32) -> Option<usize> {
    usize::try_from(at).ok()
}

/// The `at`th of `values`, zero past the end.
fn number(values: &PackedFloat64Array, at: usize) -> f64 {
    values.get(at).unwrap_or(0.0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDecks {
    slabs: Vec<Slab>,
    marks: Vec<i32>,
}

impl GSSimDecks {
    /// What each of `bots` does about the decks under it; empty unless there is a lean and a state a slab.
    pub(crate) fn turns(
        &self,
        leans: &PackedVector2Array,
        states: &PackedInt32Array,
        living: &[Living],
        bots: &[Bot],
        notice: f64,
        ring: Option<&Ring>,
    ) -> Vec<Turn> {
        let level = vec![0.0; self.slabs.len()];
        self.moving(leans, states, &level)
            .map(|decks| drive(&self.slabs, &decks, living, bots, notice, ring))
            .unwrap_or_default()
    }

    /// The decks from the arrays of [`GSSimDecks::step`]; `None` unless there is a row for each slab.
    fn moving(
        &self,
        leans: &PackedVector2Array,
        states: &PackedInt32Array,
        sinks: &[f64],
    ) -> Option<Vec<Deck>> {
        let count = self.slabs.len();
        if leans.len() != count || states.len() != count || sinks.len() < count {
            return None;
        }
        Some(
            leans
                .as_slice()
                .iter()
                .zip(states.as_slice())
                .zip(sinks)
                .map(|((lean, state), sink)| Deck {
                    lean: vec2(*lean),
                    state: *state,
                    sink: *sink,
                    ..Deck::default()
                })
                .collect(),
        )
    }
}

#[godot_api]
impl GSSimDecks {
    /// Holds a field: one row per deck, `supports` two (both -1 for a deck on its own spring). Returns how many.
    #[func]
    fn set_layout(
        &mut self,
        centres: PackedVector3Array,
        halves: PackedFloat64Array,
        footprints: PackedVector2Array,
        lips: PackedVector2Array,
        supports: PackedInt32Array,
    ) -> i64 {
        crate::calls::hit("GSSimDecks.set_layout");
        self.slabs = centres
            .as_slice()
            .iter()
            .enumerate()
            .map(|(at, centre)| {
                let end = |side: usize| supports.get(at * 2 + side).and_then(index);
                Slab {
                    centre: vec3(*centre),
                    half: number(&halves, at),
                    footprint: vec2(footprints.get(at).unwrap_or_default()),
                    lips: vec2(lips.get(at).unwrap_or_default()),
                    supports: end(0).zip(end(1)).map(|(near, far)| [near, far]),
                }
            })
            .collect();
        i64::from(row(self.slabs.len()))
    }

    /// Everything standing on the field: `riders` on the deck they name, then props on whichever they are over.
    /// `rules` is motion gain, run speed, load gain, prop reach. Returns torques and masses; empty if rows are missing.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn loads(
        &self,
        leans: PackedVector2Array,
        states: PackedInt32Array,
        sinks: PackedFloat64Array,
        riders: PackedInt32Array,
        rider_at: PackedVector3Array,
        rider_kilos_speed: PackedFloat64Array,
        prop_at: PackedVector3Array,
        prop_kilos: PackedFloat64Array,
        rules: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimDecks.loads");
        let Some(mut decks) = self.moving(&leans, &states, sinks.as_slice()) else {
            return VarArray::new();
        };
        let rules = LoadRules {
            motion_gain: number(&rules, 0),
            run_speed: number(&rules, 1),
            load_gain: number(&rules, 2),
            reach: number(&rules, 3),
        };
        let weights = rider_kilos_speed.as_slice().as_chunks::<2>().0;
        for ((deck, at), weight) in riders
            .as_slice()
            .iter()
            .zip(rider_at.as_slice())
            .zip(weights)
        {
            if let Some(deck) = index(*deck) {
                let at = vec3(*at);
                add_load(
                    &self.slabs,
                    &mut decks,
                    &rules,
                    deck,
                    at,
                    weight[0],
                    weight[1],
                );
            }
        }
        for (at, kilos) in prop_at.as_slice().iter().zip(prop_kilos.as_slice()) {
            add_prop(&self.slabs, &mut decks, &rules, vec3(*at), *kilos);
        }
        let torques: PackedVector2Array = decks.iter().map(|deck| vector2(deck.torque)).collect();
        let masses: PackedFloat64Array = decks.iter().map(|deck| deck.mass).collect();
        varray![&torques, &masses]
    }

    /// One tick. `numbers` is every sink, then every sink velocity, seconds fallen and load mass. `rules` is stiffness,
    /// inertia, damping, collapse lean, tip rate, gravity, its scale, fall seconds. Returns marks, leans, lean
    /// velocities, numbers, normals, transforms, and events as (deck, what) pairs; empty if rows are missing.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        leans: PackedVector2Array,
        states: PackedInt32Array,
        velocities: PackedVector2Array,
        torques: PackedVector2Array,
        numbers: PackedFloat64Array,
        rules: PackedFloat64Array,
        delta: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimDecks.step");
        let count = self.slabs.len();
        let values = numbers.as_slice();
        if velocities.len() != count || torques.len() != count || values.len() != count * 4 {
            return VarArray::new();
        }
        let Some(mut decks) = self.moving(&leans, &states, values) else {
            return VarArray::new();
        };
        for (at, deck) in decks.iter_mut().enumerate() {
            deck.lean_velocity = vec2(velocities[at]);
            deck.torque = vec2(torques[at]);
            deck.sink_velocity = values[count + at];
            deck.falling_for = values[count * 2 + at];
            deck.mass = values[count * 3 + at];
        }
        let rules = StepRules {
            stiffness: number(&rules, 0),
            inertia: number(&rules, 1),
            damping: number(&rules, 2),
            collapse_lean: number(&rules, 3),
            tip_rate: number(&rules, 4),
            gravity: number(&rules, 5),
            gravity_scale: number(&rules, 6),
            fall_seconds: number(&rules, 7),
        };
        let events = step(&self.slabs, &mut decks, &rules, delta, &mut self.marks);
        let events: PackedInt32Array = events
            .into_iter()
            .flat_map(|event| match event {
                Event::Leant(at) => [row(at), 0],
                Event::Unsupported(at) => [row(at), 1],
                Event::Gone(at) => [row(at), 2],
            })
            .collect();
        let leans: PackedVector2Array = decks.iter().map(|deck| vector2(deck.lean)).collect();
        let velocities: PackedVector2Array = decks
            .iter()
            .map(|deck| vector2(deck.lean_velocity))
            .collect();
        let numbers: PackedFloat64Array = decks
            .iter()
            .map(|deck| deck.sink)
            .chain(decks.iter().map(|deck| deck.sink_velocity))
            .chain(decks.iter().map(|deck| deck.falling_for))
            .collect();
        let normals: PackedVector3Array = decks
            .iter()
            .map(|deck| vector3(normal(deck.lean)))
            .collect();
        let transforms: Array<Transform3D> = self
            .slabs
            .iter()
            .zip(&decks)
            .map(|(slab, deck)| {
                let at = pose(slab, deck);
                Transform3D::new(
                    Basis::from_rows(
                        vector3(at.rows[0]),
                        vector3(at.rows[1]),
                        vector3(at.rows[2]),
                    ),
                    vector3(at.origin),
                )
            })
            .collect();
        let marks = PackedInt32Array::from(self.marks.as_slice());
        varray![
            &marks,
            &leans,
            &velocities,
            &numbers,
            &normals,
            &transforms,
            &events
        ]
    }

    /// Where each bot goes. `bots` is three per bot: its row among the living, its team, the deck under it or -1.
    /// `ring` is empty outside the showdown, else half its side, where a pad begins and its mouth; `corners` the
    /// ring's middle, then each pad's. Returns walks, goals, and per bot its flags and enemy's row or -1.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn bots(
        &self,
        leans: PackedVector2Array,
        states: PackedInt32Array,
        living_at: PackedVector3Array,
        sides: PackedInt32Array,
        bots: PackedInt32Array,
        notice: f64,
        corners: PackedVector3Array,
        ring: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimDecks.bots");
        let living: Vec<Living> = living_at
            .as_slice()
            .iter()
            .zip(sides.as_slice())
            .map(|(at, side)| Living {
                at: vec3(*at),
                side: *side,
            })
            .collect();
        let rows: Vec<Bot> = bots
            .as_slice()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|bot| Bot {
                row: index(bot[0]).unwrap_or(usize::MAX),
                team: bot[1],
                deck: index(bot[2]),
            })
            .collect();
        let pads: Vec<Vec3> = corners.as_slice().iter().copied().map(vec3).collect();
        let ground = (ring.len() == 3)
            .then(|| pads.split_first())
            .flatten()
            .map(|(middle, pads)| Ring::new(*middle, ring[0], ring[1], ring[2], pads));
        let turns = self.turns(&leans, &states, &living, &rows, notice, ground.as_ref());
        if turns.len() != rows.len() {
            return VarArray::new();
        }
        let walks: PackedVector3Array = turns.iter().map(|turn| vector3(turn.walk)).collect();
        let goals: PackedVector3Array = turns.iter().map(|turn| vector3(turn.goal)).collect();
        let rows: PackedInt32Array = turns
            .iter()
            .flat_map(|turn| [turn.flags, turn.enemy.map_or(-1, row)])
            .collect();
        varray![&walks, &goals, &rows]
    }
}
