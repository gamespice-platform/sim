//! What Hungario's thrown things and placed hazards meet in a tick: one pass each over everybody. The script applies a
//! landing or a burst, which are rules; a solid hazard's push is made here.

use super::*;
use std::collections::HashMap;

/// A hazard's effect, as the script numbers them: `block`, `burst`, anything else has nothing to do to a piece.
const BLOCK: i64 = 0;
const BURST: i64 = 1;

/// Closer than this a piece is on the middle of a rock and goes out to the right.
const CENTRED: f64 = 0.001;

/// A thrown thing's properties.
struct Shot {
    origin: StringName,
    direction: StringName,
    spawn_tick: StringName,
    thrower: StringName,
    item: StringName,
    resolved: StringName,
}

impl Shot {
    fn new() -> Self {
        Self {
            origin: StringName::from("origin"),
            direction: StringName::from("direction"),
            spawn_tick: StringName::from("spawn_tick"),
            thrower: StringName::from("thrower_id"),
            item: StringName::from("item"),
            resolved: StringName::from("resolved"),
        }
    }
}

/// Whose each piece is, and whether they are under spawn protection.
fn owners(names: &Names, monsters: &AnyArray, tick: i64) -> HashMap<i64, (i64, bool)> {
    let mut out = HashMap::new();
    for monster in monsters.iter_shared() {
        let Ok(monster) = monster.try_to::<Gd<Object>>() else {
            continue;
        };
        let Some(own) = read::<AnyArray>(&monster, &names.pieces) else {
            continue;
        };
        let id: i64 = read(&monster, &names.id).unwrap_or_default();
        let safe = read::<AnyDictionary>(&monster, &names.effects)
            .and_then(|effects| effects.get(&PROTECTED.to_variant()))
            .and_then(|until| until.try_to::<i64>().ok())
            .is_some_and(|until| until > tick);
        for piece in own.iter_shared() {
            let Ok(piece) = piece.try_to::<Gd<Object>>() else {
                continue;
            };
            if let Some(piece) = read::<i64>(&piece, &names.id) {
                out.insert(piece, (id, safe));
            }
        }
    }
    out
}

#[godot_api(secondary)]
impl GSSimHunger {
    /// The thrown things that land this tick, three numbers each: its place in `shots`, whether it met somebody
    /// (0 the ground or the wall) and whom. `flight` is the speed, range and radius of a throw; `lure` flies over
    /// people. Pieces are the grid's ids under `edible_from`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn landings(
        &mut self,
        grid: Gd<GSSimGrid2D>,
        shots: AnyArray,
        monsters: AnyArray,
        arena: Rect2,
        clock: Vector2i,
        flight: Vector3,
        lure: StringName,
        edible_from: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.landings");
        let names = self.names.get_or_insert_with(Names::new);
        let own = Shot::new();
        let grid = grid.bind();
        let mut whose: Option<HashMap<i64, (i64, bool)>> = None;
        let mut out: Vec<i64> = Vec::new();
        let end = arena.position + arena.size;
        for (i, shot) in shots.iter_shared().enumerate() {
            let Ok(shot) = shot.try_to::<Gd<Object>>() else {
                continue;
            };
            if read::<bool>(&shot, &own.resolved) != Some(false) {
                continue;
            }
            let (Some(origin), Some(direction), Some(born)) = (
                read::<Vector2>(&shot, &own.origin),
                read::<Vector2>(&shot, &own.direction),
                read::<i64>(&shot, &own.spawn_tick),
            ) else {
                continue;
            };
            let age = (i64::from(clock.x) - born).max(0) as f64;
            let gone = f64::from(flight.x) * age / f64::from(clock.y.max(1));
            let at = origin + direction * gone as f32;
            let inside = at.x >= arena.position.x
                && at.y >= arena.position.y
                && at.x < end.x
                && at.y < end.y;
            if !inside || gone >= f64::from(flight.y) {
                out.extend([i as i64, 0, 0]);
                continue;
            }
            if read::<StringName>(&shot, &own.item).is_some_and(|item| item == lure) {
                continue;
            }
            self.query.clear();
            grid.kernel()
                .query_overlapping(at.x, at.y, f64::from(flight.z), 0, &mut self.query);
            if !self.query.iter().any(|&id| id < edible_from) {
                continue;
            }
            let thrower = read::<i64>(&shot, &own.thrower).unwrap_or_default();
            let whose = whose.get_or_insert_with(|| owners(names, &monsters, i64::from(clock.x)));
            let met = self
                .query
                .iter()
                .filter(|&&id| id < edible_from)
                .filter_map(|id| whose.get(id))
                .find(|&&(owner, safe)| owner != thrower && !safe);
            if let Some(&(owner, _)) = met {
                out.extend([i as i64, 1, owner]);
            }
        }
        PackedInt64Array::from(&out[..])
    }

    /// Every living piece against every placed hazard (x, y and radius, with an effect each, 0 `block`, 1 `burst`): a
    /// block puts the piece outside itself and takes the speed into it away. The bursts, two numbers each: the
    /// monster's place in `monsters` and the piece's id.
    #[func]
    pub(crate) fn hazards(
        &mut self,
        monsters: AnyArray,
        places: PackedVector3Array,
        effects: PackedInt64Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.hazards");
        let names = self.names.get_or_insert_with(Names::new);
        let mut out: Vec<i64> = Vec::new();
        for (i, monster) in monsters.iter_shared().enumerate() {
            let Ok(monster) = monster.try_to::<Gd<Object>>() else {
                continue;
            };
            if read::<bool>(&monster, &names.alive) != Some(true) {
                continue;
            }
            let Some(own) = read::<AnyArray>(&monster, &names.pieces) else {
                continue;
            };
            for piece in own.iter_shared() {
                let Ok(piece) = piece.try_to::<Gd<Object>>() else {
                    continue;
                };
                let Some(mut state) = read::<Gd<Object>>(&piece, &names.state) else {
                    continue;
                };
                let (Some(from), Some(was), Some(radius)) = (
                    read::<Vector2>(&state, &names.position),
                    read::<Vector2>(&state, &names.velocity),
                    read::<f64>(&state, &names.radius),
                ) else {
                    continue;
                };
                let (mut at, mut velocity) = (from, was);
                for (place, &effect) in places.as_slice().iter().zip(effects.as_slice()) {
                    let middle = Vector2::new(place.x, place.y);
                    let clearance = f64::from(place.z) + radius;
                    let away = at - middle;
                    let distance = f64::from(away.length());
                    if distance >= clearance {
                        continue;
                    }
                    if effect == BLOCK {
                        let normal = if distance > CENTRED {
                            away / distance as f32
                        } else {
                            Vector2::RIGHT
                        };
                        at = middle + normal * clearance as f32;
                        let into = velocity.dot(normal);
                        if into < 0.0 {
                            velocity -= normal * into;
                        }
                    } else if effect == BURST {
                        out.push(i as i64);
                        out.push(read(&piece, &names.id).unwrap_or_default());
                    }
                }
                if at != from {
                    state.set(&names.position, &at.to_variant());
                }
                if velocity != was {
                    state.set(&names.velocity, &velocity.to_variant());
                }
            }
        }
        PackedInt64Array::from(&out[..])
    }
}
