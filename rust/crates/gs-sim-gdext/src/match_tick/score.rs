//! Preserve the order of board changes, feed, kill notification, respawn and the win check.
use crate::any_dict::AnyPush as _;
use super::GSSimMatchTick;
use crate::{
    game_frame::{num, obj},
    score_table::records::{GSSimPlayerScore, add_team_score},
    stock::Stock,
};
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
static MATCH: Stock = Stock::new(
    "gs_match.gd",
    &["report_kill", "is_scoring", "is_live", "report_objective"],
);
static RULES: Stock = Stock::new(
    "gs_match_rules.gd",
    &[
        "points_for_kill",
        "_points_for_kill",
        "respawn_delay",
        "_respawn_delay",
    ],
);
static BOARD: Stock = Stock::new(
    "gs_scoreboard.gd",
    &["record_for", "note_kill", "note_objective"],
);
static FEED: Stock = Stock::new("gs_kill_feed.gd", &["add_kill", "add"]);
static QUEUE: Stock = Stock::new("gs_respawn_queue.gd", &["enqueue"]);

fn number(of: &Obj, key: &str) -> i64 {
    of.get(key).try_to().unwrap_or_default()
}

fn record(board: &mut Obj, key: &GString) -> Option<Obj> {
    if !BOARD.extends(board) || BOARD.own(board) & 1 != 0 {
        return board.call("record_for", vslice![*key]).try_to().ok();
    }
    let mut records = board.get("_records").to::<VarDictionary>();
    if let Some(value) = records.get(key) {
        return value.try_to().ok();
    }
    let limit = number(board, "max_records");
    if limit > 0 && records.len() >= limit as usize {
        board.call("_evict_absent", &[]);
    }
    let mut script = crate::zz_tick::global("GSPlayerScore")?;
    let score = script
        .call("make", vslice![*key])
        .try_to::<Gd<GSSimPlayerScore>>()
        .ok()?;
    records.set(key, &score);
    if let Ok(table) = board.get("_table").try_to() {
        GSSimPlayerScore::join_table(score.clone(), table);
    }
    board.emit_signal("player_added", vslice![score]);
    Some(score.upcast())
}

fn lost(victim: &mut Obj) {
    if let Ok(record) = victim.clone().try_cast::<GSSimPlayerScore>() {
        GSSimPlayerScore::note_death(record);
    } else {
        victim.call("note_death", &[]);
    }
}

fn count(
    board: &mut Obj,
    killer: Option<&mut Obj>,
    victim: &mut Obj,
    points: i64,
    suicide: i64,
    friendly: i64,
    tick: i64,
) {
    if !BOARD.extends(board) || BOARD.own(board) & 2 != 0 {
        let key = killer.map_or_else(GString::new, |k| k.get("key").to());
        board.call(
            "note_kill",
            vslice![key, victim.get("key"), tick, points, suicide, friendly],
        );
        return;
    }
    lost(victim);
    victim.set("last_active_tick", &tick.to_variant());
    if let Some(killer) = killer {
        killer.set("last_active_tick", &tick.to_variant());
        let team = number(killer, "team");
        if team > 0 && team == number(victim, "team") {
            let team_kills = (number(killer, "team_kills") + 1).to_variant();
            killer.set(
                "team_kills",
                &team_kills,
            );
            let score_value = (number(killer, "score") + friendly).to_variant();
            killer.set("score", &score_value);
        } else {
            if let Ok(record) = killer.clone().try_cast::<GSSimPlayerScore>() {
                GSSimPlayerScore::note_kill(record, points);
            } else {
                killer.call("note_kill", vslice![points]);
            }
            add_team_score(board, team, points);
        }
        board.emit_signal("score_changed", vslice![*killer]);
    } else {
        let suicides = (number(victim, "suicides") + 1).to_variant();
        victim.set("suicides", &suicides);
        let score_now = (number(victim, "score") + suicide).to_variant();
        victim.set("score", &score_now);
    }
    board.emit_signal("score_changed", vslice![*victim]);
}

fn feed(
    feed: &mut Obj,
    killer: Option<&Obj>,
    victim: &Obj,
    cause: &StringName,
    tick: i64,
    headshot: bool,
) -> Variant {
    if !FEED.extends(feed) || FEED.own(feed) & 1 != 0 {
        return feed.call(
            "add_kill",
            vslice![
                killer.map(ToGodot::to_variant).unwrap_or_default(),
                *victim,
                *cause,
                tick,
                headshot
            ],
        );
    }
    stock_feed(feed, killer, Some(victim), cause, tick, headshot)
}

/// `GSKillFeed.Entry`, from the feed's class or the one it extends.
fn entry_class(feed: &Obj) -> Option<Obj> {
    let mut at = feed.get_script();
    while let Some(script) = at {
        if let Some(entry) = script.get_script_constant_map().get("Entry") {
            return entry.try_to().ok();
        }
        at = script.get_base_script();
    }
    None
}

/// `GSKillFeed.add_kill`. No killer, or the victim as their own, is a suicide.
fn stock_feed(
    feed: &mut Obj,
    killer: Option<&Obj>,
    victim: Option<&Obj>,
    cause: &StringName,
    tick: i64,
    headshot: bool,
) -> Variant {
    let Some(mut class) = entry_class(feed) else {
        return Variant::nil();
    };
    let Ok(mut entry) = class.call("new", &[]).try_to::<Obj>() else {
        return Variant::nil();
    };
    entry.set("tick", &tick.to_variant());
    entry.set("cause", &cause.to_variant());
    entry.set("headshot", &headshot.to_variant());
    if let Some(victim) = victim {
        entry.set("victim_key", &victim.get("key"));
        entry.set("victim_name", &victim.get("display_name"));
        entry.set("victim_team", &victim.get("team"));
    }
    let own = |killer: &Obj| victim.is_some_and(|v| v.get("key") == killer.get("key"));
    if let Some(killer) = killer.filter(|killer| !own(killer)) {
        entry.set("killer_key", &killer.get("key"));
        entry.set("killer_name", &killer.get("display_name"));
        entry.set("killer_team", &killer.get("team"));
        entry.set("streak", &killer.get("streak"));
        let team = number(killer, "team");
        entry.set(
            "team_kill",
            &(team > 0 && victim.is_some_and(|v| team == number(v, "team"))).to_variant(),
        );
    } else {
        entry.set("suicide", &true.to_variant());
    }
    if FEED.own(feed) & 2 != 0 {
        feed.call("add", vslice![entry]);
    } else {
        let mut entries = feed.get("_entries").to::<AnyArray>();
        let capacity = number(feed, "capacity");
        entries.push(&entry.to_variant());
        while capacity > 0 && entries.len() > capacity as usize {
            entries.pop_front();
        }
        feed.emit_signal("entry_added", vslice![entry]);
    }
    entry.to_variant()
}

fn enqueue(matched: &Obj, config: &Obj, rules: &mut Obj, victim: &Obj, key: &GString, tick: i64) {
    let disabled = number(config, "respawn_disabled");
    let off = if disabled >= 0 {
        disabled == 1
    } else {
        rules.get("respawn_disabled").booleanize()
    };
    if off {
        return;
    }
    let Some(mut queue) = obj(matched, "respawns") else {
        return;
    };
    let mut delay = num(config, "respawn_delay_sec");
    if delay < 0. {
        delay = if !RULES.extends(rules) || RULES.own(rules) & 12 != 0 {
            rules.call("respawn_delay", vslice![*victim]).to()
        } else {
            num(rules, "respawn_delay_sec")
        };
    }
    if !QUEUE.extends(&queue) || QUEUE.own(&queue) != 0 {
        queue.call("enqueue", vslice![*key, tick, delay]);
        return;
    }
    let target = tick
        + (delay * number(&queue, "_tick_rate") as f64)
            .round()
            .max(0.) as i64;
    queue.get("_waiting").to::<VarDictionary>().set(key, target);
}

pub(crate) fn objective(
    matched: &mut Obj,
    key: GString,
    counter: StringName,
    tick: i64,
    points: i64,
) {
    if !MATCH.extends(matched) || MATCH.own(matched) & 8 != 0 {
        matched.call("report_objective", vslice![key, counter, tick, points]);
        return;
    }
    stock_objective(matched, key, counter, tick, points);
}

fn stock_objective(matched: &mut Obj, key: GString, counter: StringName, tick: i64, points: i64) {
    let hooks = MATCH.own(matched);
    let live = number(matched, "state") == 3;
    let scoring = if hooks & 2 != 0 {
        matched.call("is_scoring", &[]).booleanize()
    } else {
        live
    };
    if !scoring {
        return;
    }
    let Some(mut board) = obj(matched, "scoreboard") else {
        return;
    };
    if BOARD.own(&board) & 4 != 0 {
        board.call("note_objective", vslice![key, counter, tick, points]);
    } else {
        note_objective(&mut board, key, counter, tick, points);
    }
    let live = if hooks & 4 != 0 {
        matched.call("is_live", &[]).booleanize()
    } else {
        number(matched, "state") == 3
    };
    if live {
        GSSimMatchTick::check_live(matched.clone(), tick);
    }
}

fn note_objective(board: &mut Obj, key: GString, counter: StringName, tick: i64, points: i64) {
    let Some(mut score) = record(board, &key) else {
        return;
    };
    let mut extra = score.get("extra").to::<VarDictionary>();
    let previous = extra.get(&counter).map_or(0, |value| value.to::<i64>());
    extra.set(&counter, previous + 1);
    if let Ok(mut native) = score.clone().try_cast::<GSSimPlayerScore>() {
        native.bind_mut().note_extra();
    } else {
        score.call("note_extra", &[]);
    }
    let total = number(&score, "score") + points;
    score.set("score", &total.to_variant());
    score.set("last_active_tick", &tick.to_variant());
    add_team_score(board, number(&score, "team"), points);
    board.emit_signal("score_changed", vslice![score]);
}

pub(crate) fn report(
    matched: &mut Obj,
    killer_key: GString,
    victim_key: GString,
    cause: StringName,
    tick: i64,
    headshot: bool,
) -> Variant {
    if !MATCH.extends(matched) || MATCH.own(matched) & 1 != 0 {
        return matched.call(
            "report_kill",
            vslice![killer_key, victim_key, cause, tick, headshot],
        );
    }
    apply(matched, killer_key, victim_key, cause, tick, headshot)
}

fn apply(
    matched: &mut Obj,
    killer_key: GString,
    victim_key: GString,
    cause: StringName,
    tick: i64,
    headshot: bool,
) -> Variant {
    let (Some(mut board), Some(mut rules), Some(config), Some(mut kills)) = (
        obj(matched, "scoreboard"),
        obj(matched, "rules"),
        obj(matched, "config"),
        obj(matched, "feed"),
    ) else {
        return Variant::nil();
    };
    let Some(mut victim) = record(&mut board, &victim_key) else {
        return Variant::nil();
    };
    let mut killer = if killer_key.is_empty() || killer_key == victim_key {
        None
    } else {
        record(&mut board, &killer_key)
    };
    let points = if !RULES.extends(&rules) || RULES.own(&rules) & 3 != 0 {
        rules.call("points_for_kill", vslice![killer, victim]).to()
    } else {
        number(&rules, "kill_points")
    };
    let scoring = if MATCH.own(matched) & 2 != 0 {
        matched.call("is_scoring", &[]).booleanize()
    } else {
        number(matched, "state") == 3
    };
    if scoring {
        let friendly = number(&config, "friendly_points");
        let friendly = if friendly >= -100 {
            friendly
        } else {
            number(&rules, "friendly_points")
        };
        count(
            &mut board,
            killer.as_mut(),
            &mut victim,
            points,
            number(&rules, "suicide_points"),
            friendly,
            tick,
        );
    } else {
        lost(&mut victim);
    }
    let entry = feed(&mut kills, killer.as_ref(), &victim, &cause, tick, headshot);
    matched.emit_signal("kill_recorded", std::slice::from_ref(&entry));
    enqueue(matched, &config, &mut rules, &victim, &victim_key, tick);
    let live = if MATCH.own(matched) & 4 != 0 {
        matched.call("is_live", &[]).booleanize()
    } else {
        number(matched, "state") == 3
    };
    if live {
        GSSimMatchTick::check_live(matched.clone(), tick);
    }
    entry
}

#[godot_api(secondary)]
impl GSSimMatchTick {
    #[func]
    fn report_objective(
        mut matched: Obj,
        key: GString,
        counter: StringName,
        tick: i64,
        points: i64,
    ) {
        stock_objective(&mut matched, key, counter, tick, points);
    }

    #[func]
    fn add_kill(
        mut feed: Obj,
        killer: Option<Obj>,
        victim: Option<Obj>,
        cause: StringName,
        tick: i64,
        headshot: bool,
    ) -> Variant {
        stock_feed(
            &mut feed,
            killer.as_ref(),
            victim.as_ref(),
            &cause,
            tick,
            headshot,
        )
    }

    #[func]
    fn note_objective(mut board: Obj, key: GString, counter: StringName, tick: i64, points: i64) {
        note_objective(&mut board, key, counter, tick, points);
    }

    #[func]
    fn report_kill(
        mut matched: Obj,
        killer: GString,
        victim: GString,
        cause: StringName,
        tick: i64,
        headshot: bool,
    ) -> Variant {
        apply(&mut matched, killer, victim, cause, tick, headshot)
    }
}
