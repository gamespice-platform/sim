//! The bowl's vote and quota. Every two seconds count people on both sides and bots at the wheel.
use super::{
    tick::GSSimBusesTick,
    world::{Obj, flag, int},
};
use crate::{
    game_frame::{num, obj},
    gs_bot::quota,
    stock::Stock,
    vote_tick::GSSimVoteTick,
};
use godot::builtin::AnyDictionary;
use godot::prelude::*;

static MODULE: Stock = Stock::new(
    "bfh_module.gd",
    &["_game_tick", "_keep_the_seats_full", "_bot_name"],
);
static VOTE: Stock = Stock::new("gs_vote_round_game.gd", &["advance"]);

pub(crate) fn tick(module: &mut Obj, delta: f64) -> bool {
    if !MODULE.extends(module) || MODULE.own(module) & 1 != 0 {
        return false;
    }
    if let Some(mut vote) = obj(module, "vote") {
        if VOTE.own(&vote) != 0 || !VOTE.extends(&vote) {
            vote.call("advance", vslice![delta]);
        } else if let Some(director) = obj(&vote, "director")
            && let Ok(native) = director.get("_native_tick").try_to::<Gd<GSSimVoteTick>>()
        {
            GSSimVoteTick::round_game(native, vote, delta);
        }
    }
    let since = num(module, "_since_bot_check") + delta;
    if since < 2.0 {
        module.set("_since_bot_check", &since.to_variant());
        return true;
    }
    module.set("_since_bot_check", &0.0f64.to_variant());
    if MODULE.own(module) & 2 != 0 {
        module.call("_keep_the_seats_full", &[]);
    } else {
        roster(module)
    }
    true
}

fn session(player: &Obj) -> i64 {
    let key = player.get("player_id").stringify().to_string();
    GString::from(key.strip_prefix('u').unwrap_or(&key)).to_int()
}

fn roster(module: &mut Obj) {
    let (Some(mut world), Some(mut bridge), Some(quota)) = (
        obj(module, "game"),
        obj(module, "bridge"),
        obj(module, "_quota"),
    ) else {
        return;
    };
    let mut drivers = Vec::new();
    let mut runners = Vec::new();
    let mut people = 0;
    let mut humans = 0;
    let mut names = Vec::new();
    static SIDES: Stock = Stock::new("bfh_game.gd", &["drivers", "runners", "_players_on"]);
    let players = world.get("players").to::<AnyDictionary>();
    let sides = world.get("sides").to::<AnyDictionary>();
    for side in 1..=2 {
        let active = if SIDES.own(&world) != 0 {
            world
                .call(if side == 1 { "drivers" } else { "runners" }, &[])
                .to::<godot::builtin::AnyArray>()
        } else {
            players
                .iter_shared()
                .filter(|(key, _)| sides.get(key).is_some_and(|v| v.to::<i64>() == side))
                .map(|(_, player)| player)
                .collect::<VarArray>()
                .upcast_any_array()
        };
        for item in active.iter_shared() {
            let Ok(player) = item.try_to::<Obj>() else {
                continue;
            };
            if flag(&player, "is_bot") {
                if side == 1 {
                    drivers.push(player)
                } else {
                    runners.push(session(&player))
                }
            } else {
                people += 1;
                if side == 1 {
                    humans += 1
                }
            }
        }
    }
    for id in runners {
        bridge.call("remove_player", vslice![id]);
    }
    let mut wanted = 0;
    if quota::enabled(module, "_bots")
        && let Some(config) = obj(&world, "config")
    {
        wanted = quota::wanted(quota, humans, int(&config, "driver_count"));
        let slots = obj(module, "server")
            .and_then(|s| obj(&s, "config"))
            .map_or(0, |c| int(&c, "max_players"));
        if slots > 0 {
            wanted = wanted.min((slots - people).max(0))
        }
    }
    let pool = module.get("_bot_pool").to::<VarArray>();
    for player in players
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        names.push(player.get("display_name").stringify());
    }
    for _ in drivers.len() as i64..wanted {
        let name = if MODULE.own(module) & 4 != 0 {
            module.call("_bot_name", vslice![world]).stringify()
        } else {
            quota::name(&pool, &names)
        };
        let Ok(bot) = bridge.call("add_bot", vslice![name, 1i64]).try_to::<Obj>() else {
            break;
        };
        names.push(bot.get("display_name").stringify());
        drivers.push(bot);
    }
    while drivers.len() as i64 > wanted {
        let Some(bot) = drivers.pop() else { break };
        bridge.call("remove_player", vslice![session(&bot)]);
    }
}

#[godot_api(secondary)]
impl GSSimBusesTick {
    #[func]
    fn module_tick(&self, mut module: Obj, delta: f64) {
        tick(&mut module, delta);
    }
    #[func]
    fn driver_quota(&self, mut module: Obj) {
        roster(&mut module)
    }
}
