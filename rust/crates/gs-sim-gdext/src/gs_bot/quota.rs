//! A server's bot quota, limited by the seats it has left.
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static QUOTA: Stock = Stock::new("gs_bot_quota.gd", &["wanted", "mode", "quota"]);
static CVAR: Stock = Stock::new("gs_convar.gd", &["get_bool", "get_int", "get_string"]);

pub(crate) fn enabled(owner: &Obj, name: &str) -> bool {
    let Some(mut cvar) = obj(owner, name) else {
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
    let n = obj(&quota, "quota_cvar")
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
    let mode = obj(&quota, "mode_cvar").map_or_else(String::new, |mut cvar| {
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

/// Same hashed starting point and ordered fallback as GSBotNames.pick.
pub(crate) fn name(pool: &VarArray, used: &[GString]) -> GString {
    choose(&[pool], used)
}

fn choose(pools: &[&VarArray], used: &[GString]) -> GString {
    let Some(pool) = pools.iter().find(|p| !p.is_empty()) else {
        return GString::new();
    };
    let salt = used.len() as u64;
    let at = crate::random::unit_at(
        crate::random::child(crate::random::mix(salt), "gs_bot_names"),
        0,
    );
    for round in 1..100 {
        for pool in pools {
            let start = (at * pool.len() as f64) as usize;
            for i in 0..pool.len() {
                let base = pool.at((start + i) % pool.len()).stringify();
                let candidate = if round == 1 {
                    base
                } else {
                    GString::from(&format!("{base} {round}"))
                };
                if !used.contains(&candidate) {
                    return candidate;
                }
            }
        }
    }
    GString::from(&format!("{} {salt}", pool.at(0).stringify()))
}

pub(crate) fn pick(
    module: &mut Obj,
    world: &Obj,
    players: &godot::builtin::AnyDictionary,
    field: &str,
) -> GString {
    static SC: Stock = Stock::new("sc_module.gd", &["_bot_name"]);
    static WO: Stock = Stock::new("wo_module.gd", &["_bot_name"]);
    static DD: Stock = Stock::new("dd_module.gd", &["_bot_name"]);
    if [&SC, &WO, &DD]
        .iter()
        .any(|stock| stock.extends(module) && stock.own(module) != 0)
    {
        return module.call("_bot_name", vslice![world]).stringify();
    }
    let used: Vec<_> = players
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .map(|player| player.get(field).stringify())
        .collect();
    let pool = module.get("_bot_pool").to::<VarArray>();
    let fallback = module.get("_bot_fallback").to::<VarArray>();
    choose(&[&pool, &fallback], &used)
}

pub(crate) fn stand_ins(module: &mut Obj) {
    let (Some(game), Some(mut bridge), Some(quota)) = (
        obj(module, "game"),
        obj(module, "bridge"),
        obj(module, "_quota"),
    ) else {
        return;
    };
    let players = game.get("players").to::<godot::builtin::AnyDictionary>();
    let humans = players
        .iter_shared()
        .filter(|(_, player)| {
            player
                .try_to::<Obj>()
                .is_ok_and(|body| !body.get("is_bot").booleanize())
        })
        .count() as i64;
    let mut ids = module.get("_bot_ids").to::<Array<StringName>>();
    for i in (0..ids.len()).rev() {
        if !players.contains_key(&ids.at(i)) {
            ids.remove(i);
        }
    }
    let slots = obj(module, "server")
        .and_then(|server| obj(&server, "config"))
        .map_or(-1, |config| config.get("max_players").to());
    let target = if enabled(module, "_bots") {
        wanted(quota, humans, slots)
    } else {
        0
    };
    for _ in ids.len() as i64..target {
        let name = pick(module, &game, &players, "display_name").to_variant();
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
