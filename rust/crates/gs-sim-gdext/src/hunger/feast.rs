//! `GSSimHungerFeast`: Hungario's monsters eating each other, and the thrown things a client lost the end of.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::{MAW, PROTECTED};
use crate::names::{alive, names, read, read_dict};

type Obj = Gd<Object>;

names!(Keys {
    _absorb,
    _monsters,
    _pieces,
    eat_overlap,
    eat_ratio,
    effects,
    id,
    loading_fn,
    mass,
    mass_rules,
    owner_id,
    position,
    radius,
    spawn_tick,
    state,
    tunables,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Stateless, so the world's script may call back while it swallows somebody.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungerFeast {}

#[godot_api]
impl GSSimHungerFeast {
    /// Eats what may be eaten of `pairs` (eater piece and prey piece, from `GSSimHunger.prey_pairs`), in their order.
    /// Everything is read as the meal before left it, and a piece is eaten once. `maw` is the fruit's ratio multiplier.
    #[func]
    pub(crate) fn feast(
        &self,
        mut world: Gd<Object>,
        pairs: PackedInt64Array,
        tick: i64,
        maw: f64,
    ) {
        crate::calls::hit("GSSimHungerFeast.feast");
        if pairs.is_empty() {
            return;
        }
        KEYS.with(|k| {
            let rules = alive::<Object>(&world, &k.tunables)
                .and_then(|tunables| alive::<Object>(&tunables, &k.mass_rules));
            let Some(rules) = rules else {
                return;
            };
            let ratio = read::<f64>(&rules, &k.eat_ratio);
            let overlap = read::<f64>(&rules, &k.eat_overlap);
            let mut eaten: Vec<i64> = Vec::new();
            for pair in pairs.as_slice().chunks_exact(2) {
                if eaten.contains(&pair[0]) || eaten.contains(&pair[1]) {
                    continue;
                }
                let pieces = read_dict(&world, &k._pieces);
                let (Some(eater), Some(prey)) = (
                    Side::of(k, &world, &pieces, pair[0]),
                    Side::of(k, &world, &pieces, pair[1]),
                ) else {
                    continue;
                };
                if has(k, &eater.monster, PROTECTED, tick)
                    || has(k, &prey.monster, PROTECTED, tick)
                    || loading(k, &world, &prey.monster)
                {
                    continue;
                }
                let needs = ratio
                    * if has(k, &eater.monster, MAW, tick) {
                        maw
                    } else {
                        1.0
                    };
                if read::<f64>(&eater.state, &k.mass) < read::<f64>(&prey.state, &k.mass) * needs {
                    continue;
                }
                let apart = read::<Vector2>(&eater.state, &k.position)
                    .distance_to(read(&prey.state, &k.position));
                if f64::from(apart) > read::<f64>(&eater.state, &k.radius) * overlap {
                    continue;
                }
                eaten.push(pair[1]);
                #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
                crate::gs_net::hungry::meals::absorb(&mut world, &eater.piece, &prey.piece, &rules);
                #[cfg(not(all(feature = "hunger", feature = "motor2d", feature = "net_bits")))]
                world.call(&k._absorb, vslice![eater.piece, prey.piece, rules]);
            }
        });
    }

    /// Forgets the throws of `shots` (id to shot) that have flown further than `range` at `speed`: the server's word
    /// that they landed was lost.
    #[func]
    pub(crate) fn forget_throws(
        &self,
        shots: AnyDictionary,
        tick: i64,
        rate: i64,
        speed: f64,
        range: f64,
    ) {
        crate::calls::hit("GSSimHungerFeast.forget_throws");
        if shots.is_empty() {
            return;
        }
        KEYS.with(|k| {
            let mut gone = Vec::new();
            for (id, shot) in shots.iter_shared() {
                let Ok(shot) = shot.try_to::<Obj>() else {
                    continue;
                };
                let flown = (tick - read::<i64>(&shot, &k.spawn_tick)).max(0);
                if speed * flown as f64 / rate.max(1) as f64 > range {
                    gone.push(id);
                }
            }
            for id in gone {
                shots.to_variant().call("erase", &[id]);
            }
        });
    }
}

/// One side of a meal.
struct Side {
    piece: Obj,
    state: Obj,
    monster: Obj,
}

impl Side {
    fn of(k: &Keys, world: &Obj, pieces: &AnyDictionary, id: i64) -> Option<Self> {
        let piece = pieces.get(&id.to_variant())?.try_to::<Obj>().ok()?;
        let state = alive::<Object>(&piece, &k.state)?;
        let monster = read_dict(world, &k._monsters)
            .get(&piece.get(&k.owner_id))?
            .try_to::<Obj>()
            .ok()?;
        Some(Self {
            piece,
            state,
            monster,
        })
    }
}

/// `HungryMonster.has_effect`.
fn has(k: &Keys, monster: &Obj, flag: i64, tick: i64) -> bool {
    read_dict(monster, &k.effects)
        .get(&flag.to_variant())
        .and_then(|until| until.try_to::<i64>().ok())
        .unwrap_or(0)
        > tick
}

/// Whether a monster's client is behind its loading cover, so nobody may eat them.
fn loading(k: &Keys, world: &Obj, monster: &Obj) -> bool {
    let asks = read_callable(k, world);
    asks.is_some_and(|asks| asks.call(&[monster.get(&k.id)]).booleanize())
}

fn read_callable(k: &Keys, world: &Obj) -> Option<Callable> {
    world
        .get(&k.loading_fn)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}
