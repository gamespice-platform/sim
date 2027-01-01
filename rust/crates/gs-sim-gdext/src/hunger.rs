//! `GSSimHunger`: Hungario's world tick over its own monsters and pieces, one call per stage and tick.
//!
//! `hunger/orders.rs` reads the commands and moves everybody; `meals` and `prey_pairs` name what the eating
//! rules have any work for (the script does the eating), and `sweep` writes the flags and gives each monster's mass.
//! `mergers` and `wedged` say in the same way who merging and shedding have work for; `hunger/hunters.rs` and
//! `hunger/strikes.rs` say who met a hunter, a thrown thing or a hazard. Everything is read before anything is written. There is no script twin; `gs_sim_hunger` is the maths.

pub(crate) mod body;
pub(crate) mod feast;
mod figures;
mod hunters;
mod orders;
mod strikes;

use crate::grid2d::GSSimGrid2D;
use crate::hunger_level::fill;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_hunger::rocks::{Rock, WEDGED_DEPTH, wedged_depth};
use gs_sim_hunger::{
    ADMIN_ALL, Bounds, Diner, FREEZE, Order, Piece, Place, Rules, V2, first_hunter, rider,
};

/// Numbers per monster in `roam`'s rows: how many pieces, aim x and y, reach, boost, top speed, admin bits.
const ROW: usize = 7;

/// `HungryContent`'s flags.
const RIDER: i64 = 1 << 0;
const RUSH: i64 = 1 << 1;
const MAW: i64 = 1 << 2;
const RIND: i64 = 1 << 3;
const FROSTED: i64 = 1 << 4;
const MERGE_READY: i64 = 1 << 5;
const PROTECTED: i64 = 1 << 6;
const BURST: i64 = 1 << 7;

/// The property names read and written.
struct Names {
    id: StringName,
    state: StringName,
    pieces: StringName,
    effects: StringName,
    merge_tick: StringName,
    drawn_from: StringName,
    drawn_two_back: StringName,
    position: StringName,
    velocity: StringName,
    facing: StringName,
    radius: StringName,
    mass: StringName,
    active: StringName,
    flags: StringName,
    admin: StringName,
    tick: StringName,
    alive: StringName,
}

impl Names {
    fn new() -> Self {
        Names {
            id: "id".into(),
            state: "state".into(),
            pieces: "pieces".into(),
            effects: "effects".into(),
            merge_tick: "merge_tick".into(),
            drawn_from: "drawn_from".into(),
            drawn_two_back: "drawn_two_back".into(),
            position: "position".into(),
            velocity: "velocity".into(),
            facing: "facing".into(),
            radius: "radius".into(),
            mass: "mass".into(),
            active: "active".into(),
            flags: "flags".into(),
            admin: "admin".into(),
            tick: "tick".into(),
            alive: "alive".into(),
        }
    }
}

pub(crate) fn read<T: FromGodot>(from: &Gd<Object>, name: &StringName) -> Option<T> {
    from.get(name).try_to_relaxed::<T>().ok()
}

pub(crate) fn v2(v: Vector2) -> V2 {
    V2::new(v.x, v.y)
}

pub(crate) fn vector(v: V2) -> Vector2 {
    Vector2::new(v.x, v.y)
}

pub(crate) fn bounds(r: Rect2) -> Bounds {
    Bounds::new(v2(r.position), v2(r.size))
}

/// A piece, its state, and where its last tick started.
struct Body {
    piece: Gd<Object>,
    state: Gd<Object>,
    drawn_from: Vector2,
    started: V2,
}

/// A monster as the eating and the flags see it.
struct Eater {
    monster: Gd<Object>,
    id: i64,
    flags: i64,
    pieces: AnyArray,
}

/// The tick's stages. [`Self::set_place`] first; the arena and the rules are kept between calls.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHunger {
    place: Place,
    rules: Rules,
    names: Option<Names>,
    pieces: Vec<Piece>,
    bodies: Vec<Body>,
    query: Vec<i64>,
    rocks: Vec<Rock>,
}

/// Where a piece is and how wide.
fn disc(names: &Names, piece: &Variant) -> Option<(V2, f64)> {
    let piece = piece.try_to::<Gd<Object>>().ok()?;
    let state: Gd<Object> = read(&piece, &names.state)?;
    Some((
        v2(read(&state, &names.position)?),
        read(&state, &names.radius)?,
    ))
}

/// The discs of `monster`'s pieces that may merge at `tick`.
fn ready_discs(names: &Names, monster: &Variant, tick: i64) -> Option<Vec<(V2, f64)>> {
    let monster = monster.try_to::<Gd<Object>>().ok()?;
    let pieces: AnyArray = read(&monster, &names.pieces)?;
    let mut out = Vec::new();
    if pieces.len() < 2 {
        return Some(out);
    }
    for piece in pieces.iter_shared() {
        let own = piece.try_to::<Gd<Object>>().ok()?;
        if tick >= read::<i64>(&own, &names.merge_tick)? {
            out.push(disc(names, &piece)?);
        }
    }
    Some(out)
}

/// The answer for "something did not read".
fn unread() -> PackedInt64Array {
    PackedInt64Array::from(&[-2][..])
}

fn indexes(found: impl Iterator<Item = usize>) -> PackedInt64Array {
    let out: Vec<i64> = found.map(|i| i as i64).collect();
    PackedInt64Array::from(&out[..])
}

/// The elements of `of` at `places`, in an array of `of`'s own element type, which a script hands on as its typed list.
fn chosen(of: &AnyArray, places: &PackedInt64Array) -> AnyArray {
    let mut out = of.duplicate_shallow();
    out.clear();
    let target = out.to_variant();
    for at in places.as_slice() {
        if let Some(one) = usize::try_from(*at).ok().and_then(|at| of.get(at)) {
            target.call("append", &[one]);
        }
    }
    out
}

/// The effect bits of a monster's `effects` (flag to the tick it runs out) at `tick`.
fn effect_flags(effects: &AnyDictionary, tick: i64) -> Option<i64> {
    let mut bits = 0;
    if effects.is_empty() {
        return Some(bits);
    }
    for flag in [RUSH, MAW, RIND, FROSTED, PROTECTED] {
        if let Some(until) = effects.get(&flag.to_variant())
            && until.try_to::<i64>().ok()? > tick
        {
            bits |= flag;
        }
    }
    Some(bits)
}

fn eaters(names: &Names, monsters: &AnyArray, tick: i64) -> Option<Vec<Eater>> {
    let mut out = Vec::with_capacity(monsters.len());
    for monster in monsters.iter_shared() {
        let monster = monster.try_to::<Gd<Object>>().ok()?;
        out.push(Eater {
            id: read(&monster, &names.id)?,
            flags: effect_flags(&read(&monster, &names.effects)?, tick)?,
            pieces: read(&monster, &names.pieces)?,
            monster,
        });
    }
    Some(out)
}

/// The pieces of one monster with their states, for `sweep`.
struct Marked {
    state: Gd<Object>,
    id: i64,
    mass: f64,
    flags: i64,
    bits: i64,
}

fn marked(names: &Names, eater: &Eater, tick: i64) -> Option<Vec<Marked>> {
    let mut out = Vec::with_capacity(eater.pieces.len());
    for piece in eater.pieces.iter_shared() {
        let piece = piece.try_to::<Gd<Object>>().ok()?;
        let state: Gd<Object> = read(&piece, &names.state)?;
        let flags: i64 = read(&state, &names.flags)?;
        let mut bits = eater.flags | (flags & BURST);
        if tick >= read::<i64>(&piece, &names.merge_tick)? {
            bits |= MERGE_READY;
        }
        out.push(Marked {
            id: read(&piece, &names.id)?,
            mass: read(&state, &names.mass)?,
            state,
            flags,
            bits,
        });
    }
    let masses: Vec<(i64, f64)> = out.iter().map(|m| (m.id, m.mass)).collect();
    if let Some(carrier) = rider(&masses) {
        let id = masses[carrier].0;
        for piece in out.iter_mut().filter(|m| m.id == id) {
            piece.bits |= RIDER;
        }
    }
    Some(out)
}

impl GSSimHunger {
    /// Reads `roam`'s pieces into `self`; `None` leaves the world untouched.
    fn gather(
        &mut self,
        mut left: impl Iterator<Item = Variant>,
        rows: &[f64],
        adopt: bool,
    ) -> Option<()> {
        let names = self.names.get_or_insert_with(Names::new);
        self.pieces.clear();
        self.bodies.clear();
        for row in rows.as_chunks::<ROW>().0 {
            let count = row[0] as usize;
            let admin = row[6] as i64 & ADMIN_ALL;
            for _ in 0..count {
                let piece = left.next()?.try_to::<Gd<Object>>().ok()?;
                let state: Gd<Object> = read(&piece, &names.state)?;
                let at = v2(read(&state, &names.position)?);
                let mut velocity = v2(read(&state, &names.velocity)?);
                let bits = if adopt {
                    admin
                } else {
                    read(&state, &names.admin)?
                };
                if adopt && bits & FREEZE != 0 {
                    velocity = V2::ZERO;
                }
                let (id, merge_tick) = if count > 1 {
                    (read(&piece, &names.id)?, read(&piece, &names.merge_tick)?)
                } else {
                    (0, 0)
                };
                self.pieces.push(Piece {
                    id,
                    merge_tick,
                    at,
                    velocity,
                    facing: f64::NAN,
                    radius: read(&state, &names.radius)?,
                    mass: read(&state, &names.mass)?,
                    active: read(&state, &names.active)?,
                    admin: bits,
                });
                self.bodies.push(Body {
                    drawn_from: read(&piece, &names.drawn_from)?,
                    started: at,
                    piece,
                    state,
                });
            }
        }
        left.next().is_none().then_some(())
    }

    /// Writes `roam`'s answer onto the pieces and lets go of them.
    fn give_back(&mut self, tick: i64, adopt: bool) {
        let names = self.names.get_or_insert_with(Names::new);
        for (now, body) in self.pieces.iter().zip(self.bodies.drain(..)) {
            let Body {
                mut piece,
                mut state,
                drawn_from,
                started,
            } = body;
            piece.set(&names.drawn_two_back, &drawn_from.to_variant());
            piece.set(&names.drawn_from, &vector(started).to_variant());
            state.set(&names.position, &vector(now.at).to_variant());
            state.set(&names.velocity, &vector(now.velocity).to_variant());
            if adopt {
                state.set(&names.admin, &now.admin.to_variant());
            }
            if now.active {
                state.set(&names.tick, &tick.to_variant());
                state.set(&names.mass, &now.mass.to_variant());
                state.set(&names.radius, &now.radius.to_variant());
            }
            // Not a number until the motor turned the piece.
            if !now.facing.is_nan() {
                state.set(&names.facing, &now.facing.to_variant());
            }
        }
    }

    /// Every piece as an eater and a meal, in id order.
    fn diners(
        &mut self,
        monsters: &AnyArray,
        tick: i64,
        ratio: f64,
        maw: f64,
    ) -> Option<Vec<Diner>> {
        let names = self.names.get_or_insert_with(Names::new);
        let mut out = Vec::new();
        for eater in eaters(names, monsters, tick)? {
            let ratio = ratio * if eater.flags & MAW != 0 { maw } else { 1.0 };
            for piece in eater.pieces.iter_shared() {
                let piece = piece.try_to::<Gd<Object>>().ok()?;
                let state: Gd<Object> = read(&piece, &names.state)?;
                out.push(Diner {
                    id: read(&piece, &names.id)?,
                    owner: eater.id,
                    at: v2(read(&state, &names.position)?),
                    radius: read(&state, &names.radius)?,
                    mass: read(&state, &names.mass)?,
                    protected: eater.flags & PROTECTED != 0,
                    ratio,
                });
            }
        }
        out.sort_by_key(|d| d.id);
        Some(out)
    }
}

#[godot_api]
impl GSSimHunger {
    /// Where and by what rules the next ticks happen: `rules` in `gs_sim_hunger::Rules::from_row`'s order, the arena's
    /// bounds, the motor body's (`bodied` false for a motor without one; a size of zero is no bounds) and the rocks as
    /// x, y, radius. False, and nothing kept, when `rules` is not that long.
    #[func]
    pub(crate) fn set_place(
        &mut self,
        rules: PackedFloat64Array,
        arena: Rect2,
        body: Rect2,
        bodied: bool,
        rocks: PackedVector3Array,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimHunger.set_place");
        let Some(rules) = Rules::from_row(rules.as_slice()) else {
            return false;
        };
        self.rules = rules;
        self.place.arena = bounds(arena);
        self.place.body = (bodied && body.size != Vector2::ZERO).then(|| bounds(body));
        self.place.delta = delta;
        self.place.rocks.clear();
        self.place
            .rocks
            .extend(rocks.as_slice().iter().map(|r| (V2::new(r.x, r.y), r.z)));
        true
    }

    /// Everything edible (an id of `edible_from` or more) under each piece, as pairs of the piece's id and the edible's,
    /// the pieces in id order and each one's in the grid's. Empty when something did not read.
    #[func]
    pub(crate) fn meals(
        &mut self,
        grid: Gd<GSSimGrid2D>,
        monsters: AnyArray,
        overlap: f64,
        edible_from: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.meals");
        let Some(diners) = self.diners(&monsters, 0, 1.0, 1.0) else {
            return PackedInt64Array::new();
        };
        let grid = grid.bind();
        let mut out = Vec::new();
        for d in &diners {
            self.query.clear();
            grid.kernel()
                .query_circle(d.at.x, d.at.y, d.radius * overlap, d.id, &mut self.query);
            for &id in self.query.iter().filter(|&&id| id >= edible_from) {
                out.extend([d.id, id]);
            }
        }
        PackedInt64Array::from(&out[..])
    }

    /// Every other monster's piece (an id below `piece_limit`) in reach of a piece, as pairs of eater and other, from the
    /// first piece that could eat where they stand on, whoever may be harmed: no piece before it eats. In id order, each
    /// eater's in the grid's. Who eats whom is the script's rule. Empty for no eater or when something did not read.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prey_pairs(
        &mut self,
        grid: Gd<GSSimGrid2D>,
        monsters: AnyArray,
        tick: i64,
        overlap: f64,
        ratio: f64,
        maw: f64,
        piece_limit: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.prey_pairs");
        let Some(diners) = self.diners(&monsters, tick, ratio, maw) else {
            return PackedInt64Array::new();
        };
        let Some(first) = first_hunter(&diners, overlap) else {
            return PackedInt64Array::new();
        };
        let grid = grid.bind();
        let mut out = Vec::new();
        for d in &diners[first..] {
            self.query.clear();
            grid.kernel()
                .query_circle(d.at.x, d.at.y, d.radius * overlap, d.id, &mut self.query);
            for &id in self.query.iter().filter(|&&id| id < piece_limit) {
                // `diners` are sorted by id.
                let found = diners.binary_search_by_key(&id, |other| other.id);
                if found.is_ok_and(|i| diners[i].owner != d.owner) {
                    out.extend([d.id, id]);
                }
            }
        }
        PackedInt64Array::from(&out[..])
    }

    /// `HungryWorld._sync_flags`, and each monster's mass in order. Empty when something did not read.
    #[func]
    pub(crate) fn sweep(&mut self, monsters: AnyArray, tick: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimHunger.sweep");
        let names = self.names.get_or_insert_with(Names::new);
        let rows: Option<Vec<(Eater, Vec<Marked>)>> =
            eaters(names, &monsters, tick).and_then(|all| {
                all.into_iter()
                    .map(|e| marked(names, &e, tick).map(|m| (e, m)))
                    .collect()
            });
        let mut masses = Vec::new();
        for (mut eater, pieces) in rows.unwrap_or_default() {
            eater.monster.set(&names.flags, &eater.flags.to_variant());
            let mut mass = 0.0;
            for mut piece in pieces {
                mass += piece.mass;
                if piece.bits != piece.flags {
                    piece.state.set(&names.flags, &piece.bits.to_variant());
                }
            }
            masses.push(mass);
        }
        PackedFloat64Array::from(&masses[..])
    }

    /// Which monsters, by index, have two pieces that `_resolve_merges` would merge now: both past their merge tick
    /// and the nearer than the wider one's radius. -2 alone when something did not read.
    #[func]
    fn mergers(&mut self, monsters: AnyArray, tick: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.mergers");
        let names = self.names.get_or_insert_with(Names::new);
        let mut out = Vec::new();
        for (i, monster) in monsters.iter_shared().enumerate() {
            let Some(ready) = ready_discs(names, &monster, tick) else {
                return unread();
            };
            let touching = ready.iter().enumerate().any(|(a, first)| {
                ready[a + 1..].iter().any(|second| {
                    f64::from(first.0.minus(second.0).length()) <= first.1.max(second.1)
                })
            });
            if touching {
                out.push(i);
            }
        }
        indexes(out.into_iter())
    }

    /// Which of `pieces`, by index, are still in a rock after being pushed out and held in the arena, as
    /// `HungryWorld.wedged_depth` measures it. -2 alone when something did not read.
    #[func]
    pub(crate) fn wedged(
        &mut self,
        pieces: AnyArray,
        arena: Rect2,
        blocks: PackedVector3Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHunger.wedged");
        fill(&mut self.rocks, &blocks);
        let names = self.names.get_or_insert_with(Names::new);
        let all: Option<Vec<(V2, f64)>> = pieces.iter_shared().map(|p| disc(names, &p)).collect();
        let Some(all) = all else {
            return unread();
        };
        let arena = bounds(arena);
        indexes(
            all.iter()
                .enumerate()
                .filter(|(_, (at, radius))| {
                    wedged_depth(*at, *radius, arena, &self.rocks) > WEDGED_DEPTH
                })
                .map(|(i, _)| i),
        )
    }
}
