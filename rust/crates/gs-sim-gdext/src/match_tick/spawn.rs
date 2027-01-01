//! Match respawn queue and spawn selector, shared by warmup, live rounds and early release.
use super::GSSimMatchTick;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
static MATCH: Stock = Stock::new(
    "gs_match.gd",
    &[
        "choose_spawn",
        "_threats_against",
        "_forget_freed_spawns",
        "_drain_respawns",
    ],
);
static BOARD: Stock = Stock::new("gs_scoreboard.gd", &["find", "present_players"]);
/// None of these is in the stock script: a point class that declares one replaces that part.
static POINT: Stock = Stock::new(
    "gs_spawn_point.gd",
    &["is_available", "has_tag", "mark_used"],
);
const IS_AVAILABLE: u32 = 1;
const HAS_TAG: u32 = 2;
const MARK_USED: u32 = 4;
static SELECTOR: Stock = Stock::new(
    "gs_spawn_selector.gd",
    &["choose", "_danger_at", "_fallback"],
);
const CHOOSE: u32 = 1;
const DANGER_AT: u32 = 2;
const FALLBACK: u32 = 4;
static QUEUE: Stock = Stock::new("gs_respawn_queue.gd", &["take_ready"]);

fn stock(rule: &Stock, of: &Obj) -> bool {
    rule.extends(of) && rule.own(of) == 0
}

pub(crate) fn ready(matched: &Obj, tick: i64) -> Vec<GString> {
    let Some(mut queue) = obj(matched, "respawns") else {
        return Vec::new();
    };
    if stock(&QUEUE, &queue) {
        return take(&queue, tick);
    }
    queue
        .call("take_ready", vslice![tick])
        .to::<Array<GString>>()
        .iter_shared()
        .collect()
}

/// `GSRespawnQueue.take_ready`: who is due by `tick`, taken off the queue, in key order.
fn take(queue: &Obj, tick: i64) -> Vec<GString> {
    let mut waiting = queue.get("_waiting").to::<VarDictionary>();
    let mut keys: Vec<GString> = waiting
        .iter_shared()
        .filter_map(|(key, due)| (due.to::<i64>() <= tick).then(|| key.to::<GString>()))
        .collect();
    keys.sort_by_cached_key(|key| key.to_string());
    for key in &keys {
        waiting.remove(key);
    }
    keys
}

fn record(matched: &Obj, key: &GString) -> Option<Obj> {
    let mut board = obj(matched, "scoreboard")?;
    if stock(&BOARD, &board) {
        board
            .get("_records")
            .to::<VarDictionary>()
            .get(key)?
            .try_to()
            .ok()
    } else {
        board.call("find", &[key.to_variant()]).try_to().ok()
    }
}

pub(crate) fn active(matched: &Obj, key: &GString) -> bool {
    record(matched, key).is_some_and(|r| flag(&r, "present") && !flag(&r, "spectating"))
}

pub(super) fn drain(matched: &mut Obj, tick: i64) {
    if MATCH.own(matched) & 8 != 0 {
        matched.call("_drain_respawns", vslice![tick]);
        return;
    }
    drain_stock(matched, tick)
}

pub(super) fn drain_stock(matched: &mut Obj, tick: i64) {
    for key in ready(matched, tick) {
        if active(matched, &key) {
            let point = choose(matched, &key, tick, StringName::default());
            matched.emit_signal("respawn_due", vslice![key, point, tick]);
        }
    }
}

/// `GSScoreboard.present_players`: everybody here who plays.
pub(super) fn present(board: &mut Obj) -> Vec<Obj> {
    if stock(&BOARD, board) {
        return board
            .get("_records")
            .to::<VarDictionary>()
            .iter_shared()
            .filter_map(|(_, v)| v.try_to::<Obj>().ok())
            .filter(|r| flag(r, "present") && !flag(r, "spectating"))
            .collect();
    }
    board
        .call("present_players", &[])
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|v| v.try_to().ok())
        .collect()
}

/// Where the enemies of `team` are. Enemies only: spawning people away from their own side scatters a squad across the
/// map. With no team everybody but the one spawning is an enemy.
fn enemies(matched: &Obj, key: &GString, team: i64) -> Array<Vector3> {
    let mut out = Array::new();
    let position = matched.get("position_fn").to::<Callable>();
    if !position.is_valid() {
        return out;
    }
    let Some(mut board) = obj(matched, "scoreboard") else {
        return out;
    };
    for record in present(&mut board) {
        let other = record.get("key").to::<GString>();
        if other == *key || team > 0 && whole(&record, "team") == team {
            continue;
        }
        #[cfg(feature = "motor")]
        if position.method_name() == Some(StringName::from("_spawn_position"))
            && let Some(mut game) = position.object()
        {
            static GAME: Stock = Stock::new("fc_game_tick.gd", &["_spawn_position"]);
            if stock(&GAME, &game) {
                let at = crate::fc_tick::who::player_of(
                    &mut game,
                    other.to_string().parse().unwrap_or_default(),
                )
                .and_then(|p| obj(&p, "controller"))
                .and_then(|c| obj(&c, "state"))
                .map_or(Vector3::ZERO, |s| s.get("position").to());
                out.push(at);
                continue;
            }
        }
        if let Ok(at) = position.call(&[other.to_variant()]).try_to::<Vector3>() {
            out.push(at);
        }
    }
    out
}

pub(crate) fn choose(matched: &Obj, key: &GString, tick: i64, mut tag: StringName) -> Option<Obj> {
    if MATCH.own(matched) & 1 != 0 || !MATCH.extends(matched) {
        return matched
            .clone()
            .call("choose_spawn", vslice![*key, tick, tag])
            .try_to()
            .ok();
    }
    choose_stock(matched, key, tick, tag)
}

pub(super) fn choose_stock(
    matched: &Obj,
    key: &GString,
    tick: i64,
    mut tag: StringName,
) -> Option<Obj> {
    if MATCH.own(matched) & 4 != 0 {
        matched.clone().call("_forget_freed_spawns", &[]);
    }
    let raw = matched.get("_spawn_points");
    let points = raw.to::<AnyArray>();
    let mut live = Vec::new();
    for index in (0..points.len()).rev() {
        match points.at(index).try_to::<Obj>() {
            Ok(p) if p.is_instance_valid() => live.push(p),
            _ => {
                raw.call("remove_at", vslice![index as i64]);
            }
        }
    }
    if live.is_empty() {
        return None;
    }
    live.reverse();
    let team = record(matched, key).map_or(0, |r| whole(&r, "team"));
    if tag == StringName::default()
        && team > 0
        && let Some(mut teams) = obj(matched, "teams")
    {
        static TEAM: Stock = Stock::new(
            "gs_team_manager.gd",
            &["team", "_ensure_indexed", "reindex"],
        );
        let side = if stock(&TEAM, &teams) && flag(&teams, "_indexed") {
            teams.get("_by_id").to::<VarDictionary>().get(team)
        } else {
            Some(teams.call("team", vslice![team]))
        };
        if let Some(side) = side.and_then(|v| v.try_to::<Obj>().ok()) {
            tag = side.get("spawn_tag").to();
        }
    }
    let mut selector = obj(matched, "spawns")?;
    let threats = if MATCH.own(matched) & 2 != 0 {
        matched
            .clone()
            .call("_threats_against", vslice![team, *key])
            .to()
    } else {
        enemies(matched, key, team)
    };
    selector.set("threats", &threats.to_variant());
    if !SELECTOR.extends(&selector) || SELECTOR.own(&selector) & CHOOSE != 0 {
        return selector
            .call("choose", vslice![raw, tick, team, tag])
            .try_to()
            .ok();
    }
    select(&mut selector, &live, &raw, &threats, tick, team, &tag)
}

fn allowed(p: &Obj, team: i64) -> bool {
    let side = whole(p, "team");
    flag(p, "enabled") && (team <= 0 || side <= 0 || side == team)
}

fn name(p: &Obj) -> String {
    p.get("name").stringify().to_string()
}

/// `is_available`: on, of the side, and past its cooldown.
fn available(p: &mut Obj, tick: i64, team: i64) -> bool {
    if POINT.own(p) & IS_AVAILABLE != 0 {
        return p.call("is_available", vslice![tick, team]).booleanize();
    }
    let last = whole(p, "last_used_tick");
    allowed(p, team) && (last < 0 || tick - last >= whole(p, "cooldown_ticks"))
}

fn tagged(p: &mut Obj, tag: &StringName) -> bool {
    if *tag == StringName::default() {
        return true;
    }
    if POINT.own(p) & HAS_TAG != 0 {
        return p.call("has_tag", vslice![*tag]).booleanize();
    }
    p.get("tags").to::<Array<StringName>>().contains(tag)
}

/// `GSSpawnSelector.choose` over `points`, the ones of `raw` that still exist.
///
/// It never answers "no spawn" while an enabled point is there: with every point blocked or cooling down it gives the
/// least recently used one, preferring the player's own side.
fn select(
    selector: &mut Obj,
    points: &[Obj],
    raw: &Variant,
    threats: &Array<Vector3>,
    tick: i64,
    team: i64,
    tag: &StringName,
) -> Option<Obj> {
    let filter = selector.get("filter_fn").to::<Callable>();
    let danger = selector.get("danger_fn").to::<Callable>();
    let mut best = None;
    let mut score = f64::NEG_INFINITY;
    let own = SELECTOR.own(selector);
    for p in points {
        let mut p = p.clone();
        if !available(&mut p, tick, team) || !tagged(&mut p, tag) {
            continue;
        }
        if filter.is_valid() && !filter.call(&[p.to_variant()]).booleanize() {
            continue;
        }
        let distance = if own & DANGER_AT != 0 {
            crate::game_frame::float(&selector.call("_danger_at", vslice![p]))
        } else if danger.is_valid() {
            crate::game_frame::float(&danger.call(&[p.to_variant()]))
        } else if threats.is_empty() {
            0.0
        } else {
            let at = p.get("global_position").to::<Vector3>();
            let near = threats
                .iter_shared()
                .map(|v| at.distance_to(v) as f64)
                .fold(f64::INFINITY, f64::min);
            if near <= num(selector, "blocked_radius") {
                continue;
            }
            near
        };
        if distance == f64::INFINITY {
            continue;
        }
        let value = distance + num(&p, "weight");
        if value > score {
            best = Some(p.clone());
            score = value;
        } else if (value - score).abs() < (value.abs() * 0.00001).max(0.00001)
            && best.as_ref().is_some_and(|b| name(&p) < name(b))
        {
            best = Some(p.clone());
        }
    }
    let selections = (whole(selector, "_selections") + 1).to_variant();
    selector.set(
        "_selections",
        &selections,
    );
    if best.is_none() && own & FALLBACK != 0 {
        best = selector
            .call("_fallback", vslice![*raw, tick, team])
            .try_to()
            .ok();
    } else if best.is_none() {
        best = points
            .iter()
            .filter(|p| flag(p, "enabled"))
            .min_by_key(|p| (!allowed(p, team), whole(p, "last_used_tick"), name(p)))
            .cloned();
        if best.is_some() {
            let fallbacks = (whole(selector, "_fallbacks") + 1).to_variant();
            selector.set(
                "_fallbacks",
                &fallbacks,
            );
        } else {
            unusable(tick);
        }
    }
    if let Some(p) = best.as_mut() {
        if POINT.own(p) & MARK_USED != 0 {
            p.call("mark_used", vslice![tick]);
        } else {
            p.set("last_used_tick", &tick.to_variant());
            p.set("last_user", &GString::new().to_variant());
        }
    }
    best
}

fn unusable(tick: i64) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        let more = vdict! { "tick": tick };
        log.call(
            "warn",
            vslice!["match.spawn", "no usable spawn point at all", more],
        );
    }
}

#[godot_api(secondary)]
impl GSSimMatchTick {
    /// `GSSpawnSelector.choose`, with the selector's own `threats`.
    #[func]
    fn select_spawn(
        mut selector: Obj,
        points: Variant,
        tick: i64,
        team: i64,
        tag: StringName,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimMatchTick.select_spawn");
        let live: Vec<Obj> = points
            .to::<AnyArray>()
            .iter_shared()
            .filter_map(|p| p.try_to::<Obj>().ok())
            .filter(|p| p.is_instance_valid())
            .collect();
        let threats = selector.get("threats").to::<Array<Vector3>>();
        select(&mut selector, &live, &points, &threats, tick, team, &tag)
    }

    /// `GSRespawnQueue.take_ready`.
    #[func]
    fn take_ready(queue: Obj, tick: i64) -> Array<GString> {
        crate::calls::hit("GSSimMatchTick.take_ready");
        take(&queue, tick).into_iter().collect()
    }
}
