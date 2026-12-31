//! What a Hungario monster measures over its pieces, and what its hunters' bodies need once they have moved.
//!
//! `GSSimHungerBody` holds no state: each call walks the pieces or the hunters it is handed.

use crate::any_dict;
use crate::hunger::{bounds, v2, vector};
use crate::hunger_level::fill;
use crate::names::{held, names, read};
use godot::builtin::math::ApproxEq;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node2D;
use godot::prelude::*;
use gs_sim_hunger::rocks::{self, Rock};
use std::collections::HashMap;

/// `HungryHunters.radius_of`'s scale over the circle of that area.
const RING: f64 = 4.0;

names!(Keys {
    state,
    position,
    mass,
    radius,
    id,
    drawn_from,
    drawn_two_back,
    alive,
    node,
    def,
    instance_id,
});

/// A piece as every measure needs it.
struct Part {
    at: Vector2,
    mass: f64,
}

/// `Vector2.lerp`, in the engine's order.
fn lerp(from: Vector2, to: Vector2, weight: f32) -> Vector2 {
    Vector2::new(
        from.x + (to.x - from.x) * weight,
        from.y + (to.y - from.y) * weight,
    )
}

/// `is_equal_approx` over two floats.
fn near(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < (1e-5 * a.abs()).max(1e-5)
}

/// The centroid by mass, summed in f32 vectors as the engine does.
fn centroid(parts: impl Iterator<Item = Part>) -> Vector2 {
    let mut total = 0.0;
    let mut sum = Vector2::ZERO;
    for part in parts {
        let weight = part.mass as f32;
        sum += Vector2::new(part.at.x * weight, part.at.y * weight);
        total += part.mass;
    }
    if total <= 0.0 {
        return Vector2::ZERO;
    }
    let total = total as f32;
    Vector2::new(sum.x / total, sum.y / total)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungerBody {
    keys: Keys,
    rocks: Vec<Rock>,
}

impl GSSimHungerBody {
    /// Every piece with its state, in order.
    fn parts(&self, pieces: &AnyArray) -> Vec<(Gd<Object>, Gd<Object>)> {
        pieces
            .iter_shared()
            .filter_map(|piece| {
                let piece = piece.try_to::<Gd<Object>>().ok()?;
                let state = held::<Object>(&piece, &self.keys.state)?;
                Some((piece, state))
            })
            .collect()
    }

    fn mass_in(&self, state: &Gd<Object>) -> f64 {
        read(state, &self.keys.mass)
    }

    fn place_in(&self, state: &Gd<Object>) -> Vector2 {
        read(state, &self.keys.position)
    }

    fn middle(&self, parts: &[(Gd<Object>, Gd<Object>)]) -> Vector2 {
        centroid(parts.iter().map(|(_, state)| Part {
            at: self.place_in(state),
            mass: self.mass_in(state),
        }))
    }

    /// `HungryPiece.drawn_position`.
    pub(crate) fn drawn(&self, piece: &Gd<Object>, state: &Gd<Object>, alpha: f64) -> Vector2 {
        let k = &self.keys;
        let now = self.place_in(state);
        let from: Vector2 = read(piece, &k.drawn_from);
        if !from.is_finite() {
            return now;
        }
        let step = now - from;
        let radius: f64 = read(state, &k.radius);
        if f64::from(step.length()) > (radius * 2.0).max(64.0) {
            return now;
        }
        if alpha > 1.0 {
            return now + step * (alpha - 1.0).min(1.0) as f32;
        }
        if alpha < 0.0 {
            let back: Vector2 = read(piece, &k.drawn_two_back);
            if !back.is_finite() {
                return from;
            }
            return lerp(back, from, (alpha + 1.0).max(0.0) as f32);
        }
        lerp(from, now, alpha as f32)
    }

    /// The living 2D body of a `GSNpcInstance`.
    fn body_of(&self, npc: &Gd<Object>) -> Option<Gd<Node2D>> {
        if !read::<bool>(npc, &self.keys.alive) {
            return None;
        }
        held::<Object>(npc, &self.keys.node)?.try_cast().ok()
    }
}

#[godot_api]
impl GSSimHungerBody {
    /// The total mass of `pieces`.
    #[func]
    pub(crate) fn mass(&self, pieces: AnyArray) -> f64 {
        crate::calls::hit("GSSimHungerBody.mass");
        let parts = self.parts(&pieces);
        parts
            .iter()
            .fold(0.0, |sum, (_, state)| sum + self.mass_in(state))
    }

    /// Where `pieces` balance, by mass; zero with none.
    #[func]
    pub(crate) fn centre(&self, pieces: AnyArray) -> Vector2 {
        crate::calls::hit("GSSimHungerBody.centre");
        self.middle(&self.parts(&pieces))
    }

    /// `centre` over where each piece is drawn `alpha` through its tick.
    #[func]
    pub(crate) fn drawn_centre(&self, pieces: AnyArray, alpha: f64) -> Vector2 {
        crate::calls::hit("GSSimHungerBody.drawn_centre");
        let parts = self.parts(&pieces);
        centroid(parts.iter().map(|(piece, state)| Part {
            at: self.drawn(piece, state, alpha),
            mass: self.mass_in(state),
        }))
    }

    /// The radius about `centre` that holds every piece.
    #[func]
    pub(crate) fn spread(&self, pieces: AnyArray) -> f64 {
        crate::calls::hit("GSSimHungerBody.spread");
        let parts = self.parts(&pieces);
        let origin = self.middle(&parts);
        parts.iter().fold(0.0, |furthest: f64, (_, state)| {
            let away = f64::from((self.place_in(state) - origin).length());
            furthest.max(away + read::<f64>(state, &self.keys.radius))
        })
    }

    /// The index in `pieces` of the heaviest, the lowest id among equals; -1 with none.
    #[func]
    pub(crate) fn heaviest(&self, pieces: AnyArray) -> i64 {
        crate::calls::hit("GSSimHungerBody.heaviest");
        let k = &self.keys;
        let mut best: Option<(usize, f64, i64)> = None;
        for (at, piece) in pieces.iter_shared().enumerate() {
            let Ok(piece) = piece.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(state) = held::<Object>(&piece, &k.state) else {
                continue;
            };
            let (mass, id) = (self.mass_in(&state), read::<i64>(&piece, &k.id));
            if best.is_none_or(|(_, top, first)| mass > top || (near(mass, top) && id < first)) {
                best = Some((at, mass, id));
            }
        }
        best.map_or(-1, |(at, ..)| at as i64)
    }

    /// Pushes the living hunters among `npcs` out of the rocks and back inside `arena`. `masses` is each kind's mass,
    /// which is what a hunter's size is drawn from.
    #[func]
    pub(crate) fn keep_hunters_clear(
        &mut self,
        npcs: AnyArray,
        masses: AnyDictionary,
        arena: Rect2,
        blocks: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimHungerBody.keep_hunters_clear");
        fill(&mut self.rocks, &blocks);
        let arena = bounds(arena);
        for npc in npcs.iter_shared() {
            let Ok(npc) = npc.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(mut body) = self.body_of(&npc) else {
                continue;
            };
            let radius = held::<Object>(&npc, &self.keys.def).map_or(0.0, |def| {
                let mass = masses
                    .get(&def.get(&self.keys.id))
                    .and_then(|mass| mass.try_to_relaxed::<f64>().ok())
                    .unwrap_or_default();
                (mass.max(1.0) / std::f64::consts::PI).sqrt() * RING
            });
            let at = body.get_global_position();
            let clear = vector(rocks::nearest_clear(v2(at), radius, arena, &self.rocks));
            if !clear.approx_eq(&at) {
                body.set_global_position(clear);
            }
        }
    }

    /// Writes where each living hunter stands into its row of `hunters` (wire id to `at`), by the NPC `instances`
    /// names for it.
    #[func]
    pub(crate) fn place_hunters(
        &self,
        hunters: AnyDictionary,
        instances: AnyDictionary,
        npcs: AnyArray,
    ) {
        crate::calls::hit("GSSimHungerBody.place_hunters");
        let mut stands: HashMap<i64, Vector2> = HashMap::with_capacity(npcs.len());
        for npc in npcs.iter_shared() {
            let Ok(npc) = npc.try_to::<Gd<Object>>() else {
                continue;
            };
            if let Some(body) = self.body_of(&npc) {
                let id = read(&npc, &self.keys.instance_id);
                stands.insert(id, body.get_global_position());
            }
        }
        for (wire, row) in hunters.iter_shared() {
            let at = instances
                .get(&wire)
                .and_then(|id| id.try_to::<i64>().ok())
                .and_then(|id| stands.get(&id));
            if let (Some(&at), Ok(row)) = (at, row.try_to::<AnyDictionary>()) {
                any_dict::edit(row, |row| row.set("at", at));
            }
        }
    }
}
