//! `GSFpsController.apply_command` and `simulate_tick` for callers that move one player: run here, and by the script only
//! for a controller or a walk whose class has its own.

use godot::prelude::*;

use crate::game_frame::obj;
use crate::player_controller::drive::{own_tick, take_command, walk_one};
use crate::stock::Stock;

type Obj = Gd<Object>;

static CONTROLLER: Stock = Stock::new(
    "gs_fps_controller.gd",
    &["apply_command", "simulate_tick", "simulate_own_tick"],
);
const APPLY: u32 = 1;
const TICK: u32 = 2;
const OWN_TICK: u32 = 4;
static WALKER: Stock = Stock::new("gs_fps_roster_walk.gd", &["walk"]);

/// `controller.apply_command(command)`; null is no command.
pub(crate) fn give(controller: &Obj, command: &Variant) {
    if CONTROLLER.extends(controller) && CONTROLLER.own(controller) & APPLY == 0 {
        take_command(controller.clone(), command.try_to().ok());
    } else {
        let mut controller = controller.clone();
        controller.call("apply_command", std::slice::from_ref(command));
    }
}

/// `controller.simulate_tick(tick, delta)`.
pub(crate) fn tick(controller: &Obj, tick: i64, delta: f64) {
    if CONTROLLER.own(controller) & TICK != 0 || !CONTROLLER.extends(controller) {
        let args = [tick.to_variant(), delta.to_variant()];
        controller.clone().call("simulate_tick", &args);
        return;
    }
    stock_tick(controller, tick, delta);
}

/// The stock `simulate_tick`, which a class's own may call: through the controller's walk, else its own tick.
pub(crate) fn stock_tick(controller: &Obj, tick: i64, delta: f64) {
    let args = [tick.to_variant(), delta.to_variant()];
    let own = CONTROLLER.own(controller);
    let timers = controller.get("phase_timers").booleanize();
    if !timers
        && controller.get("own_walk").booleanize()
        && let Some(mut walk) = obj(controller, "_own_walk")
    {
        let ran = if WALKER.own(&walk) != 0 {
            let [tick, delta] = args.clone();
            walk.call("walk", &[controller.to_variant(), tick, delta])
                .booleanize()
        } else {
            walk_one(walk, controller.clone(), tick, delta)
        };
        if ran {
            return;
        }
    }
    if own & OWN_TICK != 0 {
        controller.clone().call("simulate_own_tick", &args);
        return;
    }
    let profiled = || obj(controller, "motor").is_some_and(|m| m.get("profile").booleanize());
    own_tick(controller.clone(), tick, delta, timers || profiled());
}
