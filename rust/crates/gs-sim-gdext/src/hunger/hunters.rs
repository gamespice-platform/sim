//! What Hungario's hunters ask of everybody every tick: who may be noticed and how pressed each is, and which hunter
//! and piece meet. Both are one pass over the living monsters; the script applies a meeting, which is a rule.

use super::*;
use godot::builtin::VarArray;
use gs_sim_hunger::clampf;

/// The mass a hunter notices from across the whole arena.
const LOUDEST: f64 = 4000.0;

/// A living hunter: its wire id, where it is, its reach and its mass.
struct Hunter {
    wire: i64,
    at: V2,
    reach: f64,
    mass: f64,
}

/// A piece as a hunter meets it.
struct Bite {
    id: i64,
    at: V2,
    radius: f64,
    mass: f64,
}

/// A living monster with pieces, and where it is in the list.
struct Prey {
    at: usize,
    id: i64,
    pieces: Vec<Bite>,
}

impl Prey {
    fn mass(&self) -> f64 {
        self.pieces.iter().map(|p| p.mass).sum()
    }

    /// The centroid by mass, accumulated in f32 vectors as `HungryMonster.centre` does.
    fn centre(&self) -> V2 {
        let mut total = 0.0;
        let mut sum = V2::new(0.0, 0.0);
        for piece in &self.pieces {
            let mass = piece.mass as f32;
            sum = V2::new(sum.x + piece.at.x * mass, sum.y + piece.at.y * mass);
            total += piece.mass;
        }
        if total <= 0.0 {
            return V2::new(0.0, 0.0);
        }
        V2::new(sum.x / total as f32, sum.y / total as f32)
    }
}

/// The living hunters of the script's table (wire id to `kind`, `at`, `radius`, `alive`), in its order.
fn living(hunters: &AnyDictionary, masses: &AnyDictionary) -> Vec<Hunter> {
    let mut out = Vec::with_capacity(hunters.len());
    for (wire, row) in hunters.iter_shared() {
        let (Ok(wire), Ok(row)) = (wire.try_to::<i64>(), row.try_to::<AnyDictionary>()) else {
            continue;
        };
        let alive = row.get("alive").and_then(|v| v.try_to::<bool>().ok());
        let at = row.get("at").and_then(|v| v.try_to::<Vector2>().ok());
        if alive != Some(true) {
            continue;
        }
        let Some(at) = at else { continue };
        let reach = row
            .get("radius")
            .and_then(|v| v.try_to_relaxed::<f64>().ok());
        let mass = row
            .get("kind")
            .and_then(|kind| masses.get(&kind))
            .and_then(|v| v.try_to_relaxed::<f64>().ok());
        out.push(Hunter {
            wire,
            at: v2(at),
            reach: reach.unwrap_or_default(),
            mass: mass.unwrap_or_default(),
        });
    }
    out
}

fn prey(names: &Names, monsters: &AnyArray) -> Vec<Prey> {
    let mut out = Vec::with_capacity(monsters.len());
    for (at, monster) in monsters.iter_shared().enumerate() {
        let Ok(monster) = monster.try_to::<Gd<Object>>() else {
            continue;
        };
        if read::<bool>(&monster, &names.alive) != Some(true) {
            continue;
        }
        let Some(own) = read::<AnyArray>(&monster, &names.pieces) else {
            continue;
        };
        let pieces: Vec<Bite> = own
            .iter_shared()
            .filter_map(|piece| {
                let piece = piece.try_to::<Gd<Object>>().ok()?;
                let state: Gd<Object> = read(&piece, &names.state)?;
                Some(Bite {
                    id: read(&piece, &names.id)?,
                    at: v2(read(&state, &names.position)?),
                    radius: read(&state, &names.radius)?,
                    mass: read(&state, &names.mass)?,
                })
            })
            .collect();
        if pieces.is_empty() {
            continue;
        }
        out.push(Prey {
            at,
            id: read(&monster, &names.id).unwrap_or_default(),
            pieces,
        });
    }
    out
}

#[godot_api(secondary)]
impl GSSimHunger {
    /// Everybody a hunter may notice: ids, places on the plane, loudness, and one less how hunted each is. `masses` is
    /// each kind's mass; only a hunter heavy enough to eat somebody presses on them, out to `reach`.
    #[func]
    pub(crate) fn hunted(
        &mut self,
        monsters: AnyArray,
        hunters: AnyDictionary,
        masses: AnyDictionary,
        ratio: f64,
        reach: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimHunger.hunted");
        let names = self.names.get_or_insert_with(Names::new);
        let hunters = living(&hunters, &masses);
        let all = prey(names, &monsters);
        let mut ids: Vec<i64> = Vec::with_capacity(all.len());
        let mut places: Vec<Vector3> = Vec::with_capacity(all.len());
        let mut loudness: Vec<f64> = Vec::with_capacity(all.len());
        let mut calm: Vec<f64> = Vec::with_capacity(all.len());
        for one in &all {
            let (mass, here) = (one.mass(), one.centre());
            let worst = hunters
                .iter()
                .filter(|h| h.mass >= mass * ratio)
                .map(|h| clampf(1.0 - f64::from(here.minus(h.at).length()) / reach, 0.0, 1.0))
                .fold(0.0, f64::max);
            ids.push(one.id);
            places.push(Vector3::new(here.x, 0.0, here.y));
            loudness.push(clampf(mass / LOUDEST, 0.0, 1.0));
            calm.push(1.0 - worst);
        }
        let mut out = VarArray::new();
        out.push(&PackedInt64Array::from(&ids[..]).to_variant());
        out.push(&PackedVector3Array::from(&places[..]).to_variant());
        out.push(&PackedFloat64Array::from(&loudness[..]).to_variant());
        out.push(&PackedFloat64Array::from(&calm[..]).to_variant());
        out
    }

    /// Who meets whom, four numbers a meeting in the hunters' order: the hunter's wire id, the monster's place in
    /// `monsters`, the piece's id, and 1 where the piece eats the hunter or 0 where the hunter eats it. One meeting a
    /// hunter and monster, on the first piece that either could eat.
    #[func]
    pub(crate) fn bites(
        &mut self,
        monsters: AnyArray,
        hunters: AnyDictionary,
        masses: AnyDictionary,
        ratio: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.bites");
        let hunters = living(&hunters, &masses);
        let mut out: Vec<i64> = Vec::new();
        if hunters.is_empty() {
            return PackedInt64Array::new();
        }
        let names = self.names.get_or_insert_with(Names::new);
        let all = prey(names, &monsters);
        for hunter in &hunters {
            for one in &all {
                let met = one.pieces.iter().find_map(|piece| {
                    let apart = f64::from(hunter.at.minus(piece.at).length());
                    if apart > hunter.reach + piece.radius {
                        None
                    } else if hunter.mass >= piece.mass * ratio {
                        Some((piece.id, 0))
                    } else if piece.mass >= hunter.mass * ratio {
                        Some((piece.id, 1))
                    } else {
                        None
                    }
                });
                if let Some((piece, eaten)) = met {
                    out.extend([hunter.wire, one.at as i64, piece, eaten]);
                }
            }
        }
        PackedInt64Array::from(&out[..])
    }
}
