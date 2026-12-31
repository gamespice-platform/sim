//! The mode may replace a player's kit with the gun at their score, a
//! fixed list, or one seeded pick. Stock catalogues use text order for tags.
use super::{Obj, empty, flag, hold, inventory, obj, whole};
use crate::fc_tick::{global, path, roles, thrown_slot, who};
use crate::stock::Stock;
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "fc_game_combat.gd",
    &[
        "arm_for_mode",
        "_on_picked_up_level_kill",
        "_demote_for_melee",
    ],
);
static MODE: Stock = Stock::new("fc_mode.gd", &["arms_players", "pool_ids"]);
static CATALOGUE: Stock = Stock::new(
    "gs_weapon_catalogue.gd",
    &["ids_with_tag", "ids", "has", "get_def", "_ensure_indexed"],
);
static DEF: Stock = Stock::new("gs_weapon_def.gd", &["has_tag"]);
static BOARD: Stock = Stock::new("gs_scoreboard.gd", &["find"]);

fn record(board: &mut Obj, entity: i64) -> Option<Obj> {
    let key = GString::from(&entity.to_string());
    if BOARD.extends(board) && BOARD.own(board) == 0 {
        board
            .get("_records")
            .to::<VarDictionary>()
            .get(&key)?
            .try_to()
            .ok()
    } else {
        board.call("find", &vslice![key]).try_to().ok()
    }
}

fn tagged(def: &Obj, tag: &StringName) -> bool {
    if !DEF.extends(def) || DEF.own(def) != 0 {
        return def.clone().call("has_tag", &vslice![tag]).booleanize();
    }
    def.get("tags").to::<Array<StringName>>().contains(tag)
}

fn pool(mode: &mut Obj, catalogue: &Obj, entries: &PackedStringArray) -> Array<StringName> {
    let mut ids = Array::new();
    if !MODE.extends(mode)
        || MODE.own(mode) & 2 != 0
        || !CATALOGUE.extends(catalogue)
        || CATALOGUE.own(catalogue) != 0
        || !flag(catalogue, "_indexed")
    {
        return mode.call("pool_ids", &vslice![catalogue]).to();
    }
    let definitions = catalogue.get("_by_id").to::<VarDictionary>();
    let mut list: Vec<_> = definitions
        .keys_array()
        .iter_shared()
        .map(|v| v.to::<StringName>())
        .collect();
    list.sort_by_cached_key(|id| id.to_string());
    let hidden = global("res://game/fc_weapon_roles.gd")
        .map_or_else(VarDictionary::new, |roles| roles.get("hidden").to());
    for entry in entries.as_slice() {
        let text = entry.to_string();
        if let Some(tag) = text.strip_prefix("tag:") {
            let tag = StringName::from(tag);
            for id in &list {
                if !ids.contains(id)
                    && definitions
                        .get(id)
                        .and_then(|v| v.try_to::<Obj>().ok())
                        .is_some_and(|def| tagged(&def, &tag))
                {
                    ids.push(id);
                }
            }
        } else {
            let now = roles::replaced(&hidden, StringName::from(entry));
            if definitions.contains_key(&now) && !ids.contains(&now) {
                ids.push(&now);
            }
        }
    }
    ids
}

fn better(player: &Obj, hand: i64, slot: i64, thrown: i64) -> i64 {
    static PLAYER: Stock = Stock::new("fc_player_build.gd", &["_better_hand"]);
    if PLAYER.own(player) != 0 {
        return player
            .clone()
            .call("_better_hand", &vslice![hand, slot])
            .to();
    }
    if slot == thrown && hand > 0 {
        return hand;
    }
    if hand == 0 || hand == thrown || slot > hand {
        slot
    } else {
        hand
    }
}

pub(in crate::fc_tick) fn equip(game: &mut Obj, player: &mut Obj) {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("arm_for_mode", &vslice![player]);
        return;
    }
    stock(game, player);
}

fn stock(game: &mut Obj, player: &mut Obj) {
    let Some(mut mode) = obj(game, "mode") else {
        return;
    };
    let guns = mode.get("gun_game").to::<PackedStringArray>();
    let entries = mode.get("weapon_pool").to::<PackedStringArray>();
    let armed = if !MODE.extends(&mode) || MODE.own(&mode) & 1 != 0 {
        mode.call("arms_players", &[]).booleanize()
    } else {
        !guns.is_empty() || !entries.is_empty()
    };
    if !armed || !who::living(player) {
        return;
    }
    let Some(mut arsenal) = obj(player, "arsenal") else {
        return;
    };
    let Some(catalogue) = obj(&arsenal, "catalogue") else {
        return;
    };
    let entity = whole(player, "player_id");
    let mut give = game.get("_arm_give").to::<Array<StringName>>();
    give.clear();
    if !guns.is_empty() {
        let level = path(game, &["match_node", "scoreboard"])
            .and_then(|mut board| record(&mut board, entity))
            .map_or(0, |row| whole(&row, "score"));
        give.push(&StringName::from(
            &guns[level.clamp(0, guns.len() as i64 - 1) as usize],
        ));
    } else {
        let pool = pool(&mut mode, &catalogue, &entries);
        if flag(&mode, "pool_random") && !pool.is_empty() {
            let mut rng = game.get("_arm_rng").to::<Gd<RandomNumberGenerator>>();
            rng.set_seed(entity.wrapping_mul(7919).wrapping_add(whole(game, "_tick")) as u64);
            let picked = rng.randi_range(0, pool.len() as i32 - 1) as usize;
            give.push(&pool.at(picked));
        } else {
            give.extend(pool.iter_shared());
        }
    }
    empty(player, &mut arsenal);
    game.get("gungame_picked")
        .to::<VarDictionary>()
        .remove(entity);
    let mut hand = 0;
    let thrown = thrown_slot().map_or(4, |v| v.to::<i64>());
    for id in give.iter_shared() {
        let Some(def) = inventory::definition(&arsenal, &id) else {
            continue;
        };
        if flag(&inventory::give(&mut arsenal, &id, true), "ok") {
            hand = better(player, hand, whole(&def, "slot"), thrown);
        }
    }
    if flag(&mode, "pool_keeps_melee")
        && !crate::held_slot::has_slot(&arsenal, 1)
        && let Some(knife) = super::defaults(player).first()
    {
        inventory::give(&mut arsenal, knife, true);
    }
    if hand > 0 {
        hold(player, hand);
    }
}

fn level(game: &Obj, damage: &Obj, killer: &Obj, demote: bool) {
    let Some(mode) = obj(game, "mode") else {
        return;
    };
    let Some(mut board) = path(game, &["match_node", "scoreboard"]) else {
        return;
    };
    let entity = whole(damage, if demote { "victim" } else { "attacker" });
    if demote {
        if !flag(&mode, "gun_game_melee_demotes") {
            return;
        }
    } else if flag(game, "gungame_drop_pickup_counts_level")
        || !game
            .get("gungame_picked")
            .to::<VarDictionary>()
            .get(entity)
            .is_some_and(|v| v.booleanize())
    {
        return;
    }
    let Some(arsenal) = obj(killer, "arsenal") else {
        return;
    };
    let id = damage.get("weapon_id").to::<StringName>();
    if id.is_empty() {
        return;
    }
    let melee =
        inventory::definition(&arsenal, &id).is_some_and(|def| tagged(&def, &"melee".into()));
    if demote != melee {
        return;
    }
    let Some(mut row) = record(&mut board, entity) else {
        return;
    };
    let score = whole(&row, "score");
    if score <= 0 {
        return;
    }
    if !demote {
        let guns = mode.get("gun_game").to::<PackedStringArray>();
        if guns.is_empty()
            || id == StringName::from(&guns[(score - 1).min(guns.len() as i64 - 1) as usize])
        {
            return;
        }
    }
    row.set("score", &(score - 1).to_variant());
    board.emit_signal("score_changed", &vslice![row]);
}

pub(in crate::fc_tick) fn gun_game(game: &mut Obj, damage: &Obj, killer: &mut Obj) {
    let own = if GAME.extends(game) {
        GAME.own(game)
    } else {
        u32::MAX
    };
    if own & 2 != 0 {
        game.call("_on_picked_up_level_kill", &vslice![damage, killer]);
    } else {
        level(game, damage, killer, false);
    }
    equip(game, killer);
    if own & 4 != 0 {
        game.call("_demote_for_melee", &vslice![damage, killer]);
    } else {
        level(game, damage, killer, true);
    }
}

#[godot_api(secondary)]
impl who::GSSimFcWho {
    #[func]
    fn arm_for_mode(mut game: Obj, player: Option<Obj>) {
        if let Some(mut player) = player {
            stock(&mut game, &mut player);
        }
    }
}
