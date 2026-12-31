//! Zombie Zone's award order and per-map counters. The statistics tracker
//! owns the lifetime store, its rate limits and achievement notifications.
use crate::{
    game_frame::{float, obj},
    stock::Stock,
    zz_asks::dict,
    zz_tick::{GSSimZzTick, Obj, flag},
};
use godot::prelude::*;

static PROGRESS: Stock = Stock::new(
    "zz_progress.gd",
    &[
        "on_downed",
        "on_revived",
        "on_died",
        "on_saved",
        "on_healed",
        "on_box",
        "on_zombie_killed",
        "record",
        "publish_rank",
        "_begin_for",
        "_key",
    ],
);
static POINTS: Stock = Stock::new("gs_stats_points.gd", &["award"]);
const STATS: [&str; 6] = [
    "zz.downs",
    "zz.revives",
    "zz.deaths",
    "zz.saves",
    "zz.team_heals",
    "zz.boxes_opened",
];
const CALLS: [&str; 6] = [
    "on_downed",
    "on_revived",
    "on_died",
    "on_saved",
    "on_healed",
    "on_box",
];

fn key(progress: &mut Obj, id: &Variant) -> Option<StringName> {
    let mut stats = obj(progress, "stats")?;
    let player = dict(progress, "players").get(id)?.try_to::<Obj>().ok()?;
    if flag(&player, "is_bot") {
        return None;
    }
    if PROGRESS.own(progress) & 0x600 != 0 {
        return progress
            .call("_begin_for", vslice![id, player])
            .try_to()
            .ok();
    }
    let mut keys = dict(progress, "_keys");
    let key = if let Some(key) = keys.get(id) {
        key.to::<StringName>()
    } else {
        let mut key = id.to::<StringName>();
        let durable = progress.get("durable_key_fn").to::<Callable>();
        if durable.is_valid() {
            let value = durable.call(std::slice::from_ref(id)).to_string();
            if !value.is_empty() {
                key = StringName::from(value.as_str());
            }
        }
        keys.set(id, &key);
        dict(progress, "_ids").set(&key, id);
        if key.to_variant() == *id {
            dict(progress, "_unkept").set(&key, true);
        }
        key
    };
    if !dict(&stats, "_players").contains_key(&key) {
        stats.call("begin", vslice![key, player.get("display_name")]);
        progress.call("_begin", vslice![key]);
        if let (Some(store), Some(mut rank)) = (obj(&stats, "store"), obj(progress, "rank")) {
            rank.call("load_baseline", vslice![store, id]);
        }
    }
    Some(key)
}

fn record(progress: &mut Obj, id: &Variant, stat: &str) {
    let stat = StringName::from(stat);
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) & 128 != 0 {
        progress.call("record", vslice![id, stat]);
        return;
    }
    if let Some(key) = key(progress, id)
        && let Some(mut stats) = obj(progress, "stats")
    {
        stats.call("record", vslice![key, stat, 1.0]);
    }
}

fn publish(progress: &mut Obj, id: &Variant) {
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) & 256 != 0 {
        progress.call("publish_rank", vslice![id]);
        return;
    }
    let (Some(mut rank), Some(mut stats)) = (obj(progress, "rank"), obj(progress, "stats")) else {
        return;
    };
    if let Some(key) = key(progress, id) {
        let values = stats.call("session_values", vslice![key]);
        rank.call("publish_lifetime", vslice![id, values, stats.get("schema")]);
    }
}

fn award(progress: &Obj, id: &Variant, source: &str, scale: f64) {
    let Some(mut points) = obj(progress, "points") else {
        return;
    };
    let source = StringName::from(source);
    if !POINTS.extends(&points) || POINTS.own(&points) != 0 {
        points.call("award", vslice![id, source, scale]);
        return;
    }
    let amount = (dict(&points, "sources")
        .get(&source)
        .map_or(0., |v| float(&v))
        * scale)
        .round() as i64;
    if amount <= 0 {
        return;
    }
    let mut totals = dict(&points, "totals");
    let total = totals.get(id).map_or(0, |v| v.to::<i64>()) + amount;
    totals.set(id, total);
    let record = points.get("record_fn").to::<Callable>();
    if record.is_valid() {
        record.call(vslice![id, points.get("stat_id"), amount as f64]);
    }
    points.emit_signal("awarded", vslice![id, source, amount, total]);
}

pub(super) fn survived(progress: &mut Obj, id: &Variant, hold: bool) {
    static SURVIVAL: Stock = Stock::new("zz_progress.gd", &["on_survived"]);
    if !SURVIVAL.extends(progress) || SURVIVAL.own(progress) != 0 {
        progress.call("on_survived", vslice![id, hold]);
        return;
    }
    record(
        progress,
        id,
        if hold {
            "zz.holds_survived"
        } else {
            "zz.maps_won"
        },
    );
}

pub(crate) fn event(progress: &mut Obj, id: &Variant, action: usize) {
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) & (1 << action) != 0 {
        progress.call(CALLS[action], vslice![id]);
        return;
    }
    apply(progress, id, action);
}

fn apply(progress: &mut Obj, id: &Variant, action: usize) {
    if matches!(action, 1 | 3) {
        award(progress, id, "objective", 1.);
    }
    record(progress, id, STATS[action]);
    if action == 2 {
        publish(progress, id);
    }
}

pub(super) fn killed(progress: &mut Obj, id: &Variant, kind: &StringName, head: bool) {
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) & 64 != 0 {
        progress.call("on_zombie_killed", vslice![id, kind, head]);
        return;
    }
    zombie(progress, id, kind, head);
}

fn zombie(progress: &mut Obj, id: &Variant, kind: &StringName, head: bool) {
    let kind = kind.to_string();
    let weight = match kind.as_str() {
        "common" | "sleeper" => 1.,
        "brute" => 25.,
        _ => 5.,
    };
    award(progress, id, "kill", weight);
    if head {
        award(progress, id, "headshot", 1.);
    }
    match kind.as_str() {
        "common" => {
            record(progress, id, "zz.commons_killed");
            let mut kills = dict(progress, "_map_kills");
            let count = kills.get(id).map_or(0, |v| v.to::<i64>());
            kills.set(id, count + 1);
        }
        "brute" => {
            record(progress, id, "zz.brutes_killed");
            record(progress, id, "zz.specials_killed");
        }
        "sleeper" => record(progress, id, "zz.sleepers_killed"),
        _ => record(progress, id, "zz.specials_killed"),
    }
    if head {
        record(progress, id, "zz.headshots");
    }
    publish(progress, id);
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn player_progress(mut progress: Obj, id: StringName, action: i64) {
        if (0..STATS.len() as i64).contains(&action) {
            apply(&mut progress, &id.to_variant(), action as usize);
        }
    }

    #[func]
    fn zombie_progress(mut progress: Obj, id: StringName, kind: StringName, head: bool) {
        zombie(&mut progress, &id.to_variant(), &kind, head);
    }
}
