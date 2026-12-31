//! Respawn floors and wait announcements on a kill, including warmup with respawns disabled.
use super::{Obj, num, obj};
use crate::fc_tick::who;
use crate::stock::Stock;
use godot::classes::{RandomNumberGenerator, Time};
use godot::prelude::*;

static GAME: Stock = Stock::new("fc_game.gd", &["_apply_respawn_delay"]);
static QUEUE: Stock = Stock::new("gs_respawn_queue.gd", &["enqueue", "enqueue_at"]);
static DELAY: Stock = Stock::new(
    "fc_respawn_delay.gd",
    &["pick", "range_for", "hold", "note"],
);

pub(super) fn queue(game: &mut Obj, entity: i64) {
    if GAME.extends(game) && GAME.own(game) == 0 {
        apply(game, entity, true);
    } else {
        game.call("_apply_respawn_delay", &vslice![entity]);
    }
}

pub(super) fn apply(game: &mut Obj, entity: i64, warmup: bool) {
    if let Some(matched) = obj(game, "match_node")
        && let Some(mut queue) = obj(&matched, "respawns")
    {
        let tick = game.get("_tick").to::<i64>();
        let key = GString::from(&entity.to_string());
        if warmup
            && matched.get("state").to::<i64>() == 1
            && let (Some(config), Some(rules)) = (obj(&matched, "config"), obj(&matched, "rules"))
        {
            let disabled = config.get("respawn_disabled").to::<i64>();
            if disabled == 1 || (disabled < 0 && rules.get("respawn_disabled").booleanize()) {
                let delay = num(&rules, "respawn_delay_sec");
                if !QUEUE.extends(&queue) || QUEUE.own(&queue) & 1 != 0 {
                    queue.call("enqueue", &vslice![key, tick, delay]);
                } else {
                    let due = tick + (delay * num(&queue, "_tick_rate")).round().max(0.0) as i64;
                    queue.get("_waiting").to::<VarDictionary>().set(&key, due);
                }
            }
        }
        if let Some(mut delay) = obj(game, "respawn_delay") {
            let team = who::side(game, entity);
            let custom = !DELAY.extends(&delay) || DELAY.own(&delay) != 0;
            let sec = if custom {
                delay.call("pick", &vslice![team, entity, tick]).to::<f64>()
            } else {
                pick(&delay, team, entity, tick)
            };
            if sec >= 0.0 {
                let rate = game.get("tick_rate").to::<i64>();
                let due = if custom {
                    delay
                        .call("hold", &vslice![entity, tick, sec, rate])
                        .to::<i64>()
                } else {
                    let due = tick + (sec * rate as f64).round().max(0.0) as i64;
                    delay.get("floors").to::<VarDictionary>().set(entity, due);
                    due
                };
                if !QUEUE.extends(&queue) || QUEUE.own(&queue) & 2 != 0 {
                    queue.call("enqueue_at", &vslice![key, due]);
                } else {
                    queue.get("_waiting").to::<VarDictionary>().set(&key, due);
                }
                if custom {
                    delay.call("note", &vslice![entity, sec]);
                } else {
                    let until =
                        Time::singleton().get_ticks_msec() as i64 + (sec * 1000.0).round() as i64;
                    delay.get("waits").to::<VarDictionary>().set(entity, until);
                }
                game.emit_signal("respawn_wait_started", &vslice![entity, sec]);
            }
        }
    }
    if warmup {
        game.emit_signal("death_queued", &vslice![entity]);
    }
}

fn pick(delay: &Obj, team: i64, entity: i64, tick: i64) -> f64 {
    let range = |key: &str, fallback: &str| {
        delay
            .get(key)
            .to::<VarDictionary>()
            .get(team)
            .map(|v| crate::game_frame::float(&v))
            .filter(|&v| v > 0.0)
            .unwrap_or_else(|| num(delay, fallback)) as f32
    };
    let low = range("team_min", "min_sec");
    let high = range("team_max", "max_sec");
    if low <= 0.0 && high <= 0.0 {
        return -1.0;
    }
    if high <= 0.0 || (high - low).abs() < (high.abs() * 1.0e-5).max(1.0e-5) {
        return f64::from(low);
    }
    if high < low {
        let mut reported = delay.get("_reported").to::<VarDictionary>();
        if !reported.contains_key(team) {
            reported.set(team, true);
            godot_error!("fc_respawn_delay: team {team} max {high} below min {low}, using min");
        }
        return f64::from(low);
    }
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(godot::global::hash(&varray![entity, tick].to_variant()) as u64);
    f64::from(rng.randf_range(low, high))
}
