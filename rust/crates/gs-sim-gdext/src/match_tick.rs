//! `GSMatch.tick`: the state gates, the clocks and the stock rules' win check, off the script's own fields. The script runs
//! for what happens: a changed state, a respawn that came due, a player gone idle, and a `_round_outcome` that replaces a
//! rule known here.

use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::names::{alive, names, read, read_dict, write};
use crate::score_table::GSSimScoreTable;
use crate::stock::Stock;

/// `GSMatch.State`, in its order.
const IDLE: i64 = 0;
const WARMUP: i64 = 1;
const COUNTDOWN: i64 = 2;
const LIVE: i64 = 3;
const INTERMISSION: i64 = 4;
const MATCH_END: i64 = 5;

/// `GSMatchRules.Outcome`.
const NONE: i64 = 0;
const SCORE: i64 = 1;
const TIME: i64 = 2;
const ABANDONED: i64 = 4;

names! {
    Keys {
        state, current = "_current_tick", since = "state_since_tick", config, rules, respawns, scoreboard, teams,
        table = "_table", waiting = "_waiting", tick_rate, idle_seconds, min_players, warmup_sec, countdown_sec,
        intermission_sec, match_end_sec, time_limit_sec, score_limit, team_based, pause_when_empty,
        tick, drain = "_drain_respawns", idle = "_check_idle", prepare = "_prepare_round", go_live = "_go_live",
        end_round = "_end_round", transition = "_transition", start, clear, round_number,
        reset_match = "_reset_match", round_outcome, is_team_mode, playing_team_ids, team_score,
        indexed = "_indexed", by_id = "_by_id", is_spectator, last_active_tick, key,
        freeze = "freeze_during_countdown", last_winner = "_last_winner", net_state, net_round, net_winner, net_frozen,
        net_ends_at
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

mod modes;
pub(crate) mod score;
pub(crate) mod spawn;

static MATCH: Stock = Stock::new("gs_match.gd", &["tick"]);
static RULES: Stock = Stock::new("gs_match_rules.gd", &["round_outcome", "_round_outcome"]);

/// A float a script may hold as an int.
fn num(of: &Gd<Object>, name: &StringName) -> f64 {
    let value = of.get(name);
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}

/// Runs `matched`'s tick, its own when its class has another.
pub(crate) fn tick(matched: &Gd<Object>, at: i64) {
    if MATCH.own(matched) != 0 {
        let name = KEYS.with(|k| k.tick.clone());
        matched.clone().call(&name, &[at.to_variant()]);
        return;
    }
    KEYS.with(|k| advance(k, matched.clone(), at));
}

/// What a check reads of the match, fetched when it runs: the calls before it may have changed any of it.
struct Look {
    rules: Gd<Object>,
    board: Gd<Object>,
    table: Gd<GSSimScoreTable>,
    seconds: f64,
}

impl Look {
    fn new(k: &Keys, matched: &Gd<Object>, at: i64) -> Option<Self> {
        let board = alive::<Object>(matched, &k.scoreboard)?;
        let rate = num(&alive::<Object>(matched, &k.config)?, &k.tick_rate);
        Some(Self {
            rules: alive(matched, &k.rules)?,
            table: alive(&board, &k.table)?,
            board,
            seconds: (at - read::<i64>(matched, &k.since)) as f64 / rate,
        })
    }

    /// The state has lasted as long as the rules' `length`.
    fn over(&self, length: &StringName) -> bool {
        self.seconds >= num(&self.rules, length)
    }

    fn enough(&mut self, k: &Keys) -> bool {
        self.table.bind_mut().table.present_count() >= read::<i64>(&self.rules, &k.min_players)
    }

    /// The mode pauses when short of players, and is short.
    fn deserted(&mut self, k: &Keys) -> bool {
        read::<bool>(&self.rules, &k.pause_when_empty) && !self.enough(k)
    }
}

fn advance(k: &Keys, mut matched: Gd<Object>, at: i64) {
    write(&mut matched, &k.current, at);
    let now = [at.to_variant()];
    let state = read::<i64>(&matched, &k.state);
    if state == IDLE {
        return;
    }
    if (state == LIVE || state == COUNTDOWN) && respawn_due(k, &matched, at) {
        spawn::drain(&mut matched, at);
    }
    if read::<i64>(&matched, &k.state) == LIVE && idle_look_due(k, &matched, at) {
        idle_look(k, &mut matched, at);
    }
    // Read again: a handler of either may have moved the match.
    let state = read::<i64>(&matched, &k.state);
    if state == LIVE {
        check_live(k, matched, at);
        return;
    }
    let Some(mut look) = Look::new(k, &matched, at) else {
        return;
    };
    match state {
        WARMUP => {
            let waited = look.over(&k.warmup_sec);
            if !look.enough(k) {
                // The warmup clock restarts while the server is short of players, so no round starts into an empty one.
                write(&mut matched, &k.since, at);
            } else if waited || num(&look.rules, &k.warmup_sec) <= 0.0 {
                matched.call(&k.prepare, &now);
            }
        }
        COUNTDOWN => {
            let counted = look.over(&k.countdown_sec);
            if look.deserted(k) {
                // The round never went live, so its number is handed back: the next warmup prepares the same one.
                let round = read::<i64>(&matched, &k.round_number);
                write(&mut matched, &k.round_number, round - 1);
                if let Some(mut queue) = alive::<Object>(&matched, &k.respawns) {
                    queue.call(&k.clear, &[]);
                }
                back_to_warmup(k, &mut matched, at);
            } else if counted {
                matched.call(&k.go_live, &now);
            }
        }
        INTERMISSION if look.over(&k.intermission_sec) => {
            if look.deserted(k) {
                back_to_warmup(k, &mut matched, at);
            } else {
                matched.call(&k.prepare, &now);
            }
        }
        // They just played together, so a second warmup would be the same wait twice; an emptied server waits again.
        MATCH_END if look.over(&k.match_end_sec) => {
            if look.enough(k) {
                matched.call(&k.reset_match, &now);
                matched.call(&k.prepare, &now);
            } else {
                matched.call(&k.start, &now);
            }
        }
        _ => {}
    }
}

fn back_to_warmup(k: &Keys, matched: &mut Gd<Object>, at: i64) {
    matched.call(&k.transition, &[WARMUP.to_variant(), at.to_variant()]);
}

/// Somebody in the respawn queue may come back on this tick.
fn respawn_due(k: &Keys, matched: &Gd<Object>, at: i64) -> bool {
    alive::<Object>(matched, &k.respawns).is_some_and(|queue| {
        read_dict(&queue, &k.waiting)
            .iter_shared()
            .any(|(_, due)| at >= due.try_to_relaxed::<i64>().unwrap_or(i64::MAX))
    })
}

/// A look a second, and none while no idle time is set.
fn idle_look_due(k: &Keys, matched: &Gd<Object>, at: i64) -> bool {
    alive::<Object>(matched, &k.config).is_some_and(|config| {
        at % read::<i64>(&config, &k.tick_rate).max(1) == 0 && num(&config, &k.idle_seconds) > 0.0
    })
}

/// Tells of each player who has done nothing for the idle time, and stamps them, so it is told once per idle period.
fn idle_look(k: &Keys, matched: &mut Gd<Object>, at: i64) {
    static IDLE_LOOK: Stock = Stock::new("gs_match.gd", &["_check_idle"]);
    if IDLE_LOOK.own(matched) != 0 {
        matched.call(&k.idle, &[at.to_variant()]);
        return;
    }
    let (Some(config), Some(mut board)) = (
        alive::<Object>(matched, &k.config),
        alive::<Object>(matched, &k.scoreboard),
    ) else {
        return;
    };
    let threshold = (num(&config, &k.idle_seconds) * num(&config, &k.tick_rate)) as i64;
    for mut record in spawn::present(&mut board) {
        if at - read::<i64>(&record, &k.last_active_tick) < threshold {
            continue;
        }
        write(&mut record, &k.last_active_tick, at);
        let key = read::<GString>(&record, &k.key);
        matched.emit_signal("player_idle", &[key.to_variant()]);
    }
}

/// `GSTeamManager.playing_team_ids`: the sides that count for winning, in order.
fn sides(teams: &Gd<Object>) -> Vec<i64> {
    static TEAMS: Stock = Stock::new(
        "gs_team_manager.gd",
        &[
            "playing_team_ids",
            "team_ids",
            "team",
            "_ensure_indexed",
            "reindex",
        ],
    );
    KEYS.with(|k| {
        let stock = TEAMS.extends(teams) && TEAMS.own(teams) == 0;
        if !stock || !read::<bool>(teams, &k.indexed) {
            let told = teams.clone().call(&k.playing_team_ids, &[]);
            return told.try_to::<AnyArray>().map_or_else(
                |_| Vec::new(),
                |ids| {
                    ids.iter_shared()
                        .filter_map(|id| id.try_to().ok())
                        .collect()
                },
            );
        }
        let mut ids: Vec<i64> = read_dict(teams, &k.by_id)
            .iter_shared()
            .filter(|(_, side)| {
                side.try_to::<Gd<Object>>()
                    .is_ok_and(|side| !read::<bool>(&side, &k.is_spectator))
            })
            .filter_map(|(id, _)| id.try_to().ok())
            .collect();
        ids.sort_unstable();
        ids
    })
}

/// `GSTeamManager.is_team_mode`, of the sides already gathered.
fn team_mode(k: &Keys, teams: &mut Gd<Object>, sides: &[i64]) -> bool {
    static MODE: Stock = Stock::new("gs_team_manager.gd", &["is_team_mode"]);
    if MODE.own(teams) != 0 {
        return teams.call(&k.is_team_mode, &[]).booleanize();
    }
    sides.len() >= 2
}

/// A live round's win check: each tick, and after each kill and objective.
fn check_live(k: &Keys, mut matched: Gd<Object>, at: i64) {
    let Some(mut look) = Look::new(k, &matched, at) else {
        return;
    };
    let outcome = if look.deserted(k) {
        ABANDONED
    } else {
        let teams = matched.get(&k.teams);
        outcome(k, &mut look, teams)
    };
    if outcome != NONE {
        matched.call(&k.end_round, &[at.to_variant(), outcome.to_variant()]);
    }
}

/// How the live round stands: a mode's own rule, the stock one, or a script's that replaces it.
fn outcome(k: &Keys, look: &mut Look, teams: Variant) -> i64 {
    if let Some(said) = modes::outcome(k, look, &teams) {
        return said;
    }
    if RULES.own(&look.rules) == 0 {
        return stock_outcome(k, look, &teams);
    }
    let with = [look.board.to_variant(), teams, look.seconds.to_variant()];
    let told = look.rules.call(&k.round_outcome, &with);
    told.try_to().unwrap_or(NONE)
}

/// `GSMatchRules._round_outcome`: the score limit, then the clock.
fn stock_outcome(k: &Keys, look: &mut Look, teams: &Variant) -> i64 {
    let limit = read::<i64>(&look.rules, &k.score_limit);
    if limit > 0 && look.table.bind_mut().table.near(limit) && limit_reached(k, look, teams, limit)
    {
        return SCORE;
    }
    let clock = num(&look.rules, &k.time_limit_sec);
    if clock > 0.0 && look.seconds >= clock {
        return TIME;
    }
    NONE
}

/// Somebody is at the limit: whether it is one the mode counts, a side's score or a player's.
fn limit_reached(k: &Keys, look: &mut Look, teams: &Variant, limit: i64) -> bool {
    if read::<bool>(&look.rules, &k.team_based)
        && let Ok(Some(mut teams)) = teams.try_to::<Option<Gd<Object>>>()
    {
        let playing = sides(&teams);
        if team_mode(k, &mut teams, &playing) {
            return playing.iter().any(|side| {
                let score = look.board.call(&k.team_score, &[side.to_variant()]);
                score.try_to_relaxed::<i64>().unwrap_or(0) >= limit
            });
        }
    }
    look.table.bind_mut().table.best_score() >= limit
}

pub(crate) fn seconds_remaining(matched: &mut Gd<Object>) -> f64 {
    static MATCH: Stock = Stock::new("gs_match.gd", &["seconds_remaining", "_ticks_in_state"]);
    if !MATCH.extends(matched) || MATCH.own(matched) != 0 {
        return matched
            .call("seconds_remaining", &[])
            .try_to_relaxed()
            .unwrap_or(-1.0);
    }
    KEYS.with(|k| remaining(k, matched, read(matched, &k.state)))
}

fn remaining(k: &Keys, matched: &Gd<Object>, state: i64) -> f64 {
    let (length, optional) = match state {
        WARMUP => (&k.warmup_sec, true),
        COUNTDOWN => (&k.countdown_sec, false),
        LIVE => (&k.time_limit_sec, true),
        INTERMISSION => (&k.intermission_sec, false),
        MATCH_END => (&k.match_end_sec, false),
        _ => return -1.0,
    };
    let Some(rules) = alive::<Object>(matched, &k.rules) else {
        return -1.0;
    };
    let Some(config) = alive::<Object>(matched, &k.config) else {
        return -1.0;
    };
    let length = num(&rules, length);
    if optional && length <= 0.0 {
        return -1.0;
    }
    let rate = num(&config, &k.tick_rate);
    let waited = read::<i64>(matched, &k.current) - read::<i64>(matched, &k.since);
    (length - waited as f64 / rate).max(0.0)
}

/// The end of what `state` waits for, as a tick counted from `at`; 0 when it has none.
fn ends_at(k: &Keys, matched: &Gd<Object>, state: i64, at: i64) -> i64 {
    let left = remaining(k, matched, state);
    if left < 0.0 {
        return 0;
    }
    let Some(config) = alive::<Object>(matched, &k.config) else {
        return 0;
    };
    let rate = num(&config, &k.tick_rate);
    (at + (left * rate).round() as i64).max(0)
}

/// A [`Look`] from what a rules script is handed.
fn handed(k: &Keys, rules: Gd<Object>, board: Gd<Object>, seconds: f64) -> Option<Look> {
    Some(Look {
        table: alive(&board, &k.table)?,
        rules,
        board,
        seconds,
    })
}

/// The match loop's tick and win check. Nothing is bound while a script runs.
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimMatchTick {}

#[godot_api]
impl GSSimMatchTick {
    #[func]
    fn choose_spawn(
        matched: Gd<Object>,
        key: GString,
        tick: i64,
        tag: StringName,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimMatchTick.choose_spawn");
        spawn::choose_stock(&matched, &key, tick, tag)
    }

    #[func]
    fn drain_respawns(mut matched: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimMatchTick.drain_respawns");
        if matches!(matched.get("state").to::<i64>(), LIVE | COUNTDOWN) {
            spawn::drain_stock(&mut matched, tick);
        }
    }

    /// Advances `matched` to tick `at`.
    #[func]
    pub(crate) fn tick(matched: Gd<Object>, at: i64) {
        crate::calls::hit("GSSimMatchTick.tick");
        KEYS.with(|k| advance(k, matched, at));
    }

    /// Ends `matched`'s live round when its rules say so, for a kill or an objective that was just scored.
    #[func]
    pub(crate) fn check_live(matched: Gd<Object>, at: i64) {
        crate::calls::hit("GSSimMatchTick.check_live");
        KEYS.with(|k| check_live(k, matched, at));
    }

    /// `GSMatchRules._round_outcome` of `rules`: the native rule its class has, else the score limit and the clock.
    #[func]
    fn rules_outcome(rules: Gd<Object>, board: Gd<Object>, teams: Variant, seconds: f64) -> i64 {
        crate::calls::hit("GSSimMatchTick.rules_outcome");
        KEYS.with(|k| {
            handed(k, rules, board, seconds).map_or(NONE, |mut look| {
                modes::outcome(k, &mut look, &teams)
                    .unwrap_or_else(|| stock_outcome(k, &mut look, &teams))
            })
        })
    }

    /// `GSRulesElimination._round_outcome` of `rules`, for a script that adds to it.
    #[func]
    fn elimination_outcome(
        rules: Gd<Object>,
        board: Gd<Object>,
        teams: Variant,
        seconds: f64,
    ) -> i64 {
        crate::calls::hit("GSSimMatchTick.elimination_outcome");
        KEYS.with(|k| {
            handed(k, rules, board, seconds)
                .map_or(NONE, |mut look| modes::elimination(k, &mut look, &teams))
        })
    }

    /// For a suite: how `matched`'s round stands `seconds` in (`GSMatchRules.Outcome`).
    #[func]
    fn outcome(matched: Gd<Object>, seconds: f64) -> i64 {
        crate::calls::hit("GSSimMatchTick.outcome");
        KEYS.with(|k| {
            let Some(mut look) = Look::new(k, &matched, 0) else {
                return NONE;
            };
            look.seconds = seconds;
            outcome(k, &mut look, matched.get(&k.teams))
        })
    }

    /// Copies what every client is told of `matched` onto `target`, a replicating object, for tick `at`.
    #[func]
    pub(crate) fn net_pull(matched: Gd<Object>, mut target: Gd<Object>, at: i64) {
        crate::calls::hit("GSSimMatchTick.net_pull");
        KEYS.with(|k| {
            let state = read::<i64>(&matched, &k.state);
            let frozen = state == COUNTDOWN
                && alive::<Object>(&matched, &k.rules)
                    .is_some_and(|rules| read::<bool>(&rules, &k.freeze));
            let round = read::<i64>(&matched, &k.round_number).clamp(0, 63);
            let winner = read::<i64>(&matched, &k.last_winner).clamp(0, 63);
            write(&mut target, &k.net_state, state);
            write(&mut target, &k.net_round, round);
            write(&mut target, &k.net_winner, winner);
            write(&mut target, &k.net_frozen, i64::from(frozen));
            write(&mut target, &k.net_ends_at, ends_at(k, &matched, state, at));
        });
    }
}
