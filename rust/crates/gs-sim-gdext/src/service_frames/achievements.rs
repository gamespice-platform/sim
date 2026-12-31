//! Achievement changes use the catalogue's stat index. A counter signal carries
//! the session total, so the link only files the change since its last reading.
use super::{GSSimAchievementTrackerNode, Obj, Stock, flag, num, obj, whole};
use godot::classes::Time;
use godot::prelude::*;

static TRACKER: Stock = Stock::new(
    "gs_achievement_tracker.gd",
    &["record", "set_value", "_evaluate", "_award", "has"],
);
static CATALOGUE: Stock = Stock::new(
    "gs_achievement_catalogue.gd",
    &["affected_by", "merge_for", "_ensure_indexed"],
);
static ENTRY: Stock = Stock::new(
    "gs_achievement.gd",
    &["evaluate", "has_progress", "progress"],
);
static RULE: Stock = Stock::new(
    "gs_achievement_rule.gd",
    &["satisfied", "has_progress", "progress", "merge_value"],
);
static PROGRESS: Stock = Stock::new(
    "gs_achievement_progress.gd",
    &[
        "set_value",
        "is_unlocked",
        "mark_unlocked",
        "value_of",
        "has_value",
    ],
);
const EPSILON: f64 = 0.0001;

fn dict(obj: &Obj, field: &str) -> VarDictionary {
    obj.get(field).to::<VarDictionary>()
}

fn affected(catalogue: &mut Obj, stat: &StringName) -> Vec<Obj> {
    let entries = if CATALOGUE.extends(catalogue)
        && CATALOGUE.own(catalogue) & 5 == 0
        && flag(catalogue, "_indexed")
    {
        dict(catalogue, "_by_stat").get(stat).unwrap_or_default()
    } else {
        catalogue.call("affected_by", vslice![stat])
    };
    entries
        .try_to::<godot::builtin::AnyArray>()
        .ok()
        .into_iter()
        .flat_map(|rows| {
            rows.iter_shared()
                .filter_map(|v| v.try_to::<Obj>().ok())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn requirements(entry: &Obj) -> Vec<Obj> {
    entry
        .get("requirements")
        .to::<godot::builtin::AnyArray>()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .collect()
}

fn mode(catalogue: &mut Obj, stat: &StringName, entries: &[Obj]) -> i64 {
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) & 2 != 0 {
        return catalogue.call("merge_for", vslice![stat]).to();
    }
    let mut kind = -1;
    for entry in entries {
        for rule in requirements(entry) {
            if rule.get("stat").to::<StringName>() != *stat {
                continue;
            }
            let matched = whole(&rule, "merge");
            if kind >= 0 && kind != matched {
                return -1;
            }
            kind = matched;
        }
    }
    kind
}

fn rule(rule: &mut Obj, held: f64) -> (bool, bool, f64) {
    if !RULE.extends(rule) || RULE.own(rule) != 0 {
        return (
            rule.call("satisfied", vslice![held]).booleanize(),
            rule.call("has_progress", &[]).booleanize(),
            rule.call("progress", vslice![held]).to(),
        );
    }
    let target = num(rule, "value");
    let op = whole(rule, "op");
    let met = match op {
        0 => held >= target - EPSILON,
        1 => held <= target + EPSILON,
        2 => (held - target).abs() <= EPSILON,
        3 => (held - target).abs() > EPSILON,
        _ => false,
    };
    let bar = op == 0 && target.abs() > EPSILON;
    let fraction = if bar {
        (held / target).clamp(0., 1.)
    } else {
        if met { 1. } else { 0. }
    };
    (met, bar, fraction)
}

fn result(entry: &mut Obj, values: &VarDictionary) -> (bool, Option<f64>) {
    if !ENTRY.extends(entry) || ENTRY.own(entry) != 0 {
        let met = entry.call("evaluate", vslice![values]).booleanize();
        let fraction = (!met && entry.call("has_progress", &[]).booleanize())
            .then(|| entry.call("progress", vslice![values]).to());
        return (met, fraction);
    }
    let rules = requirements(entry);
    if rules.is_empty() {
        return (false, None);
    }
    let all = flag(entry, "require_all");
    let mut bar = false;
    let mut best = 0f64;
    let mut sum = 0.;
    let mut won = all;
    for mut condition in rules.iter().cloned() {
        let held = values
            .get(&condition.get("stat"))
            .map_or(0., |v| crate::game_frame::float(&v));
        let (met, draw, fraction) = rule(&mut condition, held);
        won = if all { won && met } else { won || met };
        bar |= draw;
        best = best.max(fraction);
        sum += fraction;
    }
    (
        won,
        bar.then_some(if all { sum / rules.len() as f64 } else { best }),
    )
}

fn award(tracker: &mut Obj, player: &GString, progress: &mut Obj, entry: &Obj) -> bool {
    if TRACKER.own(tracker) & 8 != 0 {
        return tracker
            .call("_award", vslice![player, progress, entry, "earned"])
            .booleanize();
    }
    let id = entry.get("id").to::<StringName>();
    let at = Time::singleton().get_unix_time_from_system() as i64;
    let points = whole(entry, "points");
    if PROGRESS.own(progress) & 4 != 0 {
        if !progress
            .call("mark_unlocked", vslice![id, at, points])
            .booleanize()
        {
            return false;
        }
    } else {
        let mut unlocked = dict(progress, "unlocked");
        if unlocked.contains_key(&id) {
            return false;
        }
        unlocked.set(&id, at);
        progress.set("points", &(whole(progress, "points") + points).to_variant());
        progress.set("dirty", &true.to_variant());
    }
    if flag(tracker, "report_to_backbone")
        && let Some(mut reporter) = obj(tracker, "reporter")
    {
        reporter.call("queue", vslice![player, id, at]);
    }
    tracker.emit_signal("unlocked", vslice![player, entry]);
    if flag(tracker, "save_on_unlock") {
        tracker.call("_save", vslice![player, progress]);
    }
    true
}

fn evaluate(
    tracker: &mut Obj,
    player: &GString,
    progress: &mut Obj,
    stat: &StringName,
    entries: Vec<Obj>,
) -> i64 {
    if TRACKER.own(tracker) & 4 != 0 {
        return tracker
            .call("_evaluate", vslice![player, progress, stat])
            .try_to::<Obj>()
            .ok()
            .map_or(0, |result| whole(&result, "value"));
    }
    let mut count = 0;
    let mut bars = dict(tracker, "_fractions");
    for mut entry in entries {
        let id = entry.get("id").to::<StringName>();
        let unlocked = if PROGRESS.own(progress) & 2 != 0 {
            progress.call("is_unlocked", vslice![id]).booleanize()
        } else {
            dict(progress, "unlocked").contains_key(&id)
        };
        if unlocked {
            continue;
        }
        let (met, fraction) = result(&mut entry, &dict(progress, "values"));
        if met {
            if award(tracker, player, progress, &entry) {
                count += 1
            }
        } else if let Some(fraction) = fraction {
            let key = GString::from(format!("{player}#{id}").as_str());
            let old = bars.get(&key).map_or(-1., |v| crate::game_frame::float(&v));
            if (old - fraction).abs() >= 0.005 {
                bars.set(&key, fraction);
                tracker.emit_signal("progressed", vslice![player, entry, fraction]);
            }
        }
    }
    count
}

fn put(
    tracker: &mut Obj,
    player: &GString,
    stat: &StringName,
    reading: f64,
    merge: Option<i64>,
    entries: Vec<Obj>,
) -> Option<i64> {
    let mut progress = dict(tracker, "_players")
        .get(player)?
        .try_to::<Obj>()
        .ok()?;
    if !PROGRESS.extends(&progress) || PROGRESS.own(&progress) & 24 != 0 {
        return None;
    }
    let mut values = dict(&progress, "values");
    let value = values.get(stat).map_or(reading, |v| {
        let held = crate::game_frame::float(&v);
        match merge {
            Some(0) => held + reading,
            Some(2) => held.max(reading),
            Some(3) => held.min(reading),
            _ => reading,
        }
    });
    if PROGRESS.own(&progress) & 1 != 0 {
        progress.call("set_value", vslice![stat, value]);
    } else {
        values.set(stat, value);
        progress.set("dirty", &true.to_variant());
    }
    Some(evaluate(tracker, player, &mut progress, stat, entries))
}

pub(crate) fn set_value(
    tracker: &mut Obj,
    player: &GString,
    stat: &StringName,
    value: f64,
) -> Option<i64> {
    if !TRACKER.extends(tracker) || TRACKER.own(tracker) & 2 != 0 {
        return None;
    }
    let mut catalogue = obj(tracker, "catalogue")?;
    let entries = affected(&mut catalogue, stat);
    put(tracker, player, stat, value, None, entries)
}

fn record(tracker: &mut Obj, player: &GString, stat: &StringName, value: f64) -> Option<i64> {
    if !TRACKER.extends(tracker) || TRACKER.own(tracker) & 1 != 0 || !flag(tracker, "_started") {
        return None;
    }
    let mut catalogue = obj(tracker, "catalogue")?;
    let entries = affected(&mut catalogue, stat);
    let kind = mode(&mut catalogue, stat, &entries);
    if kind < 0 {
        return Some(0);
    }
    put(tracker, player, stat, value, Some(kind), entries)
}

fn on_reading(link: &Obj, id: &StringName, stat: &StringName, value: f64) {
    let Some(mut tracker) = obj(link, "tracker") else {
        return;
    };
    let player = dict(link, "key_map")
        .get(id)
        .map_or_else(|| GString::from(id), |v| v.stringify());
    let loaded = if !TRACKER.extends(&tracker) || TRACKER.own(&tracker) & 16 != 0 {
        tracker.call("has", vslice![player]).booleanize()
    } else {
        dict(&tracker, "_players").contains_key(&player)
    };
    if !loaded {
        return;
    }
    let Some(mut catalogue) = obj(&tracker, "catalogue") else {
        return;
    };
    let entries = affected(&mut catalogue, stat);
    let kind = mode(&mut catalogue, stat, &entries);
    if kind < 0 {
        return;
    }
    let reading = if kind == 0 {
        let key = GString::from(format!("{player}#{stat}").as_str());
        let mut totals = dict(link, "_last_session");
        let held = totals
            .get(&key)
            .map_or(0., |v| crate::game_frame::float(&v));
        totals.set(&key, value);
        let delta = if value >= held { value - held } else { value };
        if delta == 0. {
            return;
        }
        delta
    } else {
        value
    };
    if !TRACKER.extends(&tracker)
        || TRACKER.own(&tracker) & 1 != 0
        || put(&mut tracker, &player, stat, reading, Some(kind), entries).is_none()
    {
        tracker.call("record", vslice![player, stat, reading]);
    }
}

#[godot_api(secondary)]
impl GSSimAchievementTrackerNode {
    #[func]
    fn reading(id: StringName, stat: StringName, value: f64, link: Obj) {
        on_reading(&link, &id, &stat, value)
    }
    #[func]
    fn file_achievement(
        mut tracker: Obj,
        player: GString,
        stat: StringName,
        value: f64,
        replace: bool,
    ) -> Variant {
        let count = if replace {
            set_value(&mut tracker, &player, &stat, value)
        } else {
            record(&mut tracker, &player, &stat, value)
        };
        count.to_variant()
    }
}
