//! `GSSimLookAtMeHoused`: which of Look At Me's players stand in a house this tick, each with their level's scene, as the
//! two lists `GSSimWitches` takes for its doors and its watch.

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::prelude::*;

use crate::any_dict::read as plain;
use crate::names::{names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

static GAME: Stock = Stock::new("lm_game.gd", &["level_of", "can_be_harmed"]);
const HOUSES: u32 = 0b01;
const HARMS: u32 = 0b10;

names!(Keys {
    level,
    player_key,
    seen_by,
    level_of,
    can_be_harmed
});

fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMeHoused {
    /// Who stands in a house, and that house's level, place for place.
    #[var]
    pub(super) players: Array<Gd<Object>>,
    #[var]
    pub(super) houses: Array<Gd<Object>>,
    /// Each level of `houses` once.
    #[var]
    pub(super) distinct: Array<Gd<Object>>,
    /// Who has no level.
    #[var]
    pub(super) outside: VarArray,
    k: Keys,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimLookAtMeHoused {
    /// Sorts `who` by `levels` (number to scene). With `harms`, a player `gate` says nothing can harm is left out and seen
    /// by nobody; an invalid `gate` lets everybody be harmed. `game`'s own `level_of` and `can_be_harmed` are asked instead.
    #[func]
    pub(super) fn gather(
        &mut self,
        game: Gd<Object>,
        who: AnyArray,
        levels: AnyDictionary,
        harms: bool,
        gate: Callable,
    ) {
        crate::calls::hit("GSSimLookAtMeHoused.gather");
        let own = GAME.own(&game);
        let levels = plain(levels);
        let mut game = game;
        let mut players = Array::new();
        let mut houses = Array::new();
        let mut distinct: Array<Gd<Object>> = Array::new();
        let mut outside = VarArray::new();
        let mut met: Vec<InstanceId> = Vec::new();
        for value in who.iter_shared() {
            let Some(mut player) = object(&value) else {
                continue;
            };
            let k = &self.k;
            let level = if own & HOUSES != 0 {
                object(&game.call(&k.level_of, std::slice::from_ref(&value)))
            } else {
                levels
                    .get(read::<i64>(&player, &k.level))
                    .and_then(|v| object(&v))
            };
            let Some(level) = level else {
                outside.push(&value);
                continue;
            };
            if harms {
                let harmed = if own & HARMS != 0 {
                    let key = read::<Variant>(&player, &k.player_key);
                    game.call(&k.can_be_harmed, &[key]).booleanize()
                } else if gate.is_valid() {
                    gate.call(&[read::<Variant>(&player, &k.player_key)])
                        .booleanize()
                } else {
                    true
                };
                if !harmed {
                    write(&mut player, &k.seen_by, 0_i64);
                    continue;
                }
            }
            if !met.contains(&level.instance_id()) {
                met.push(level.instance_id());
                distinct.push(&level);
            }
            players.push(&player);
            houses.push(&level);
        }
        self.players = players;
        self.houses = houses;
        self.distinct = distinct;
        self.outside = outside;
    }
}
