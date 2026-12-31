//! Wipeout's stand-ins stay outside the human count. Only this module's own bots
//! can be evicted when a slot is needed.
use super::map::{child, flag, num};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static MODULE: Stock = Stock::new(
    "wo_module.gd",
    &["_game_tick", "_keep_the_round_full", "_note_pings"],
);
static QUOTA: Stock = Stock::new("gs_bot_quota.gd", &["wanted", "mode", "quota"]);
static CVAR: Stock = Stock::new("gs_convar.gd", &["get_bool", "get_int", "get_string"]);

fn enabled(owner: &Obj, name: &str) -> bool {
    let Some(mut cvar) = child(owner, name) else {
        return true;
    };
    if !CVAR.extends(&cvar) || CVAR.own(&cvar) & 1 != 0 {
        return cvar.call("get_bool", &[]).booleanize();
    }
    let text = cvar.get("_value").to_string().trim().to_ascii_lowercase();
    text.parse::<f64>().map_or_else(
        |_| matches!(text.as_str(), "true" | "yes" | "on" | "enabled"),
        |n| n != 0.,
    )
}

pub(crate) fn wanted(mut quota: Obj, humans: i64, slots: i64) -> i64 {
    if !QUOTA.extends(&quota) || QUOTA.own(&quota) != 0 {
        return quota
            .call("wanted", vslice![humans, slots])
            .try_to()
            .unwrap_or_default();
    }
    if humans == 0 && !enabled(&quota, "empty_cvar") {
        return 0;
    }
    let n = child(&quota, "quota_cvar")
        .map_or(0, |mut cvar| {
            if !CVAR.extends(&cvar) || CVAR.own(&cvar) & 2 != 0 {
                return cvar.call("get_int", &[]).to::<i64>();
            }
            let value = cvar.get("_value").to_string();
            value
                .parse::<i64>()
                .unwrap_or_else(|_| value.parse::<f64>().unwrap_or_default() as i64)
        })
        .max(0);
    let mode = child(&quota, "mode_cvar").map_or_else(String::new, |mut cvar| {
        if !CVAR.extends(&cvar) || CVAR.own(&cvar) & 4 != 0 {
            return cvar.call("get_string", &[]).to_string();
        }
        cvar.get("_value").to_string()
    });
    let mut count = match mode.trim().to_ascii_lowercase().as_str() {
        "off" => 0,
        "fixed" => n,
        "per_player" => n.saturating_mul(humans),
        _ => n - humans,
    };
    if slots > 0 {
        count = count.min(slots - humans)
    }
    count.max(0)
}

pub(crate) fn roster(module: &mut Obj) {
    let (Some(game), Some(mut bridge), Some(quota)) = (
        child(module, "game"),
        child(module, "bridge"),
        child(module, "_quota"),
    ) else {
        return;
    };
    let players = game.get("players").to::<VarDictionary>();
    let humans = players
        .iter_shared()
        .filter(|(_, player)| {
            player
                .try_to::<Obj>()
                .is_ok_and(|body| !flag(&body, "is_bot"))
        })
        .count() as i64;
    let mut ids = module.get("_bot_ids").to::<Array<StringName>>();
    for i in (0..ids.len()).rev() {
        if !players.contains_key(&ids.at(i)) {
            ids.remove(i);
        }
    }
    let slots = child(module, "server")
        .and_then(|server| child(&server, "config"))
        .map_or(-1, |config| num(&config, "max_players"));
    let target = if enabled(module, "_bots") {
        wanted(quota, humans, slots)
    } else {
        0
    };
    for _ in ids.len() as i64..target {
        let name = module.call("_bot_name", vslice![game]);
        let Ok(bot) = bridge.call("add_bot", &[name]).try_to::<Obj>() else {
            break;
        };
        ids.push(&bot.get("player_id").to::<StringName>());
    }
    while ids.len() as i64 > target {
        let Some(id) = ids.pop_back() else { break };
        let text = id.to_string();
        let session = text
            .strip_prefix('u')
            .unwrap_or(&text)
            .parse::<i64>()
            .unwrap_or_default();
        bridge.call("remove_player", vslice![session]);
    }
}

pub(crate) fn tick(module: &mut Obj, delta: f64) -> bool {
    if !MODULE.extends(module) || MODULE.own(module) & 1 != 0 {
        return false;
    }
    crate::round_module::GSSimRoundModule::game_tick(module.clone(), delta, 2.);
    true
}

pub(crate) fn due(module: &mut Obj) -> bool {
    if !MODULE.extends(module) {
        return false;
    }
    let own = MODULE.own(module);
    if own & 2 != 0 {
        module.call("_keep_the_round_full", &[]);
    } else {
        roster(module);
    }
    if own & 4 != 0 {
        module.call("_note_pings", &[]);
    } else {
        crate::round_module::GSSimRoundModule::note_pings(module.clone());
    }
    true
}
