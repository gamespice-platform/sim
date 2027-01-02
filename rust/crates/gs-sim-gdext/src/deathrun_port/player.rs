//! One Deathrun motor turn, including its predicted and replayed steps.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Names, Obj, tick::GSSimDeathrunTick};
use crate::game_frame::obj;
use crate::net_glue::flag;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{CharacterBody3D, Node};
use godot::prelude::*;

static PLAYER: Stock = Stock::new(
    "dr_player.gd",
    &[
        "simulate",
        "before_tick",
        "step_controller",
        "_tick_controller",
        "_before_tick",
        "_after_tick",
    ],
);
static STAGE: Stock = Stock::new("dr_course_table.gd", &["after_player"]);
static GAME: Stock = Stock::new("dr_game_state.gd", &["step_against_view"]);
static CLIENT: Stock = Stock::new("dr_client.gd", &["_stamp"]);

thread_local! {
    static TICKER:Gd<GSSimDeathrunTick> = GSSimDeathrunTick::new_gd();
}
fn ticker() -> Gd<GSSimDeathrunTick> {
    TICKER.with(Clone::clone)
}
fn open(node: &Gd<Node>) -> bool {
    let mut at = Some(node.clone());
    while let Some(current) = at {
        if current.has_meta("gs_load_gate")
            && let Ok(gate) = current.get_meta("gs_load_gate").try_to::<Obj>()
        {
            return crate::net_glue::whole(&gate, "_state") == 2;
        }
        at = current.get_parent();
    }
    !node.has_meta("gs_load_gate_settling")
}
pub(super) fn before(player: &Obj, delta: f64) -> bool {
    if !PLAYER.extends(player) || PLAYER.own(player) & 2 != 0 {
        return player
            .clone()
            .call("before_tick", vslice![delta])
            .booleanize();
    }
    let Ok(node) = player.clone().try_cast::<Node>() else {
        return false;
    };
    if node.is_inside_tree() && !node.can_process() {
        return false;
    }
    if let Some(sampler) = obj(player, "sampler")
        && let Some(controller) = obj(player, "controller")
    {
        if node.is_inside_tree() && !open(&node) {
            if let Some(empty) = crate::player_controller::drive::new_command() {
                crate::controller_turn::give(&controller, &empty.to_variant());
            }
            return true;
        }
        if let Some(command) = crate::player_controller::sampler::sample_command(sampler, delta) {
            if let Ok(stamp) = player.get("command_stamp").try_to::<Callable>()
                && stamp.is_valid()
            {
                if let Some(client) = stamp.object().filter(|client| {
                    stamp.method_name().is_some_and(|name| name == "_stamp")
                        && CLIENT.extends(client)
                        && CLIENT.own(client) == 0
                }) {
                    crate::gs_client::input::stamp(
                        client.clone(),
                        Some(command.clone()),
                        &client.get("_stamp_buttons").to(),
                    );
                } else {
                    stamp.call(vslice![command]);
                }
            }
            crate::controller_turn::give(&controller, &command.to_variant());
        }
    }
    true
}
fn motor(player: &Obj, controller: &Obj, tick: i64, delta: f64, served: bool) {
    if PLAYER.own(player) & 8 != 0 {
        player
            .clone()
            .call("_tick_controller", vslice![tick, delta, served]);
        return;
    }
    if served
        && obj(player, "config").is_some_and(|cfg| flag(&cfg, "native_walk"))
        && let Some(walk) = obj(player, "_roster_walk")
        && crate::player_controller::drive::walk_one(walk, controller.clone(), tick, delta)
    {
        return;
    }
    crate::controller_turn::tick(controller, tick, delta);
}

pub(super) fn step(player: &Obj, tick: i64, delta: f64, served: bool) {
    if !PLAYER.extends(player) || PLAYER.own(player) & 4 != 0 {
        player
            .clone()
            .call("step_controller", vslice![tick, delta, served]);
        return;
    }
    if PLAYER.own(player) & 16 != 0 {
        player.clone().call("_before_tick", vslice![tick]);
    } else if let Some(mut stage) = obj(player, "stage") {
        super::world::pose(&mut stage, tick);
    }
    let Some(controller) = obj(player, "controller") else {
        return;
    };
    let scale = ticker().bind().scale(player);
    let restore = obj(&controller, "tunables")
        .filter(|_| scale < 1.)
        .map(|mut tuning| {
            let speed = tuning.get("max_speed").to::<f64>();
            tuning.set("max_speed", &(speed * scale).to_variant());
            (tuning, speed)
        });
    motor(player, &controller, tick, delta, served);
    if let Some((mut tuning, speed)) = restore {
        tuning.set("max_speed", &speed.to_variant());
    }
}
fn after(player: Obj, tick: i64) {
    let ticker = ticker();
    let Some(mut stage) = obj(&player, "stage") else {
        ticker.bind().stand(player);
        return;
    };
    if !STAGE.extends(&stage)
        || STAGE.own(&stage) & 1 != 0
        || flag(&stage, "_own_moves")
        || flag(&stage, "_own_pads")
    {
        stage.call("after_player", vslice![ticker, player, tick]);
        return;
    }
    ticker.bind().after(
        player,
        stage.get("_pose_table").try_to().ok(),
        stage.get("_zone_table").try_to().ok(),
        stage.get("_sent").to(),
        stage.get("fired").to(),
        Vector2i::new(
            tick as i32,
            crate::net_glue::whole(&stage, "tick_rate").max(1) as i32,
        ),
    );
}

pub(super) fn singles(game: &mut Obj, tick: i64, delta: f64) {
    let hulls = GAME.own(game) != 0;
    let names = Names::new();
    for (id, value) in game.get("players").to::<AnyDictionary>().iter_shared() {
        let Ok(mut player) = value.try_to::<Obj>() else {
            continue;
        };
        if !names.plays(&player) {
            continue;
        }
        if hulls {
            let work = Callable::from_object_method(&player, "simulate")
                .bindv(&varray![tick, delta].upcast_any_array());
            game.call("step_against_view", vslice![id, tick, work]);
            continue;
        }
        crate::hull_step::against(game, &id, tick, || {
            if !PLAYER.extends(&player) || PLAYER.own(&player) & 1 != 0 {
                player.call("simulate", vslice![tick, delta]);
            } else if before(&player, delta) {
                step(&player, tick, delta, true);
            }
        });
    }
}
#[derive(GodotClass)]
#[class(base=CharacterBody3D,init)]
pub struct GSSimDeathrunPlayer {
    base: Base<CharacterBody3D>,
}
#[godot_api]
impl GSSimDeathrunPlayer {
    #[func(gd_self)]
    fn simulate(this: Gd<Self>, tick: i64, delta: f64) {
        let player = this.upcast::<Object>();
        if before(&player, delta) {
            step(&player, tick, delta, true);
        }
    }
    #[func(gd_self)]
    fn before_tick(this: Gd<Self>, delta: f64) -> bool {
        let _entered = crate::stock::entered(&this, "before_tick");
        before(&this.upcast(), delta)
    }
    #[func(gd_self)]
    fn step_controller(
        this: Gd<Self>,
        tick: i64,
        delta: f64,
        #[opt(default = false)] served: bool,
    ) {
        let _entered = crate::stock::entered(&this, "step_controller");
        step(&this.upcast(), tick, delta, served)
    }
    #[func(gd_self)]
    fn _before_tick(this: Gd<Self>, tick: i64) {
        if let Some(mut stage) = obj(&this.upcast(), "stage") {
            super::world::pose(&mut stage, tick);
        }
    }
    #[func(gd_self)]
    fn _tick_controller(this: Gd<Self>, tick: i64, delta: f64, served: bool) {
        let _entered = crate::stock::entered(&this, "_tick_controller");
        let player = this.upcast::<Object>();
        if let Some(controller) = obj(&player, "controller") {
            motor(&player, &controller, tick, delta, served);
        }
    }
    #[func(gd_self)]
    fn _after_tick(this: Gd<Self>, tick: i64, _state: Obj) {
        after(this.upcast(), tick);
    }
}
