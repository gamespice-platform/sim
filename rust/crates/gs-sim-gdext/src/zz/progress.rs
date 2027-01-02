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
        "flush_playtime",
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

pub(crate) fn key(progress: &mut Obj, id: &Variant) -> Option<StringName> {
    let mut stats = obj(progress, "stats")?;
    let player = dict(progress, "players").get(id)?.try_to::<Obj>().ok()?;
    if flag(&player, "is_bot") {
        return None;
    }
    if PROGRESS.own(progress) & 0x600 != 0 {
        return progress
            .call("_begin_for", vslice![*id, player])
            .try_to()
            .ok();
    }
    let mut keys = progress.get("_keys").to::<VarDictionary>();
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
        progress.get("_ids").to::<VarDictionary>().set(&key, id);
        if key.to_variant() == *id {
            progress
                .get("_unkept")
                .to::<Dictionary<StringName, bool>>()
                .set(&key, true);
        }
        key
    };
    if !dict(&stats, "_players").contains_key(&key) {
        stats.call("begin", vslice![key, player.get("display_name")]);
        progress.call("_begin", vslice![key]);
        if let (Some(store), Some(mut rank)) = (obj(&stats, "store"), obj(progress, "rank")) {
            rank.call("load_baseline", vslice![store, *id]);
        }
    }
    Some(key)
}

fn record(progress: &mut Obj, id: &Variant, stat: &str) {
    file(progress, id, StringName::from(stat), 1.)
}

fn file(progress: &mut Obj, id: &Variant, stat: StringName, amount: f64) {
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) & 128 != 0 {
        progress.call("record", vslice![*id, stat, amount]);
        return;
    }
    if let Some(key) = key(progress, id)
        && let Some(mut stats) = obj(progress, "stats")
    {
        #[cfg(feature = "rank")]
        if crate::stat_tally::tracker::record(
            &mut stats,
            &key,
            &stat,
            amount,
            &VarDictionary::new(),
        )
        .is_some()
        {
            return;
        }
        stats.call("record", vslice![key, stat, amount]);
    }
}

fn publish(progress: &mut Obj, id: &Variant) {
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) & 256 != 0 {
        progress.call("publish_rank", vslice![*id]);
        return;
    }
    let (Some(mut rank), Some(mut stats)) = (obj(progress, "rank"), obj(progress, "stats")) else {
        return;
    };
    if let Some(key) = key(progress, id) {
        #[cfg(feature = "rank")]
        if let Some(session) = crate::stat_tally::tracker::session(&mut stats, &key)
            && crate::stat_tally::rank::publish(&mut rank, id, &session, obj(&stats, "schema"))
                .is_some()
        {
            return;
        }
        let values = stats.call("session_values", vslice![key]);
        rank.call(
            "publish_lifetime",
            vslice![*id, values, stats.get("schema")],
        );
    }
}

fn award(progress: &Obj, id: &Variant, source: &str, scale: f64) {
    let Some(mut points) = obj(progress, "points") else {
        return;
    };
    let source = StringName::from(source);
    if !POINTS.extends(&points) || POINTS.own(&points) != 0 {
        points.call("award", vslice![*id, source, scale]);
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
    let mut totals = points.get("totals").to::<VarDictionary>();
    let total = totals.get(id).map_or(0, |v| v.to::<i64>()) + amount;
    totals.set(id, total);
    let record = points.get("record_fn").to::<Callable>();
    if record.is_valid() {
        record.call(vslice![*id, points.get("stat_id"), amount as f64]);
    }
    points.emit_signal("awarded", vslice![*id, source, amount, total]);
}

pub(crate) fn flush(progress: &mut Obj, id: &Variant) {
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) & 2048 != 0 {
        progress.call("flush_playtime", vslice![*id]);
        return;
    }
    let Some(mut tracker) = obj(progress, "achievements") else {
        return;
    };
    let Some(key) = key(progress, id) else { return };
    let name = GString::from(&key);
    let Some(held) = dict(&tracker, "_players")
        .get(&name)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let mut pending = progress.get("_playtime_pending").to::<VarDictionary>();
    let dt = pending.get(id).map_or(0., |v| float(&v));
    let seconds = dict(&held, "values")
        .get("zz.seconds_played")
        .map_or(0., |v| float(&v));
    pending.set(id, 0.);
    if crate::service_frames::achievements::set_value(
        &mut tracker,
        &name,
        &StringName::from("zz.seconds_played"),
        seconds + dt,
    )
    .is_some()
    {
        return;
    }
    tracker.call(
        "set_value",
        vslice![name, StringName::from("zz.seconds_played"), seconds + dt],
    );
}

pub(super) fn survived(progress: &mut Obj, id: &Variant, hold: bool) {
    static SURVIVAL: Stock = Stock::new("zz_progress.gd", &["on_survived"]);
    if !SURVIVAL.extends(progress) || SURVIVAL.own(progress) != 0 {
        progress.call("on_survived", vslice![*id, hold]);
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
        progress.call(CALLS[action], vslice![*id]);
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
        progress.call("on_zombie_killed", vslice![*id, *kind, head]);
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
            let mut kills = progress.get("_map_kills").to::<VarDictionary>();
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
    fn file_stat(id: Variant, stat: StringName, value: f64, mut progress: Obj) {
        file(&mut progress, &id, stat, value)
    }
    #[func]
    fn progress_key(id: Variant, mut progress: Obj) -> StringName {
        key(&mut progress, &id).unwrap_or_default()
    }
    #[func]
    fn progress_entity(id: Variant, mut progress: Obj) -> StringName {
        let callback = progress.get("player_of_entity").to::<Callable>();
        let who = if callback.is_valid() {
            callback.call(vslice![id]).to::<StringName>()
        } else {
            StringName::from(&id.stringify())
        };
        if who.is_empty() {
            return StringName::from(format!("npc:{id}").as_str());
        }
        key(&mut progress, &who.to_variant()).unwrap_or_default()
    }
    #[func]
    fn progress_player(entity: i64, mut game: Obj) -> StringName {
        crate::zz_asks::player_for_entity(&mut game, entity)
            .map_or_else(StringName::default, |body| body.get("player_id").to())
    }
    #[func]
    fn achievement_unlocked(player: GString, entry: Obj, mut progress: Obj) {
        let id = StringName::from(&player);
        let who = dict(&progress, "_ids")
            .get(&id)
            .unwrap_or_else(|| id.to_variant());
        progress.emit_signal(
            "earned",
            vslice![who, entry.get("display_name"), entry.get("points")],
        );
    }
    #[func]
    fn progress_earned(id: StringName, title: GString, points: i64, mut game: Obj) {
        game.emit_signal("achievement_earned", vslice![id, title, points]);
    }
    #[func]
    fn flush_progress(mut progress: Obj, id: StringName) {
        let _entered = crate::stock::entered(&progress, "flush_playtime");
        flush(&mut progress, &id.to_variant())
    }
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
