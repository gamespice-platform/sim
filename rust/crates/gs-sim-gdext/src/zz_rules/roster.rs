//! Stand-ins fill the configured roster. A person joining displaces the newest stand-in first.
use super::GSSimZzRules;
use super::{Obj, flag, int, obj};
use crate::stock::Stock;
use godot::prelude::*;

fn cvar(owner: &Obj, name: &str) -> Option<GString> {
    let var = obj(owner, name)?;
    Some(var.get("_value").stringify())
}

fn enabled(owner: &Obj, name: &str) -> bool {
    let Some(value) = cvar(owner, name) else {
        return true;
    };
    let value = value.to_string().trim().to_lowercase();
    value.parse::<f64>().map_or_else(
        |_| matches!(value.as_str(), "true" | "yes" | "on" | "enabled"),
        |n| n != 0.0,
    )
}

fn team_size(world: &Obj, config: &Obj) -> i64 {
    let mut target = int(&config.get("minimum_players"));
    let doc = crate::zz_asks::dict(world, "map_doc");
    if flag(config, "team_from_map") && !doc.is_empty() {
        if !crate::zz_asks::is_survival(world) {
            target = target.max(int(&config.get("exodus_team")));
        }
        target = target.max(doc.get("survivors").map_or(0, |n| int(&n)));
    }
    target
}

fn wanted(quota: &Obj, humans: i64, slots: i64, team: i64) -> i64 {
    let mode = cvar(quota, "mode_cvar")
        .unwrap_or_default()
        .to_string()
        .trim()
        .to_lowercase();
    let count = cvar(quota, "quota_cvar")
        .and_then(|v| v.to_string().parse::<f64>().ok())
        .unwrap_or_default()
        .max(0.0) as i64;
    if humans == 0 && !enabled(quota, "empty_cvar") {
        return 0;
    }
    let bots = match mode.as_str() {
        "off" => 0,
        "fixed" => count,
        "per_player" => count.saturating_mul(humans),
        _ => count.max(team) - humans,
    };
    if slots > 0 {
        bots.min(slots - humans).max(0)
    } else {
        bots.max(0)
    }
}

fn name(world: &Obj, players: &AnyDictionary) -> GString {
    let pools = ["_bot_names", "_bot_fallback"].map(|name| {
        world
            .get(name)
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array())
    });
    let used = players
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .map(|p| p.get("display_name").stringify())
        .collect::<Vec<_>>();
    let salt = players.len() as u64;
    let at = crate::random::unit_at(
        crate::random::child(crate::random::mix(salt), "gs_bot_names"),
        0,
    );
    for round in 1..100 {
        for names in &pools {
            let start = (at * names.len() as f64) as usize;
            for i in 0..names.len() {
                let base = names.at((start + i) % names.len()).stringify();
                let proposed = if round == 1 {
                    base
                } else {
                    GString::from(&format!("{base} {round}"))
                };
                if !used.contains(&proposed) {
                    return proposed;
                }
            }
        }
    }
    GString::from(&format!("Rook {salt}"))
}

pub(super) fn fill(module: &mut Obj) {
    static MODULE: Stock = Stock::new("zz_module.gd", &["_keep_the_round_full"]);
    if MODULE.own(module) != 0 {
        module.call("_keep_the_round_full", &[]);
        return;
    }
    let (Some(mut world), Some(mut bridge), Some(quota)) = (
        obj(module, "game"),
        obj(module, "bridge"),
        obj(module, "_quota"),
    ) else {
        return;
    };
    let Some(config) = obj(&world, "config") else {
        return;
    };
    let players = crate::zz_asks::dict(&world, "players");
    let humans = players
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .filter(|p| !flag(p, "is_bot"))
        .count() as i64;
    let mut ids = module.get("_bot_ids").to::<Array<StringName>>();
    for i in (0..ids.len()).rev() {
        if !players.contains_key(&ids.at(i).to_variant()) {
            ids.remove(i);
        }
    }
    let slots = obj(module, "server")
        .and_then(|s| obj(&s, "config"))
        .map_or(-1, |s| int(&s.get("max_players")));
    world.set("server_slots", &slots.to_variant());
    let mut target = if enabled(module, "_bots") {
        wanted(&quota, humans, slots, team_size(&world, &config))
    } else {
        0
    };
    let limit = int(&config.get("bot_max"));
    if limit > 0 {
        target = target.min(limit)
    }
    for _ in ids.len() as i64..target {
        let display = name(module, &players);
        let Ok(bot) = bridge.call("add_bot", vslice![display]).try_to::<Obj>() else {
            break;
        };
        ids.push(&bot.get("player_id").to::<StringName>());
    }
    while ids.len() as i64 > target {
        let Some(id) = ids.pop() else { break };
        let session = id
            .to_string()
            .trim_start_matches('u')
            .parse::<i64>()
            .unwrap_or_default();
        bridge.call("remove_player", vslice![session]);
    }
}

#[godot_api(secondary)]
impl GSSimZzRules {
    /// The stand-ins brought to the quota now, for a check that cannot wait for the module's own clock.
    #[func]
    fn fill_round(mut module: Obj) {
        fill(&mut module);
    }
}
