//! `GSTeamManager`'s lists and balancing, and `GSMatch._forget_freed_spawns`. What a game may override
//! (`playing_team_ids`, `team`, `count_on`, `is_balanced`, `_place`) is still asked of the manager.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::GSSimMatchTick;
use crate::names::read;
use crate::stock::Stock;

type Obj = Gd<Object>;

/// Passes of one rebalance: a full team and a grace period can leave it unbalanceable.
const PASSES: usize = 32;

static SIDE: Stock = Stock::new(
    "gs_team_manager.gd",
    &["team", "_ensure_indexed", "reindex"],
);

fn int_of(value: &Variant) -> i64 {
    value.try_to_relaxed::<i64>().unwrap_or(0)
}

/// The ids `manager.playing_team_ids()` gives.
fn playing(manager: &mut Obj) -> Vec<i64> {
    manager
        .call("playing_team_ids", &[])
        .to::<AnyArray>()
        .iter_shared()
        .map(|id| int_of(&id))
        .collect()
}

fn count_on(manager: &mut Obj, id: i64) -> i64 {
    int_of(&manager.call("count_on", &[id.to_variant()]))
}

#[godot_api(secondary)]
impl GSSimMatchTick {
    /// `GSTeamManager.reindex`.
    #[func]
    fn index_teams(teams: AnyArray, mut by_id: VarDictionary) {
        crate::calls::hit("GSSimMatchTick.index_teams");
        by_id.clear();
        for entry in teams.iter_shared() {
            let Ok(team) = entry.try_to::<Obj>() else {
                continue;
            };
            let id = read::<i64>(&team, &StringName::from("id"));
            if id > 0 {
                by_id.set(id, &team);
            }
        }
    }

    /// `GSTeamManager.team_ids`, off its index.
    #[func]
    fn sorted_team_ids(by_id: VarDictionary, mut out: Array<i64>) {
        crate::calls::hit("GSSimMatchTick.sorted_team_ids");
        let mut ids: Vec<i64> = by_id.keys_shared().map(|key| int_of(&key)).collect();
        ids.sort_unstable();
        for id in ids {
            out.push(id);
        }
    }

    /// `GSTeamManager.playing_team_ids`: every id but the spectators'.
    #[func]
    fn sides_playing(mut manager: Obj, mut out: Array<i64>) {
        crate::calls::hit("GSSimMatchTick.sides_playing");
        let ids = manager.call("team_ids", &[]).to::<AnyArray>();
        let indexed = SIDE.extends(&manager) && SIDE.own(&manager) == 0;
        let by_id = indexed.then(|| manager.get("_by_id").to::<VarDictionary>());
        for id in ids.iter_shared() {
            let id = int_of(&id);
            let side = match &by_id {
                Some(by_id) => by_id.get(id),
                None => Some(manager.call("team", &[id.to_variant()])),
            };
            let spectates = side
                .and_then(|side| side.try_to::<Obj>().ok())
                .is_some_and(|side| read::<bool>(&side, &StringName::from("is_spectator")));
            if !spectates {
                out.push(id);
            }
        }
    }

    /// `GSTeamManager.is_balanced`.
    #[func]
    fn sides_balanced(mut manager: Obj) -> bool {
        crate::calls::hit("GSSimMatchTick.sides_balanced");
        let most = read::<i64>(&manager, &StringName::from("max_difference"));
        if most <= 0 {
            return true;
        }
        let counts: Vec<i64> = playing(&mut manager)
            .into_iter()
            .map(|id| count_on(&mut manager, id))
            .collect();
        match (counts.iter().min(), counts.iter().max()) {
            (Some(low), Some(high)) if counts.len() >= 2 => high - low <= most,
            _ => true,
        }
    }

    /// `GSTeamManager._extreme_team`: the fullest or emptiest side, the first on a tie; 0 with none.
    #[func]
    fn extreme_side(mut manager: Obj, largest: bool) -> i64 {
        crate::calls::hit("GSSimMatchTick.extreme_side");
        let mut best: Option<(i64, i64)> = None;
        for id in playing(&mut manager) {
            let count = count_on(&mut manager, id);
            let better = best.is_none_or(
                |(_, held)| {
                    if largest { count > held } else { count < held }
                },
            );
            if better {
                best = Some((id, count));
            }
        }
        best.map_or(0, |(id, _)| id)
    }

    /// `GSTeamManager._balance_candidate`: who has been on `from` longest and is out of the grace period.
    #[func]
    fn balance_candidate(manager: Obj, from: i64, tick: i64) -> GString {
        crate::calls::hit("GSSimMatchTick.balance_candidate");
        let Ok(mut board) = manager.get("scoreboard").try_to::<Obj>() else {
            return GString::new();
        };
        let grace = read::<i64>(&manager, &StringName::from("balance_grace_ticks"));
        let joined_at = manager.get("_joined_at").to::<VarDictionary>();
        let mut best: Option<(i64, GString)> = None;
        let records = board
            .call("players_on", &[from.to_variant()])
            .to::<AnyArray>();
        for record in records.iter_shared() {
            let Ok(record) = record.try_to::<Obj>() else {
                continue;
            };
            let key = read::<GString>(&record, &StringName::from("key"));
            let joined = joined_at.get(&key.to_variant()).map_or(0, |v| int_of(&v));
            if tick - joined < grace {
                continue;
            }
            let better = best.as_ref().is_none_or(|(held, name)| {
                joined < *held || (joined == *held && key.to_string() < name.to_string())
            });
            if better {
                best = Some((joined, key));
            }
        }
        best.map_or_else(GString::new, |(_, key)| key)
    }

    /// `GSTeamManager.rebalance`'s moves. `x` is how many moved; `y` is 1 when it stopped because
    /// everybody on the fuller side was inside the grace period.
    #[func]
    fn balance_sides(mut manager: Obj, tick: i64) -> Vector2i {
        crate::calls::hit("GSSimMatchTick.balance_sides");
        let mut moved = 0;
        for _ in 0..PASSES {
            if manager.call("is_balanced", &[]).booleanize() {
                break;
            }
            let largest = int_of(&manager.call("_extreme_team", &[true.to_variant()]));
            let smallest = int_of(&manager.call("_extreme_team", &[false.to_variant()]));
            if largest <= 0 || smallest <= 0 || largest == smallest {
                break;
            }
            let room = manager.call("_has_room", &[smallest.to_variant(), "".to_variant()]);
            if !room.booleanize() {
                break;
            }
            let victim = manager.call(
                "_balance_candidate",
                &[largest.to_variant(), tick.to_variant()],
            );
            if victim.to::<GString>().is_empty() {
                return Vector2i::new(moved, 1);
            }
            manager.call(
                "_place",
                &[
                    victim,
                    smallest.to_variant(),
                    tick.to_variant(),
                    true.to_variant(),
                ],
            );
            moved += 1;
        }
        Vector2i::new(moved, 0)
    }

    /// `GSMatch._forget_freed_spawns`: takes the freed spawn points out of the list.
    #[func]
    fn forget_freed(points: Variant) {
        crate::calls::hit("GSSimMatchTick.forget_freed");
        let list = points.to::<AnyArray>();
        for index in (0..list.len()).rev() {
            let live = list
                .at(index)
                .try_to::<Obj>()
                .is_ok_and(|point| point.is_instance_valid());
            if !live {
                points.call("remove_at", &[(index as i64).to_variant()]);
            }
        }
    }
}
