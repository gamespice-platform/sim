//! Fatal Contact's own ends of a round, asked every live tick: gun game (`fc_gun_game_rules.gd`) and control point
//! (`fc_cp_rules.gd`); and Zombie Zone's (`zz_rules.gd`), whose game decides. The scripts keep the settings and the
//! winner, which is asked once.

use super::{Keys, Look, NONE, SCORE, TIME, num, read, stock_outcome};
use crate::stock::Stock;
use godot::prelude::*;

const HOOKS: &[&str] = &["round_outcome", "_round_outcome"];
static GUN_GAME: Stock = Stock::new("fc_gun_game_rules.gd", HOOKS);
static CONTROL_POINT: Stock = Stock::new("fc_cp_rules.gd", HOOKS);
static ZOMBIE: Stock = Stock::new("zz_rules.gd", HOOKS);
static ZOMBIE_GAME: Stock = Stock::new("zz_game.gd", &["_decision"]);

/// `GSMatchRules.Outcome.CUSTOM`.
const CUSTOM: i64 = 5;

/// How the round stands under one of these modes' rules; `None` for any other rules, or a script that replaces them.
pub(super) fn outcome(k: &Keys, look: &mut Look, teams: &Variant) -> Option<i64> {
    let stock = |mode: &Stock, rules: &Gd<Object>| mode.extends(rules) && mode.own(rules) == 0;
    if stock(&GUN_GAME, &look.rules) {
        return Some(gun_game(k, look));
    }
    if stock(&CONTROL_POINT, &look.rules) {
        kept_by_holder(k, look);
        return Some(stock_outcome(k, look, teams));
    }
    if stock(&ZOMBIE, &look.rules) {
        return Some(zombie(k, look, teams));
    }
    None
}

/// Zombie Zone's game says when a round is over; only the backstop clock is left to the stock rules.
fn zombie(k: &Keys, look: &mut Look, teams: &Variant) -> i64 {
    let asks = look.rules.get("decision_fn").try_to::<Callable>();
    let Some(asks) = asks.ok().filter(Callable::is_valid) else {
        return NONE;
    };
    let game = asks
        .object()
        .filter(|_| asks.method_name() == Some(StringName::from("_decision")))
        .filter(|game| ZOMBIE_GAME.extends(game) && ZOMBIE_GAME.own(game) == 0);
    let decided = match game {
        Some(game) => game.get("_decided").booleanize(),
        None => asks
            .call(&[])
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|said| said.get("decided"))
            .is_some_and(|v| v.booleanize()),
    };
    if decided {
        CUSTOM
    } else {
        stock_outcome(k, look, teams)
    }
}

/// The clock has run out, on rules that have one.
fn out_of_time(k: &Keys, look: &Look) -> bool {
    let clock = num(&look.rules, &k.time_limit_sec);
    clock > 0.0 && look.seconds >= clock
}

/// The level is a player's own score, whether or not there are teams.
fn gun_game(k: &Keys, look: &mut Look) -> i64 {
    let limit = read::<i64>(&look.rules, &k.score_limit);
    if limit > 0 && look.table.bind_mut().table.best_score() >= limit {
        SCORE
    } else if out_of_time(k, look) {
        TIME
    } else {
        NONE
    }
}

/// The clock ran out level on a map one side began holding whole: that side kept it, and the round's one point says so.
fn kept_by_holder(k: &Keys, look: &mut Look) {
    let holder = look.rules.get("holder").try_to::<i64>().unwrap_or(0);
    if holder <= 0 || !out_of_time(k, look) {
        return;
    }
    let mut score = |side: i64| {
        let said = look.board.call(&k.team_score, &[side.to_variant()]);
        said.try_to::<i64>().unwrap_or(0)
    };
    if score(1) == score(2) {
        let point = [holder.to_variant(), 1.to_variant()];
        look.board.call("add_team_score", &point);
    }
}
