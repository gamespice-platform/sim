//! The round games' phase clock and round check, run every server tick: prop hunt, murder mystery,
//! deathrun, hide and seek and wipeout. Rust reads the game, moves the clock and only calls back into
//! the game for the events: a phase change and a decided round.

use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;

/// Murder Mystery's game, whose blood is laid every tick on whoever this says is a murderer.
static MYSTERY: Stock = Stock::new("mm_game_death.gd", &["players_on"]);

/// Every game's `Phase` enum: IDLE, then the warm-up, the play and (wipeout) handover and finale.
const IDLE: i64 = 0;
const WARMUP: i64 = 1;
const PLAY: i64 = 2;
const HANDOVER: i64 = 3;
const FINALE: i64 = 4;

fn read<T: FromGodot + Default>(of: &Obj, name: &str) -> T {
    of.get(name).try_to_relaxed::<T>().unwrap_or_default()
}

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name)
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}

fn add(game: &mut Obj, name: &str, delta: f64) -> f64 {
    let value = read::<f64>(game, name) + delta;
    game.set(name, &value.to_variant());
    value
}

fn start(game: &mut Obj, clock: &str, phase: i64) {
    game.set(clock, &0.0_f64.to_variant());
    game.call("_set_phase", &[phase.to_variant()]);
}

fn decide(game: &mut Obj, winner: i64, why: &str) {
    game.call("_decide", &[winner.to_variant(), why.to_variant()]);
}

/// The config's seconds, shortened by the map's own ask unless the server's start set the cvar.
pub(crate) fn limit(game: &Obj, doc: &str, key: &str, cvar: &str) -> f64 {
    let Some(config) = obj(game, "config") else {
        return f64::INFINITY;
    };
    let configured = read::<f64>(&config, key);
    let changed = read::<VarDictionary>(game, "start_changes").contains_key(cvar);
    let asked = if changed {
        0.0
    } else {
        number(&read::<VarDictionary>(game, doc), key)
    };
    shorter(asked, configured)
}

fn shorter(asked: f64, configured: f64) -> f64 {
    if asked > 0.0 {
        asked.min(configured)
    } else {
        configured
    }
}

/// A JSON number, whether it was read as a float or an int.
fn number(from: &VarDictionary, key: &str) -> f64 {
    let Some(value) = from.get(key) else {
        return 0.0;
    };
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|v| v as f64))
        .unwrap_or_default()
}

/// How many of `side` are up: a client's told count when it has one, else `counter` asked `method`.
fn up(game: &Obj, counter: &mut Obj, method: &str, side: i64, told: &str) -> i64 {
    if !told.is_empty() && !read::<bool>(game, "authoritative") {
        let count = game.get(told).try_to_relaxed::<i64>().unwrap_or(-1);
        if count >= 0 {
            return count;
        }
    }
    let players = game.get("players");
    let sides = game.get("sides");
    counter
        .call(method, &[players, sides, side.to_variant()])
        .try_to_relaxed::<i64>()
        .unwrap_or_default()
}

/// The blood on the murderers: none until `blood_seconds` before the end, then rising in `blood_stages` steps to the
/// whole of it at the buzzer, with a step more for each kill when `blood_per_kill`.
fn blood(game: &mut Obj) {
    const MURDERERS: i64 = 2;
    let Some(config) = obj(game, "config") else {
        return;
    };
    let stages = read::<i64>(&config, "blood_stages");
    let seconds = read::<f64>(&config, "blood_seconds");
    let left = limit(game, "map_doc", "round_seconds", "mm_round_seconds")
        - read::<f64>(game, "play_elapsed");
    let into = seconds - left;
    let timed = if seconds > 0.0 && into > 0.0 {
        ((into / seconds * stages as f64).ceil() as i64)
            .min(stages)
            .max(1)
    } else {
        0
    };
    let per_kill = seconds > 0.0 && read::<bool>(&config, "blood_per_kill");
    let murderers: Vec<Obj> = if MYSTERY.extends(game) && MYSTERY.own(game) == 0 {
        let (Ok(players), Ok(sides)) = (
            game.get("players").try_to::<AnyDictionary>(),
            game.get("sides").try_to::<AnyDictionary>(),
        ) else {
            return;
        };
        crate::sides::members(players, sides, MURDERERS).collect()
    } else {
        let Ok(asked) = game
            .call("players_on", &[MURDERERS.to_variant()])
            .try_to::<AnyArray>()
        else {
            return;
        };
        asked
            .iter_shared()
            .filter_map(|p| p.try_to::<Obj>().ok())
            .collect()
    };
    for mut player in murderers {
        let kills = if per_kill {
            read::<i64>(&player, "kills")
        } else {
            0
        };
        let now = (timed + kills).min(stages);
        if read::<i64>(&player, "blood") != now {
            player.set("blood", &now.to_variant());
        }
    }
}

fn players_on(game: &mut Obj, side: i64) -> usize {
    game.call("players_on", &[side.to_variant()])
        .try_to::<AnyArray>()
        .map(|a| a.len())
        .unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoundClock {}

#[godot_api]
impl GSSimRoundClock {
    #[func]
    pub(crate) fn prop_hunt(mut game: Obj, delta: f64) {
        crate::calls::hit("GSSimRoundClock.prop_hunt");
        let phase = read::<i64>(&game, "phase");
        if phase == IDLE {
            return;
        }
        let elapsed = add(&mut game, "phase_elapsed", delta);
        if phase == WARMUP {
            if elapsed >= limit(&game, "map_doc", "hide_seconds", "ph_hide_seconds") {
                start(&mut game, "seek_elapsed", PLAY);
            } else {
                Self::prop_hunt_check(game, false);
            }
        } else if phase == PLAY {
            add(&mut game, "seek_elapsed", delta);
            Self::prop_hunt_check(game, true);
        }
    }

    #[func]
    fn prop_hunt_check(mut game: Obj, seeking: bool) {
        crate::calls::hit("GSSimRoundClock.prop_hunt_check");
        const PROPS: i64 = 1;
        const HUNTERS: i64 = 2;
        if obj(&game, "_all").is_none() {
            game.call("_tick_of_all", &[]);
        }
        let (props, hunters) = match obj(&game, "_all") {
            Some(mut all) => (
                up(&game, &mut all, "left", PROPS, "remote_props"),
                up(&game, &mut all, "left", HUNTERS, "remote_hunters"),
            ),
            None => (0, 0),
        };
        if props == 0 && hunters == 0 {
            decide(&mut game, 0, "nobody is left");
        } else if props == 0 {
            decide(&mut game, HUNTERS, "the hunters found every prop");
        } else if hunters == 0 {
            let why = if players_on(&mut game, HUNTERS) > 0 {
                "the hunters are gone"
            } else {
                "nobody was hunting"
            };
            decide(&mut game, PROPS, why);
        } else if seeking
            && read::<f64>(&game, "seek_elapsed")
                >= limit(&game, "map_doc", "round_seconds", "ph_round_seconds")
        {
            let winner = obj(&game, "config").map_or(0, |c| read::<i64>(&c, "timeout_winner"));
            match winner {
                PROPS => decide(&mut game, PROPS, "time: the props stayed hidden"),
                HUNTERS => decide(&mut game, HUNTERS, "time: the hunters hold the house"),
                _ => decide(&mut game, 0, "time"),
            }
        }
    }

    /// `who` is the game's `GSSimSides`.
    #[func]
    pub(crate) fn mystery(mut game: Obj, delta: f64, who: Option<Obj>) {
        crate::calls::hit("GSSimRoundClock.mystery");
        let phase = read::<i64>(&game, "phase");
        if phase == IDLE {
            return;
        }
        let elapsed = add(&mut game, "phase_elapsed", delta);
        if phase == WARMUP {
            if elapsed >= limit(&game, "map_doc", "grace_seconds", "mm_grace_seconds") {
                start(&mut game, "play_elapsed", PLAY);
            } else {
                Self::mystery_check(game, who);
            }
        } else if phase == PLAY {
            add(&mut game, "play_elapsed", delta);
            blood(&mut game);
            Self::mystery_check(game, who);
        }
    }

    /// Deathrun: ends the grace of everybody whose arrival was long enough ago (`_grace`, player id to its last tick).
    #[func]
    pub(crate) fn grace(game: Obj) {
        crate::calls::hit("GSSimRoundClock.grace");
        let table = read::<VarDictionary>(&game, "_grace");
        if table.is_empty() {
            return;
        }
        let tick = read::<i64>(&game, "_tick");
        let players = game.get("players").try_to::<AnyDictionary>().ok();
        let over: Vec<Variant> = table
            .iter_shared()
            .filter(|(_, until)| tick >= until.try_to_relaxed::<i64>().unwrap_or(0))
            .map(|(id, _)| id)
            .collect();
        for id in over {
            table.to_variant().call("erase", std::slice::from_ref(&id));
            let player = players
                .as_ref()
                .and_then(|players| players.get(&id))
                .and_then(|player| player.try_to::<Obj>().ok());
            let Some(player) = player else {
                continue;
            };
            if let Some(mut health) = obj(&player, "health")
                && !read::<bool>(&player, "watching")
            {
                health.set("invulnerable", &false.to_variant());
            }
        }
    }

    #[func]
    fn mystery_check(mut game: Obj, who: Option<Obj>) {
        crate::calls::hit("GSSimRoundClock.mystery_check");
        const BYSTANDERS: i64 = 1;
        const MURDERERS: i64 = 2;
        if !read::<bool>(&game, "authoritative")
            || read::<bool>(&game, "_decided")
            || read::<i64>(&game, "phase") == IDLE
        {
            return;
        }
        let (murderers, others) = match who {
            Some(mut who) => (
                up(&game, &mut who, "up_on", MURDERERS, ""),
                up(&game, &mut who, "up_on", BYSTANDERS, ""),
            ),
            None => (0, 0),
        };
        if murderers == 0 && others == 0 {
            decide(&mut game, 0, "nobody is left");
        } else if murderers == 0 {
            let why = match players_on(&mut game, MURDERERS) {
                0 => "nobody was the murderer",
                1 => "the murderer is dead",
                _ => "the murderers are dead",
            };
            decide(&mut game, BYSTANDERS, why);
        } else if others == 0 {
            decide(&mut game, MURDERERS, "nobody is left alive");
        } else if read::<i64>(&game, "phase") == PLAY
            && read::<f64>(&game, "play_elapsed")
                >= limit(&game, "map_doc", "round_seconds", "mm_round_seconds")
        {
            decide(&mut game, BYSTANDERS, &format!("time: {others} survived"));
        }
    }

    #[func]
    pub(crate) fn deathrun(mut game: Obj, delta: f64, who: Option<Obj>) {
        crate::calls::hit("GSSimRoundClock.deathrun");
        let phase = read::<i64>(&game, "phase");
        if phase == IDLE {
            return;
        }
        let elapsed = add(&mut game, "phase_elapsed", delta);
        if phase == WARMUP {
            let wait = obj(&game, "config").map_or(0.0, |c| read::<f64>(&c, "countdown_seconds"));
            if elapsed >= wait {
                start(&mut game, "run_elapsed", PLAY);
            }
            return;
        }
        // RUN and SHOWDOWN.
        add(&mut game, "run_elapsed", delta);
        const RUNNERS: i64 = 1;
        const ACTIVATORS: i64 = 2;
        let (runners, activators) = match who {
            Some(mut who) => (
                up(&game, &mut who, "up_on", RUNNERS, "remote_runners"),
                up(&game, &mut who, "up_on", ACTIVATORS, "remote_activators"),
            ),
            None => (0, 0),
        };
        if runners == 0 && activators == 0 {
            decide(&mut game, 0, "nobody is left");
        } else if runners == 0 {
            decide(&mut game, ACTIVATORS, "the traps got everybody");
        } else if activators == 0 {
            let why = if players_on(&mut game, ACTIVATORS) <= 1 {
                "the runners got the activator"
            } else {
                "the runners got the activators"
            };
            decide(&mut game, RUNNERS, why);
        } else if read::<f64>(&game, "run_elapsed")
            >= limit(&game, "course_doc", "round_seconds", "dr_round_seconds")
        {
            let winner = obj(&game, "config").map_or(0, |c| read::<i64>(&c, "timeout_winner"));
            match winner {
                RUNNERS => decide(&mut game, RUNNERS, "time: the runners held out"),
                ACTIVATORS => decide(&mut game, ACTIVATORS, "time: nobody got to the end"),
                _ => decide(&mut game, 0, "time"),
            }
        }
    }

    /// `round` is the game's `GSSimHideRound`, `tuning` its `MAP_TUNING`.
    #[func]
    pub(crate) fn hide_seek(mut game: Obj, delta: f64, round: Option<Obj>, tuning: VarDictionary) {
        crate::calls::hit("GSSimRoundClock.hide_seek");
        let phase = read::<i64>(&game, "phase");
        if phase == IDLE {
            return;
        }
        let elapsed = add(&mut game, "phase_elapsed", delta);
        if phase == WARMUP {
            if elapsed >= limit(&game, "map_doc", "hide_seconds", "hs_hide_seconds") {
                start(&mut game, "seek_elapsed", PLAY);
            } else {
                Self::hide_seek_check(game, false, round, tuning);
            }
        } else if phase == PLAY {
            add(&mut game, "seek_elapsed", delta);
            Self::hide_seek_check(game, true, round, tuning);
        }
    }

    #[func]
    fn hide_seek_check(mut game: Obj, seeking: bool, round: Option<Obj>, tuning: VarDictionary) {
        crate::calls::hit("GSSimRoundClock.hide_seek_check");
        const HIDERS: i64 = 1;
        const SEEKERS: i64 = 2;
        let (hiders, seekers) = match round {
            Some(mut round) => (
                up(&game, &mut round, "left", HIDERS, "remote_hiders"),
                up(&game, &mut round, "left", SEEKERS, "remote_seekers"),
            ),
            None => (0, 0),
        };
        if hiders == 0 && seekers == 0 {
            decide(&mut game, 0, "nobody is left");
        } else if hiders == 0 {
            let why = if seeking {
                "the seekers found everybody"
            } else {
                "nobody was hiding"
            };
            decide(&mut game, SEEKERS, why);
        } else if seekers == 0 {
            let why = if players_on(&mut game, SEEKERS) > 0 {
                "the seekers are gone"
            } else {
                "nobody was seeking"
            };
            decide(&mut game, HIDERS, why);
        } else if seeking && read::<f64>(&game, "seek_elapsed") >= hide_seek_limit(&game, &tuning) {
            let winner = obj(&game, "config").map_or(0, |c| read::<i64>(&c, "timeout_winner"));
            match winner {
                HIDERS => decide(&mut game, HIDERS, &format!("time: {hiders} stayed hidden")),
                SEEKERS => decide(&mut game, SEEKERS, "time: the seekers hold the map"),
                _ => decide(&mut game, 0, "time"),
            }
        }
    }

    /// The course's clock ran out, or nobody is still on it.
    #[func]
    fn course_is_over(game: Obj, watch: Option<Obj>) -> bool {
        crate::calls::hit("GSSimRoundClock.course_is_over");
        read::<f64>(&game, "course_elapsed")
            >= limit(&game, "course_doc", "course_seconds", "wo_course_seconds")
            || watch.is_some_and(|mut w| {
                let bodies: VarArray = read::<VarDictionary>(&game, "players").values_array();
                #[cfg(all(feature = "course", feature = "hazards"))]
                if let Ok(watch) = w
                    .clone()
                    .try_cast::<crate::wipeout::watch::GSSimWipeoutWatch>()
                {
                    return watch.bind().all_across(bodies.upcast_any_array());
                }
                w.call("all_across", &[bodies.to_variant()])
                    .try_to_relaxed::<bool>()
                    .unwrap_or_default()
            })
    }

    /// `watch` is the game's `_watch`; without it the course only ends on the clock.
    #[func]
    pub(crate) fn wipeout(mut game: Obj, delta: f64, watch: Option<Obj>) {
        crate::calls::hit("GSSimRoundClock.wipeout");
        const COURSE: i64 = PLAY;
        let phase = read::<i64>(&game, "phase");
        if phase == IDLE {
            return;
        }
        let elapsed = add(&mut game, "phase_elapsed", delta);
        let Some(config) = obj(&game, "config") else {
            return;
        };
        match phase {
            WARMUP => {
                let instant = read::<bool>(&config, "instant_death")
                    || obj(&game, "stage").is_some_and(|s| read::<bool>(&s, "instant"));
                let wait = if instant {
                    0.0
                } else {
                    read::<f64>(&config, "countdown_seconds")
                };
                if elapsed >= wait {
                    start(&mut game, "course_elapsed", COURSE);
                }
            }
            COURSE => {
                add(&mut game, "course_elapsed", delta);
                let over = Self::course_is_over(game.clone(), watch);
                if over {
                    game.call("_close_course", &[]);
                }
            }
            HANDOVER => {
                if elapsed >= read::<f64>(&config, "handover_seconds") {
                    #[cfg(all(feature = "course", feature = "hazards"))]
                    if crate::wipeout::phase::begin_finale(&mut game) {
                        return;
                    }
                    game.call("_begin_finale", &[]);
                }
            }
            FINALE => {
                if let Some(watch) = watch {
                    finale(
                        &mut game,
                        watch,
                        elapsed >= read::<f64>(&config, "finale_seconds"),
                    );
                }
            }
            _ => {}
        }
    }
}

/// `MAP_TUNING`'s entry stands in when the map's file does not ask.
pub(crate) fn hide_seek_limit(game: &Obj, tuning: &VarDictionary) -> f64 {
    let Some(config) = obj(game, "config") else {
        return f64::INFINITY;
    };
    let configured = read::<f64>(&config, "round_seconds");
    if read::<VarDictionary>(game, "start_changes").contains_key("hs_round_seconds") {
        return configured;
    }
    let doc = read::<VarDictionary>(game, "map_doc");
    let mut asked = number(&doc, "round_seconds");
    if asked <= 0.0 {
        let id = doc.get("id").map(|v| v.stringify()).unwrap_or_default();
        asked = tuning
            .get(&StringName::from(&id))
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .map_or(0.0, |t| number(&t, "round_seconds"));
    }
    shorter(asked, configured)
}

/// Last side standing, or the clock: the side with the most up wins, a tie is a draw.
fn finale(game: &mut Obj, mut watch: Obj, out_of_time: bool) {
    let bodies: VarArray = read::<VarDictionary>(game, "players").values_array();
    let sides = game.get("sides");
    #[cfg(all(feature = "course", feature = "hazards"))]
    let native = watch
        .clone()
        .try_cast::<crate::wipeout::watch::GSSimWipeoutWatch>()
        .ok();
    #[cfg(not(all(feature = "course", feature = "hazards")))]
    let native: Option<Gd<Object>> = None;
    let standing = if let Some(watch) = native {
        #[cfg(all(feature = "course", feature = "hazards"))]
        {
            watch
                .bind()
                .up_by_side(bodies.upcast_any_array(), sides.to())
        }
        #[cfg(not(all(feature = "course", feature = "hazards")))]
        {
            let _ = watch;
            VarDictionary::new()
        }
    } else {
        watch
            .call("up_by_side", &[bodies.to_variant(), sides])
            .try_to::<VarDictionary>()
            .unwrap_or_default()
    };
    let mut best = 0_i64;
    let mut best_count = 0_i64;
    let mut tied = false;
    for (side, count) in standing.iter_shared() {
        let side = side.try_to_relaxed::<i64>().unwrap_or_default();
        let count = count.try_to_relaxed::<i64>().unwrap_or_default();
        if count > best_count {
            best = side;
            best_count = count;
            tied = false;
        } else if count == best_count {
            tied = true;
        }
    }
    let name = |game: &mut Obj, side: i64| {
        #[cfg(all(feature = "course", feature = "hazards"))]
        if let Some(name) = crate::wipeout::phase::side_name(game, side) {
            return name;
        }
        game.call("side_name", &[side.to_variant()]).stringify()
    };
    if standing.len() == 1 {
        let why = format!("{} won the final death", name(game, best));
        decide(game, best, &why);
    } else if standing.is_empty() {
        decide(game, 0, "nobody survived the final death");
    } else if out_of_time {
        if tied {
            decide(game, 0, "time");
        } else {
            let why = format!("{} outlasted everybody", name(game, best));
            decide(game, best, &why);
        }
    }
}
