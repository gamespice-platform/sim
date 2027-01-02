//! gs-team's rules asked per pair, viewer or participant: who blocks whom, and who a spectator may watch. The
//! scripts keep the requests, the cvars, the sides and everything that happens once per event.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

mod spectate;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::RefCounted;
use godot::prelude::*;

use crate::names::{held, names, read, read_array, read_dict};
use crate::stock::Stock;

names!(Keys {
    config,
    team_block,
    enemy_block,
    scope,
    side_fn,
    team_set,
    overrides = "_overrides",
    teams,
    id,
    playing,
    is_playing,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

type Obj = Gd<Object>;

static SET: Stock = Stock::new("gs_team_set.gd", &["is_playing"]);

/// `GSTeamBlockRules.Relation`.
const TEAM: i64 = 0;
const ENEMY: i64 = 1;

/// `GSTeamSet.is_playing(side)`.
pub(crate) fn is_playing(set: &Obj, side: &StringName) -> bool {
    KEYS.with(|k| {
        if SET.own(set) != 0 {
            return set
                .clone()
                .call(&k.is_playing, &[side.to_variant()])
                .booleanize();
        }
        read_array(set, &k.teams)
            .iter_shared()
            .filter_map(|v| v.try_to::<Obj>().ok())
            .find(|team| read::<StringName>(team, &k.id) == *side)
            .is_some_and(|team| read::<bool>(&team, &k.playing))
    })
}

/// Whether at least two sides of `set` play.
pub(crate) fn two_playing(set: &Obj) -> bool {
    KEYS.with(|k| {
        read_array(set, &k.teams)
            .iter_shared()
            .filter_map(|v| v.try_to::<Obj>().ok())
            .filter(|team| read::<bool>(team, &k.playing))
            .nth(1)
            .is_some()
    })
}

/// Whose request counts for a player: its own, or with `mp_blockscope 1` its side's.
fn holder_of(key: &str, side: &str, scope: i64) -> GString {
    if scope == 1 && !side.is_empty() {
        GString::from(&format!("t:{side}"))
    } else {
        GString::from(key)
    }
}

/// What `holder` asked for, teammates then enemies: -1 nothing, 0 pass, 1 block.
fn wish(overrides: &AnyDictionary, holder: &GString) -> [i64; 2] {
    let held = overrides
        .get(holder)
        .and_then(|v| v.try_to::<AnyArray>().ok());
    let Some(held) = held else {
        return [-1, -1];
    };
    let at = |i: usize| {
        held.get(i)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(-1)
    };
    [at(0), at(1)]
}

/// Whether two players block, from what holds for everybody and what both asked for.
pub(crate) fn settle(base: bool, a: i64, b: i64) -> bool {
    if base {
        a != 0 && b != 0
    } else {
        a == 1 && b == 1
    }
}

/// The wishes of a whole roster at once: `keys` and `sides` one per player.
#[cfg(feature = "motor")]
pub(crate) fn wishes(
    overrides: &AnyDictionary,
    keys: &[i64],
    sides: &[String],
    scope: i64,
) -> Vec<[i64; 2]> {
    keys.iter()
        .zip(sides)
        .map(|(key, side)| wish(overrides, &holder_of(&key.to_string(), side, scope)))
        .collect()
}

/// The base of `GSTeamBlockRules`: the answers for a pair. FC's players' loop files a whole roster instead
/// (`GSSimHullWorld`), and asks nothing here.
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimTeamBlockRules {
    base: Base<RefCounted>,
}

fn side_text(rules: &Obj, key: &Variant, k: &Keys) -> String {
    let side_fn = read_callable(rules, &k.side_fn);
    if !side_fn.is_valid() {
        return String::new();
    }
    let side = side_fn.call(std::slice::from_ref(key));
    if side.is_nil() {
        String::new()
    } else {
        side.stringify().to_string()
    }
}

fn read_callable(of: &Obj, name: &StringName) -> Callable {
    of.get(name)
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid())
}

fn relation_of(rules: &Obj, side_a: &str, side_b: &str, k: &Keys) -> i64 {
    if side_a.is_empty() || side_a != side_b {
        return ENEMY;
    }
    match held::<Object>(rules, &k.team_set) {
        Some(set) if !two_playing(&set) || !is_playing(&set, &StringName::from(side_a)) => ENEMY,
        _ => TEAM,
    }
}

#[godot_api]
impl GSSimTeamBlockRules {
    /// Whether [param a] and [param b] are teammates (0) or enemies (1).
    #[func(gd_self)]
    fn relation(this: Gd<Self>, a: Variant, b: Variant) -> i64 {
        crate::calls::hit("GSSimTeamBlockRules.relation");
        let rules = this.upcast::<Object>();
        KEYS.with(|k| {
            let (side_a, side_b) = (side_text(&rules, &a, k), side_text(&rules, &b, k));
            relation_of(&rules, &side_a, &side_b, k)
        })
    }

    /// Whether [param a] and [param b] stop at each other.
    #[func(gd_self)]
    fn blocks(this: Gd<Self>, a: Variant, b: Variant) -> bool {
        crate::calls::hit("GSSimTeamBlockRules.blocks");
        let rules = this.upcast::<Object>();
        KEYS.with(|k| {
            let Some(config) = held::<Object>(&rules, &k.config) else {
                return true;
            };
            let same = read::<bool>(&config, &k.team_block);
            let other = read::<bool>(&config, &k.enemy_block);
            let overrides = read_dict(&rules, &k.overrides);
            if overrides.is_empty() && same == other {
                return same;
            }
            let (side_a, side_b) = (side_text(&rules, &a, k), side_text(&rules, &b, k));
            let rel = relation_of(&rules, &side_a, &side_b, k);
            let base = if rel == TEAM { same } else { other };
            if overrides.is_empty() {
                return base;
            }
            let scope = read::<i64>(&config, &k.scope);
            let asked = |key: &Variant, side: &str| {
                let holder = holder_of(&key.stringify().to_string(), side, scope);
                wish(&overrides, &holder)[rel as usize]
            };
            settle(base, asked(&a, &side_a), asked(&b, &side_b))
        })
    }

    /// What [param key] asked for [param rel]: -1 nothing, 0 pass, 1 block.
    #[func(gd_self)]
    fn requested(this: Gd<Self>, key: Variant, rel: i64) -> i64 {
        crate::calls::hit("GSSimTeamBlockRules.requested");
        let holder = Self::_holder(this.clone(), key);
        let rules = this.upcast::<Object>();
        let overrides = KEYS.with(|k| read_dict(&rules, &k.overrides));
        wish(&overrides, &holder)[usize::from(rel != TEAM)]
    }

    /// The side of [param key] by `side_fn`, "" for none.
    #[func(gd_self)]
    fn _side(this: Gd<Self>, key: Variant) -> GString {
        crate::calls::hit("GSSimTeamBlockRules._side");
        let rules = this.upcast::<Object>();
        KEYS.with(|k| GString::from(&side_text(&rules, &key, k)))
    }

    /// Whose request [param key]'s is: its own, or with `mp_blockscope 1` its side's.
    #[func(gd_self)]
    fn _holder(this: Gd<Self>, key: Variant) -> GString {
        crate::calls::hit("GSSimTeamBlockRules._holder");
        let rules = this.upcast::<Object>();
        KEYS.with(|k| {
            let scope = held::<Object>(&rules, &k.config).map_or(0, |c| read::<i64>(&c, &k.scope));
            let side = if scope == 1 {
                side_text(&rules, &key, k)
            } else {
                String::new()
            };
            holder_of(&key.stringify().to_string(), &side, scope)
        })
    }
}
