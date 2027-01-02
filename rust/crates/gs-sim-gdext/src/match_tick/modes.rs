//! The modes' own ends of a round, asked every live tick: elimination (`gs_rules_elimination.gd`), Fatal Contact's gun
//! game and control point, Hungario's mass, and the games that decide for themselves (Zombie Zone, Deathrun, Prop Hunt,
//! Murder Mystery, Hide n Seek, Wipeout). The scripts keep the settings and the winner, which is asked once.

use super::{Keys, Look, NONE, SCORE, TIME, num, read, sides, stock_outcome};
use crate::game_frame::{float, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::prelude::*;

const HOOKS: &[&str] = &["round_outcome", "_round_outcome"];
const DECISION: &[&str] = &["_decision"];
static ELIMINATION: Stock = Stock::new("gs_rules_elimination.gd", HOOKS);
static GUN_GAME: Stock = Stock::new("fc_gun_game_rules.gd", HOOKS);
static CONTROL_POINT: Stock = Stock::new("fc_cp_rules.gd", HOOKS);
static HUNGRY: Stock = Stock::new("hungry_rules.gd", HOOKS);

/// The rules whose game says when a round is over, each with the game.
static DECIDED: [(Stock, Stock); 6] = [
    (
        Stock::new("zz_rules.gd", HOOKS),
        Stock::new("zz_game.gd", DECISION),
    ),
    (
        Stock::new("dr_rules.gd", HOOKS),
        Stock::new("dr_game.gd", DECISION),
    ),
    (
        Stock::new("ph_rules.gd", HOOKS),
        Stock::new("ph_game.gd", DECISION),
    ),
    (
        Stock::new("mm_rules.gd", HOOKS),
        Stock::new("mm_game.gd", DECISION),
    ),
    (
        Stock::new("hs_rules.gd", HOOKS),
        Stock::new("hs_game_state.gd", DECISION),
    ),
    (
        Stock::new("wo_rules.gd", HOOKS),
        Stock::new("wo_game.gd", DECISION),
    ),
];

/// `GSMatchRules.Outcome.ELIMINATION`.
const ELIMINATED: i64 = 3;
/// `GSMatchRules.Outcome.CUSTOM`.
const CUSTOM: i64 = 5;

fn stock(mode: &Stock, of: &Gd<Object>) -> bool {
    mode.extends(of) && mode.own(of) == 0
}

/// How the round stands under one of these modes' rules; `None` for any other rules, or a script that replaces them.
pub(super) fn outcome(k: &Keys, look: &mut Look, teams: &Variant) -> Option<i64> {
    if stock(&ELIMINATION, &look.rules) {
        return Some(elimination(k, look, teams));
    }
    if stock(&GUN_GAME, &look.rules) {
        return Some(gun_game(k, look));
    }
    if stock(&CONTROL_POINT, &look.rules) {
        kept_by_holder(k, look);
        return Some(stock_outcome(k, look, teams));
    }
    if stock(&HUNGRY, &look.rules) {
        return Some(hungry(k, look, teams));
    }
    let (_, game) = DECIDED
        .iter()
        .find(|(rules, _)| stock(rules, &look.rules))?;
    Some(decided(k, look, teams, game))
}

/// The game says when the round is over; only the backstop clock is left to the stock rules.
fn decided(k: &Keys, look: &mut Look, teams: &Variant, stock_game: &Stock) -> i64 {
    let Some(asks) = callable(&look.rules, "decision_fn") else {
        return NONE;
    };
    let decided = match owner(&asks, "_decision", stock_game) {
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

fn callable(rules: &Gd<Object>, name: &str) -> Option<Callable> {
    let asks = rules.get(name).try_to::<Callable>();
    asks.ok().filter(Callable::is_valid)
}

/// The object `asks` runs `method` of, when that is `class`'s own.
fn owner(asks: &Callable, method: &str, class: &Stock) -> Option<Gd<Object>> {
    asks.object()
        .filter(|_| asks.method_name() == Some(StringName::from(method)))
        .filter(|object| stock(class, object))
}

fn warn(channel: &str, text: &str) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        log.call("warn", vslice![channel, text]);
    }
}

/// One side at most has somebody left alive. None at all is a mutual wipe, which ends the round as a draw.
pub(super) fn elimination(k: &Keys, look: &mut Look, teams: &Variant) -> i64 {
    let Some(asks) = callable(&look.rules, "alive_fn") else {
        warn(
            "match.rules",
            "elimination rules have no alive_fn; falling back to score and clock",
        );
        return stock_outcome(k, look, teams);
    };
    if out_of_time(k, look) {
        return TIME;
    }
    let playing = teams
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
        .map_or_else(Vec::new, |teams| sides(&teams));
    let living = Living::new(asks);
    let mut standing: Vec<i64> = Vec::new();
    for record in super::spawn::present(&mut look.board) {
        let side = whole(&record, "team");
        if !playing.contains(&side) || standing.contains(&side) {
            continue;
        }
        if living.has(&record.get("key").to::<GString>()) {
            standing.push(side);
            if standing.len() > 1 {
                return NONE;
            }
        }
    }
    ELIMINATED
}

/// Who is alive, as an elimination game's `alive_fn` says it.
enum Living {
    /// The game's own list of players by key, and what somebody without a health counts as.
    Players(VarDictionary, bool),
    Asks(Callable),
}

impl Living {
    fn new(asks: Callable) -> Self {
        static SMASH_COPTER: Stock = Stock::new("sc_game_state.gd", &["_is_alive"]);
        static BUSES: Stock = Stock::new("bfh_game_roster.gd", &["_is_alive"]);
        for (class, bare) in [(&SMASH_COPTER, true), (&BUSES, false)] {
            if let Some(game) = owner(&asks, "_is_alive", class)
                && let Ok(players) = game.get("players").try_to::<VarDictionary>()
            {
                return Self::Players(players, bare);
            }
        }
        Self::Asks(asks)
    }

    fn has(&self, key: &GString) -> bool {
        match self {
            Self::Players(players, bare) => players
                .get(&StringName::from(key))
                .and_then(|player| player.try_to::<Option<Gd<Object>>>().ok().flatten())
                .is_some_and(|player| {
                    obj(&player, "health").map_or(*bare, |health| flag(&health, "alive"))
                }),
            Self::Asks(asks) => asks.call(&[key.to_variant()]).booleanize(),
        }
    }
}

/// Somebody controls the mass that ends the round, or the clock has run out.
fn hungry(k: &Keys, look: &mut Look, teams: &Variant) -> i64 {
    static WORLD: Stock = Stock::new("hungry_world.gd", &["monster_for"]);
    if out_of_time(k, look) {
        return TIME;
    }
    let Some(asks) = callable(&look.rules, "mass_fn") else {
        warn(
            "hungry.rules",
            "no mass_fn; falling back to kills and the clock, which is not this game",
        );
        return stock_outcome(k, look, teams);
    };
    let goal = float(&look.rules.get("mass_to_win"));
    let monsters = asks
        .object()
        .filter(|world| stock(&WORLD, world))
        .and_then(|world| world.get("_monsters").try_to::<VarDictionary>().ok());
    for record in super::spawn::present(&mut look.board) {
        let key = record.get("key").to::<GString>();
        let mass = match &monsters {
            Some(monsters) => monsters
                .get(key.to_string().parse::<i64>().unwrap_or(0))
                .and_then(|monster| monster.try_to::<Option<Gd<Object>>>().ok().flatten())
                .map_or(0.0, |mut monster| float(&monster.call("mass", &[]))),
            None => float(&asks.call(&[key.to_variant()])),
        };
        if mass >= goal {
            return SCORE;
        }
    }
    NONE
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
    let holder = look
        .rules
        .get("holder")
        .try_to_relaxed::<i64>()
        .unwrap_or(0);
    if holder <= 0 || !out_of_time(k, look) {
        return;
    }
    let mut score = |side: i64| {
        let said = look.board.call(&k.team_score, &[side.to_variant()]);
        said.try_to_relaxed::<i64>().unwrap_or(0)
    };
    if score(1) == score(2) {
        let point = [holder.to_variant(), 1.to_variant()];
        look.board.call("add_team_score", &point);
    }
}
