//! The mountain clock, road clearance and the host's stand-ins. A person
//! takes the newest quota bot's slot, never one placed by a game rule.
use super::{
    game::{dict, int},
    tick::GSSimDeliveryTick,
};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;

static MODULE: Stock = Stock::new(
    "dd_module.gd",
    &["_game_tick", "_keep_bots", "_anyone_hauling"],
);
static VOTE: Stock = Stock::new("gs_vote_timed_game.gd", &["advance"]);
static DELIVERY_VOTE: Stock = Stock::new("dd_vote.gd", &["is_waiting_for_road", "note_road_clear"]);

/// Whether a person is on a road and not yet delivered: `_anyone_hauling` of a module's own class, else [`hauled`].
pub(crate) fn hauling(module: &mut Obj) -> bool {
    if MODULE.own(module) & 4 != 0 {
        return module.call("_anyone_hauling", &[]).booleanize();
    }
    hauled(module)
}

pub(crate) fn hauled(module: &Obj) -> bool {
    let Some(game) = obj(module, "game") else {
        return false;
    };
    dict(&game, "drivers")
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .any(|driver| {
            !driver.get("is_bot").booleanize()
                && obj(&driver, "truck").is_some()
                && obj(&driver, "trip").is_some_and(|trip| int(&trip, "state") != 3)
        })
}

fn vote(module: &mut Obj, delta: f64) {
    let Some(mut vote) = obj(module, "vote") else {
        return;
    };
    if VOTE.extends(&vote) && VOTE.own(&vote) == 0 {
        if let Some(director) = obj(&vote, "director")
            && let Ok(native) = director
                .get("_native_tick")
                .try_to::<Gd<crate::vote_tick::GSSimVoteTick>>()
        {
            crate::vote_tick::GSSimVoteTick::timed_game(native, vote.clone(), delta);
        }
    } else {
        vote.call("advance", vslice![delta]);
    }
    let Some(mut director) = obj(&vote, "director") else {
        return;
    };
    let waiting = if !DELIVERY_VOTE.extends(&vote) || DELIVERY_VOTE.own(&vote) & 1 != 0 {
        vote.call("is_waiting_for_road", &[]).booleanize()
    } else {
        obj(&director, "rules").is_some_and(|rules| int(&rules, "time_up") == 1)
            && obj(&director, "clock").is_some_and(|clock| clock.get("_expired").booleanize())
            && crate::vote_tick::round_finishing(&director)
    };
    if waiting && !hauling(module) {
        if DELIVERY_VOTE.own(&vote) & 2 != 0 {
            vote.call("note_road_clear", &[]);
        } else {
            director.call("note_round_end", &[]);
        }
    }
}

fn roster(module: &mut Obj) {
    if MODULE.own(module) & 2 != 0 {
        module.call("_keep_bots", &[]);
        return;
    }
    let (Some(world), Some(mut bridge), Some(quota)) = (
        obj(module, "game"),
        obj(module, "bridge"),
        obj(module, "_quota"),
    ) else {
        return;
    };
    let drivers = dict(&world, "drivers");
    let humans = drivers
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .filter(|driver| !driver.get("is_bot").booleanize())
        .count() as i64;
    let mut keys = module.get("_bot_keys").to::<Array<StringName>>();
    for i in (0..keys.len()).rev() {
        if !drivers.contains_key(&keys.at(i)) {
            keys.remove(i);
        }
    }
    let slots = obj(module, "server")
        .and_then(|server| obj(&server, "config"))
        .map_or(-1, |config| int(&config, "max_players"));
    let wanted = crate::gs_bot::quota::wanted(quota, humans, slots);
    while (keys.len() as i64) < wanted {
        let name = crate::gs_bot::quota::pick(module, &world, &drivers, "name");
        let Ok(key) = bridge
            .call("add_bot", vslice![name])
            .try_to_relaxed::<StringName>()
        else {
            break;
        };
        keys.push(&key);
    }
    while keys.len() as i64 > wanted {
        let Some(key) = keys.pop() else { break };
        bridge.call("remove_bot", vslice![key]);
    }
}

pub(crate) fn tick(module: &mut Obj, delta: f64) -> bool {
    if !MODULE.extends(module) || MODULE.own(module) & 1 != 0 {
        return false;
    }
    vote(module, delta);
    let elapsed = num(module, "_since_roster") + delta;
    let due = elapsed >= 2.;
    module.set(
        "_since_roster",
        &(if due { 0. } else { elapsed }).to_variant(),
    );
    if due {
        roster(module);
    }
    true
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn module_tick(mut module: Obj, delta: f64) {
        tick(&mut module, delta);
    }
    /// The stand-ins brought to the quota now, for a check that cannot wait for the module's own clock.
    #[func]
    fn keep_bots(mut module: Obj) {
        roster(&mut module);
    }
}
