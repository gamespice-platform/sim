//! One kill for the head-to-head table: who the two are, what the tracker knows of them, and the reporter's row.
use super::{FEED, GSSimStatFeed, name_of, tracker_of};
use crate::any_dict::{element, no_dict, read};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;
static TRACKER: Stock = Stock::new("gs_stats_tracker.gd", &["record_kill", "session_info"]);
static REPORTER: Stock = Stock::new("gs_stats_reporter.gd", &["note_kill"]);
/// `GSStatsReporter.LABEL_LIMIT` and `ACCOUNT_PREFIX`.
const LABEL: usize = 64;
const ACCOUNT: &str = "backbone:";

struct Actor {
    key: StringName,
    name: String,
    bot: bool,
}

fn told(row: &VarDictionary, key: &str) -> String {
    row.get(key).map_or_else(String::new, |v| v.to_string())
}

fn flag(row: &VarDictionary, key: &str) -> Option<bool> {
    row.get(key).map(|v| v.booleanize())
}

fn dict(of: &Obj, field: &str) -> VarDictionary {
    read(of.get(field).try_to().unwrap_or_else(|_| no_dict()))
}

/// A tracked player's row; empty for one nobody began.
fn row(tracker: &Obj, id: &StringName) -> VarDictionary {
    dict(tracker, "_players")
        .get(id)
        .map(|v| element(&v))
        .unwrap_or_default()
}

fn callable(host: &Obj, field: &str) -> Option<Callable> {
    host.get(field)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// `GSStatsEventFeed.actor`.
fn actor(host: &mut Obj, tracker: &mut Obj, id: &Variant) -> Actor {
    let own = FEED.own(host);
    if own & 4 != 0 {
        let who = element(&host.call("actor", std::slice::from_ref(id)));
        return Actor {
            key: who.get("key").map(|v| name_of(&v)).unwrap_or_default(),
            name: told(&who, "name"),
            bot: flag(&who, "bot").unwrap_or_default(),
        };
    }
    let key = if own & 1 != 0 {
        host.call("_key", std::slice::from_ref(id))
    } else {
        callable(host, "key_of").map_or_else(
            || id.stringify().to_variant(),
            |f| f.call(std::slice::from_ref(id)),
        )
    };
    let key = name_of(&key);
    let text = key.to_string();
    let mut name = callable(host, "name_of").map_or_else(String::new, |f| {
        f.call(std::slice::from_ref(id)).to_string()
    });
    if name.is_empty() || name == text {
        name = if TRACKER.own(tracker) & 2 != 0 {
            told(
                &element(&tracker.call("session_info", vslice![key])),
                "name",
            )
        } else {
            told(&row(tracker, &key), "name")
        };
    }
    // A bot's key is a storage id, and showing it as a name is wrong.
    if name == text {
        name.clear();
    }
    let bot =
        callable(host, "is_bot").is_some_and(|f| f.call(std::slice::from_ref(id)).booleanize());
    Actor { key, name, bot }
}

/// `GSStatsReporter.is_player_id`.
fn player_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= LABEL
        && !id.starts_with(ACCOUNT)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// `GSStatsReporter.clip`: cut to `limit` UTF-16 units, which is how the site measures it.
fn clip(text: &str, limit: usize) -> GString {
    let mut size = 0;
    let end = text
        .char_indices()
        .find(|(_, c)| {
            size += c.len_utf16();
            size > limit
        })
        .map_or(text.len(), |(at, _)| at);
    GString::from(&text[..end])
}

/// `GSStatsReporter.note_kill`.
fn note(reporter: &mut Obj, kill: &VarDictionary) -> bool {
    let (killer, victim) = (told(kill, "killer"), told(kill, "victim"));
    if killer == victim || !player_id(&killer) || !player_id(&victim) {
        return false;
    }
    let mut out = VarDictionary::new();
    out.set("killer", killer.as_str());
    out.set("victim", victim.as_str());
    for (key, limit) in [
        ("killer_name", LABEL),
        ("victim_name", LABEL),
        ("weapon", 48),
        ("map", LABEL),
        ("mode", 32),
    ] {
        out.set(key, &clip(&told(kill, key), limit));
    }
    for key in ["killer_bot", "victim_bot", "headshot"] {
        out.set(key, flag(kill, key).unwrap_or_default());
    }
    let at = kill.get("t").map_or(0., |v| crate::game_frame::float(&v));
    out.set("t", at as i64);
    let mut kills = reporter.get("_kills").to::<VarArray>();
    kills.push(&out.to_variant());
    let most = num(reporter, "kill_cap").max(0.) as usize;
    let mut lost = 0;
    while kills.len() > most {
        kills.pop_front();
        lost += 1;
    }
    if lost > 0 {
        let dropped = num(reporter, "dropped") as i64 + lost;
        reporter.set("dropped", &dropped.to_variant());
    }
    true
}

/// `GSStatsTracker.record_kill`.
fn between(
    tracker: &Obj,
    killer: &StringName,
    victim: &StringName,
    weapon: &GString,
    meta: &VarDictionary,
) -> bool {
    if !tracker.get("report_to_backbone").booleanize() {
        return false;
    }
    let Some(mut reporter) = obj(tracker, "reporter") else {
        return false;
    };
    let context = dict(tracker, "_context");
    let mut kill = VarDictionary::new();
    kill.set("killer", &GString::from(killer));
    kill.set("victim", &GString::from(victim));
    for (id, name, bot) in [
        (killer, "killer_name", "killer_bot"),
        (victim, "victim_name", "victim_bot"),
    ] {
        let known = row(tracker, id);
        let from = if meta.contains_key(name) {
            told(meta, name)
        } else {
            told(&known, "name")
        };
        kill.set(name, from.as_str());
        kill.set(
            bot,
            flag(meta, bot)
                .or_else(|| flag(&known, "is_bot"))
                .unwrap_or_default(),
        );
    }
    kill.set("weapon", weapon);
    for axis in ["map", "mode"] {
        let from = if meta.contains_key(axis) {
            told(meta, axis)
        } else {
            told(&context, axis)
        };
        kill.set(axis, from.as_str());
    }
    kill.set(
        "t",
        Time::singleton().get_unix_time_from_system().floor() as i64,
    );
    kill.set("headshot", flag(meta, "headshot").unwrap_or_default());
    if REPORTER.own(&reporter) != 0 || !REPORTER.extends(&reporter) {
        return reporter.call("note_kill", vslice![kill]).booleanize();
    }
    note(&mut reporter, &kill)
}

#[godot_api(secondary)]
impl GSSimStatFeed {
    /// `GSStatsEventFeed.report_kill`. World deaths and suicides are refused.
    #[func]
    fn kill(
        mut host: Obj,
        killer: Variant,
        victim: Variant,
        weapon: GString,
        meta: AnyDictionary,
    ) -> bool {
        crate::calls::hit("GSSimStatFeed.kill");
        let Some(mut tracker) = tracker_of(&host) else {
            return false;
        };
        if killer.is_nil() || victim.is_nil() {
            return false;
        }
        let by = actor(&mut host, &mut tracker, &killer);
        let to = actor(&mut host, &mut tracker, &victim);
        let none = StringName::default();
        if by.key == none || to.key == none || by.key == to.key {
            return false;
        }
        let mut data = VarDictionary::new();
        if let Some(extra) = callable(&host, "extra") {
            data.extend_dictionary(&element(&extra.call(&[])), true);
        }
        data.extend_dictionary(&read(meta), true);
        for (who, name, bot) in [
            (&by, "killer_name", "killer_bot"),
            (&to, "victim_name", "victim_bot"),
        ] {
            let given = told(&data, name);
            if given.is_empty() || given == who.key.to_string() {
                data.set(name, who.name.as_str());
            }
            let is_bot = flag(&data, bot).unwrap_or(who.bot);
            data.set(bot, is_bot);
        }
        if TRACKER.own(&tracker) & 1 != 0 || !TRACKER.extends(&tracker) {
            return tracker
                .call("record_kill", vslice![by.key, to.key, weapon, data])
                .booleanize();
        }
        between(&tracker, &by.key, &to.key, &weapon, &data)
    }

    /// `GSStatsTracker.record_kill`, for a game that calls it itself.
    #[func]
    fn kill_between(
        tracker: Obj,
        killer: StringName,
        victim: StringName,
        weapon: GString,
        meta: AnyDictionary,
    ) -> bool {
        crate::calls::hit("GSSimStatFeed.kill_between");
        between(&tracker, &killer, &victim, &weapon, &read(meta))
    }

    /// `GSStatsReporter.note_kill`: queues one kill. World deaths and suicides are not pairs and are refused.
    #[func]
    fn note_kill(mut reporter: Obj, kill: AnyDictionary) -> bool {
        crate::calls::hit("GSSimStatFeed.note_kill");
        note(&mut reporter, &read(kill))
    }
}
