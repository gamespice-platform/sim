//! Wipeout's stand-ins stay outside the human count. Only this module's own bots
//! can be evicted when a slot is needed.
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static MODULE: Stock = Stock::new(
    "wo_module.gd",
    &["_game_tick", "_keep_the_round_full", "_note_pings"],
);
pub(crate) fn roster(module: &mut Obj) {
    crate::gs_bot::quota::stand_ins(module)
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
