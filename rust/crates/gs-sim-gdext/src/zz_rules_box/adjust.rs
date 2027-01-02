//! Survivor damage gates, team damage windows and zombie-specific box modifiers.
use super::{GSSimZzBoxRules, summary};
use crate::any_dict::AnySet as _;
use crate::{
    game_frame::{float, num, obj},
    stock::Stock,
    zz_asks::{allowed, dict, now, player_for_entity},
    zz_tick::{Obj, flag, int},
};
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "_adjust_damage",
        "_team_damage_hit",
        "can_be_harmed",
        "_playtime_of",
    ],
);
static TEAM: Stock = Stock::new(
    "zz_team_damage.gd",
    &["record", "damage_in_window", "reflects", "is_new"],
);

fn playtime(game: &mut Obj, player: &Obj) -> f64 {
    if GAME.own(game) & 8 != 0 {
        return float(&game.call("_playtime_of", vslice![*player]));
    }
    let held = obj(game, "progress").map_or(0., |mut progress| {
        let id = player.get("player_id");
        if crate::zz_own::says_again(&progress, &["playtime_of"]) {
            return float(&progress.call("playtime_of", &[id]));
        }
        let Some(tracker) = obj(&progress, "achievements") else {
            return 0.;
        };
        let key = dict(&progress, "_keys")
            .get(&id)
            .unwrap_or_else(|| id.clone())
            .stringify();
        let value = dict(&tracker, "_players")
            .get(&key)
            .and_then(|v| v.try_to::<Obj>().ok())
            .and_then(|held| dict(&held, "values").get("zz.seconds_played"))
            .map_or(0., |v| float(&v));
        value
            + dict(&progress, "_playtime_pending")
                .get(&id)
                .map_or(0., |v| float(&v))
    });
    held.max(num(player, "session_seconds"))
}

fn reflects(team: &mut Obj, player: &Obj) -> bool {
    if !TEAM.extends(team) || TEAM.own(team) & 12 != 0 {
        return team.call("reflects", vslice![*player]).booleanize();
    }
    let Some(config) = obj(team, "config") else {
        return false;
    };
    match int(&config, "friendly_fire_mode") {
        3 => true,
        2 if !flag(player, "is_bot") => {
            let minutes = num(&config, "rookie_minutes");
            if minutes <= 0. {
                return false;
            }
            let hook = team.get("playtime_fn").to::<Callable>();
            let seconds = if !hook.is_valid() {
                0.
            } else if hook.method_name() == Some(StringName::from("_playtime_of"))
                && let Some(mut game) = hook.object().filter(|g| GAME.extends(g))
            {
                playtime(&mut game, player)
            } else {
                float(&hook.call(vslice![*player]))
            };
            seconds < minutes * 60.
        }
        _ => false,
    }
}

fn record(team: &mut Obj, player: &Obj, amount: f64, time: f64) {
    if !TEAM.extends(team) || TEAM.own(team) & 3 != 0 {
        team.call("record", vslice![*player, amount, time]);
        return;
    }
    let Some(config) = obj(team, "config").filter(|_| !flag(player, "is_bot") && amount > 0.)
    else {
        return;
    };
    let id = player.get("player_id");
    let mut ledger = dict(team, "_ledger");
    let mut rows = ledger
        .get(&id)
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    rows.push(&varray![time, amount].to_variant());
    ledger.set(&id, &rows);
    let window = num(&config, "team_damage_window");
    while rows
        .get(0)
        .is_some_and(|v| time - float(&v.to::<VarArray>().at(0)) > window)
    {
        rows.pop_front();
    }
    let total = rows
        .iter_shared()
        .map(|v| float(&v.to::<VarArray>().at(1)))
        .sum::<f64>();
    for (threshold, history) in [
        ("team_damage_ban", "_banned_at"),
        ("team_damage_vote", "_voted_at"),
    ] {
        let limit = num(&config, threshold);
        let mut times = dict(team, history);
        let last = times.get(&id).map_or(f64::NEG_INFINITY, |v| float(&v));
        if limit <= 0. || total < limit || time - last < window {
            continue;
        }
        times.set(&id, time);
        if history == "_banned_at" {
            team.emit_signal(
                "ban_wanted",
                vslice![id, total, num(&config, "team_damage_ban_minutes")],
            );
        } else {
            team.emit_signal("voteban_wanted", vslice![id, total]);
        }
        return;
    }
}

fn team_hit(game: &mut Obj, shot: &mut Obj) {
    if GAME.own(game) & 2 != 0 {
        game.call("_team_damage_hit", vslice![*shot]);
        return;
    }
    let amount = num(shot, "amount");
    let Some(mut team) = obj(game, "team_damage").filter(|_| amount > 0.) else {
        return;
    };
    let Some(by) = player_for_entity(game, int(shot, "attacker")) else {
        return;
    };
    let Some(victim) = player_for_entity(game, int(shot, "victim")) else {
        return;
    };
    record(&mut team, &by, amount, now(game));
    if reflects(&mut team, &by) {
        let victim_now = shot.get("attacker");
        shot.set("victim", &victim_now);
        let mut context = dict(shot, "context");
        context.set("why", &StringName::from("reflected"));
        context.set("reflected_from", &victim.get("entity_id"));
    }
}

fn adjust(game: &mut Obj, damage: &mut Obj) {
    let target = int(damage, "victim");
    let source = int(damage, "attacker");
    let kind = target / 1_000_000_000_000;
    if kind == 1 {
        if !dict(damage, "context")
            .get("admin")
            .is_some_and(|v| v.booleanize())
            && let Some(player) = player_for_entity(game, target)
        {
            let id = player.get("player_id");
            let open = if GAME.own(game) & 4 != 0 {
                game.call("can_be_harmed", &[id]).booleanize()
            } else {
                now(game) >= num(&player, "shield_until")
                    && allowed(&game.get("harm_gate").to(), &id)
            };
            if !open {
                if crate::zz_own::says_again(damage, &["refuse"]) {
                    damage.call("refuse", vslice!["still loading"]);
                } else {
                    damage.set("refused", &true.to_variant());
                    damage.set("refusal", &"still loading".to_variant());
                    damage.set("amount", &0f64.to_variant());
                }
                return;
            }
        }
        if flag(game, "authoritative") && source != target && source != 0 {
            team_hit(game, damage);
        }
        return;
    }
    if kind != 2 {
        return;
    }
    let Some(by) = player_for_entity(game, source) else {
        return;
    };
    let Some(mut boxes) = obj(game, "boxes") else {
        return;
    };
    let id = by.get("player_id").to::<StringName>();
    let mut amount = num(damage, "amount") * summary::scale(&mut boxes, &id);
    if let Some(mut horde) = obj(game, "horde") {
        let npc = if crate::zz_own::says_again(&horde, &["npc_for_entity"]) {
            horde
                .call("npc_for_entity", vslice![target])
                .try_to::<Obj>()
                .ok()
        } else {
            dict(&horde, "_by_entity")
                .get(target)
                .and_then(|v| v.try_to::<Obj>().ok())
        };
        if let Some(def) = npc.and_then(|npc| obj(&npc, "def")) {
            amount = summary::damage(
                &mut boxes,
                &def.get("id").to(),
                num(&def, "max_health"),
                amount,
                &id,
            );
        }
    }
    damage.set("amount", &amount.to_variant());
}

pub(crate) fn dispatch(callback: &Callable, damage: &mut Obj) -> bool {
    if callback.method_name() != Some(StringName::from("_adjust_damage")) {
        return false;
    }
    let Some(mut game) = callback
        .object()
        .filter(|g| GAME.extends(g) && GAME.own(g) & 1 == 0)
    else {
        return false;
    };
    adjust(&mut game, damage);
    true
}

#[godot_api(secondary)]
impl GSSimZzBoxRules {
    #[func]
    fn adjust_damage(mut game: Obj, mut damage: Obj) {
        adjust(&mut game, &mut damage);
    }

    #[func]
    fn team_damage(mut game: Obj, mut damage: Obj) {
        let _entered = crate::stock::entered(&game, "_team_damage_hit");
        team_hit(&mut game, &mut damage);
    }

    #[func]
    fn playtime(mut game: Obj, player: Obj) -> f64 {
        let _entered = crate::stock::entered(&game, "_playtime_of");
        playtime(&mut game, &player)
    }
}
