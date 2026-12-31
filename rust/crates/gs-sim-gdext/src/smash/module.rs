//! Layout ballots and stand-in quotas use the server's tick, including between rounds.
use super::game::Obj;
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use crate::vote_tick::GSSimVoteTick;
use godot::prelude::*;

static MODULE: Stock = Stock::new("sc_module.gd", &["_game_tick", "_keep_the_round_full"]);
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
    let since = num(module, "_since_roster_check") + delta;
    if since < 2.0 {
        module.set("_since_roster_check", &since.to_variant());
        return true;
    }
    module.set("_since_roster_check", &0.0f64.to_variant());
    if MODULE.own(module) & 2 == 0 {
        crate::gs_bot::quota::stand_ins(module);
    } else {
        module.call("_keep_the_round_full", &[]);
    }
    true
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn stand_ins(mut module: Obj) {
        crate::gs_bot::quota::stand_ins(&mut module);
    }
    #[func]
    fn module_tick(mut module: Obj, delta: f64) {
        tick(&mut module, delta);
    }
}
