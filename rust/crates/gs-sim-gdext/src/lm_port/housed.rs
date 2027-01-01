//! `GSSimLookAtMeHoused`: which of Look At Me's players stand in a house this tick, each with their level's scene, as the
//! two lists `GSSimWitches` takes for its doors and its watch.

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::prelude::*;

use crate::any_dict::read as plain;
use crate::names::{held, names, read, read_dict, write};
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
        let native = gate
            .is_valid()
            .then(|| gate.object())
            .flatten()
            .and_then(|o| o.try_cast::<GSSimLookAtMeHarmGate>().ok());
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
                } else if let Some(native) = &native {
                    native
                        .bind()
                        .allowed(&read::<Variant>(&player, &k.player_key))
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

/// The server module's rules a mod may have changed.
static MODULE: Stock = Stock::new(
    "gs_game_module.gd",
    &["can_peer_be_harmed", "can_be_harmed", "is_loading"],
);

names!(GateKeys {
    bridge,
    roster,
    can_peer_be_harmed,
    _peer_of_key,
    _peer_seat,
    _loading
});

/// `LmGame.harm_gate` of a server: a seat behind its client's loading cover is not caught. The module's script answers
/// only when a mod changed its rule. The module keeps this object; a callable does not.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMeHarmGate {
    module: Option<Obj>,
    k: GateKeys,
}

#[godot_api]
impl GSSimLookAtMeHarmGate {
    #[func]
    fn follow(&mut self, module: Obj) {
        crate::calls::hit("GSSimLookAtMeHarmGate.follow");
        self.module = Some(module);
    }

    /// Whether the player `key` may be caught now.
    #[func]
    fn allows(&self, key: Variant) -> bool {
        crate::calls::hit("GSSimLookAtMeHarmGate.allows");
        self.allowed(&key)
    }
}

impl GSSimLookAtMeHarmGate {
    fn allowed(&self, key: &Variant) -> bool {
        let k = &self.k;
        let Some(mut module) = self.module.clone().filter(|m| m.is_instance_valid()) else {
            return true;
        };
        let Some(bridge) = held::<Object>(&module, &k.bridge) else {
            return true;
        };
        let peer = plain(read_dict(&bridge, &k._peer_of_key))
            .get(key)
            .map_or(0, |v| v.try_to_relaxed::<i64>().unwrap_or_default());
        if peer <= 0 {
            return true;
        }
        if MODULE.own(&module) != 0 {
            return module
                .call(&k.can_peer_be_harmed, &[peer.to_variant()])
                .booleanize();
        }
        let Some(roster) = held::<Object>(&module, &k.roster) else {
            return true;
        };
        let seat = plain(read_dict(&roster, &k._peer_seat))
            .get(peer)
            .map_or(-1, |v| v.try_to_relaxed::<i64>().unwrap_or(-1));
        seat < 0 || !plain(read_dict(&roster, &k._loading)).contains_key(seat)
    }
}
