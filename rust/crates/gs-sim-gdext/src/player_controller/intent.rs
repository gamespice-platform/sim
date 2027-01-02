//! `GSPlayerController.simulate` and what it runs: a tick of either controller from a `GSPlayerIntent`.

use godot::classes::CharacterBody3D;
use godot::prelude::*;

use super::drive::new_command;
use super::tps::GSSimTps;
use crate::controller_turn;
use crate::game_frame::obj;
use crate::names::{names, read, read_dict, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

const INTENT_SCRIPT: &str = "res://addons/gs_player_controller/core/gs_player_intent.gd";
/// JUMP, CROUCH, SPRINT and WALK, which are the same bits in `GSPlayerIntent.Btn` and `GSFpsCommand`.
const MOVE_BUTTONS: i64 = 15;

static BASE: Stock = Stock::new("gs_player_controller.gd", &["simulate"]);
static FPS: Stock = Stock::new("gs_fps_controller.gd", &["_apply_intent"]);
static TPS: Stock = Stock::new("gs_tps_controller.gd", &["_apply_intent", "character_body"]);
static INTENT: Stock = Stock::new("gs_player_intent.gd", &["diff_from"]);
static SWITCH: Stock = Stock::new("gs_player_controller_switch.gd", &["active_controller"]);

names!(Keys {
    active,
    active_id = "_active",
    buttons,
    controllers = "_controllers",
    input_enabled,
    last_buttons = "_last_buttons",
    last_intent = "_last_intent",
    move_ = "move",
    pitch,
    pressed,
    released,
    tick = "_tick",
    intent_tick = "tick",
    view_pitch,
    view_yaw,
    yaw,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSFpsController._apply_intent`: the intent as a command, and one tick with it.
pub(super) fn give(controller: &mut Obj, intent: &Obj, delta: f64) {
    let Some(mut command) = new_command() else {
        return;
    };
    KEYS.with(|k| {
        write(&mut command, &k.move_, read::<Vector2>(intent, &k.move_));
        write(&mut command, &k.yaw, read::<f64>(intent, &k.view_yaw));
        write(&mut command, &k.pitch, read::<f64>(intent, &k.view_pitch));
        let buttons = read::<i64>(intent, &k.buttons) & MOVE_BUTTONS;
        write(&mut command, &k.buttons, buttons);
    });
    controller_turn::give(controller, &command.to_variant());
    let tick = KEYS.with(|k| read::<i64>(controller, &k.tick));
    controller_turn::tick(controller, tick, delta);
    KEYS.with(|k| {
        let tick: i64 = read(controller, &k.tick);
        write(controller, &k.tick, tick + 1);
    });
}

fn apply(controller: &mut Obj, intent: Option<Obj>, idle: impl Fn() -> Option<Obj>, delta: f64) {
    if TPS.extends(controller) && TPS.own(controller) == 0 {
        let body = controller
            .get("_body")
            .try_to::<Gd<CharacterBody3D>>()
            .ok()
            .filter(|body| body.is_instance_valid())
            .or_else(|| controller.call("character_body", &[]).try_to().ok());
        GSSimTps {}.apply(controller.clone(), body, intent, delta);
        return;
    }
    let Some(intent) = intent.or_else(idle) else {
        return;
    };
    if FPS.extends(controller) && FPS.own(controller) == 0 {
        give(controller, &intent, delta);
    } else {
        controller.call("_apply_intent", &[intent.to_variant(), delta.to_variant()]);
    }
}

/// `GSPlayerController.simulate`.
pub(super) fn simulate(mut controller: Obj, intent: Option<Obj>, delta: f64) -> bool {
    let Some(mut intent) = intent else {
        return false;
    };
    let previous = KEYS.with(|k| {
        read::<bool>(&controller, &k.active).then(|| read::<i64>(&controller, &k.last_buttons))
    });
    let Some(previous) = previous else {
        return false;
    };
    let own_diff = !INTENT.extends(&intent) || INTENT.own(&intent) != 0;
    if own_diff {
        intent.call("diff_from", &[previous.to_variant()]);
    }
    let on = KEYS.with(|k| {
        let buttons: i64 = read(&intent, &k.buttons);
        if !own_diff {
            write(&mut intent, &k.pressed, buttons & !previous);
            write(&mut intent, &k.released, previous & !buttons);
        }
        write(&mut controller, &k.last_buttons, buttons);
        controller.set(&k.last_intent, &intent.to_variant());
        read::<bool>(&controller, &k.input_enabled)
    });
    // Still applied with everything released: a frozen player keeps falling and sliding.
    let idle = || {
        let mut script = godot::classes::ResourceLoader::singleton().load(INTENT_SCRIPT)?;
        let mut idle: Obj = script.call("new", &[]).try_to().ok()?;
        KEYS.with(|k| {
            for key in [&k.intent_tick, &k.view_yaw, &k.view_pitch] {
                idle.set(key, &intent.get(key));
            }
        });
        Some(idle)
    };
    apply(&mut controller, on.then(|| intent.clone()), idle, delta);
    on
}

/// `GSPlayerControllerSwitch.simulate`: the active controller's.
pub(super) fn switched(mut switch: Obj, intent: Option<Obj>, delta: f64) -> bool {
    let controller = if SWITCH.extends(&switch) && SWITCH.own(&switch) == 0 {
        KEYS.with(|k| read_dict(&switch, &k.controllers).get(&switch.get(&k.active_id)))
    } else {
        Some(switch.call("active_controller", &[]))
    };
    let Some(mut controller) = controller.and_then(|c| c.try_to::<Obj>().ok()) else {
        return false;
    };
    if BASE.extends(&controller) && BASE.own(&controller) == 0 {
        return simulate(controller, intent, delta);
    }
    controller
        .call("simulate", &[intent.to_variant(), delta.to_variant()])
        .booleanize()
}

/// `gs_fps_roster_walk.gd`'s `tick`: walked, else the controller's own tick; whether it was walked.
pub(super) fn turn(mut walker: Obj, controller: Obj, tick: i64, delta: f64) -> bool {
    static WALKER: Stock = Stock::new("gs_fps_roster_walk.gd", &["walk"]);
    let walked = if WALKER.extends(&walker) && WALKER.own(&walker) == 0 {
        super::drive::walk_one(walker, controller.clone(), tick, delta)
    } else {
        let args = [
            controller.to_variant(),
            tick.to_variant(),
            delta.to_variant(),
        ];
        walker.call("walk", &args).booleanize()
    };
    if !walked {
        controller_turn::tick(&controller, tick, delta);
    }
    walked
}

/// `GSFpsController.eye_transform`: the motor's eye over the feet, turned by the state's angles.
pub(crate) fn eye_transform(controller: &Obj) -> Option<Transform3D> {
    let state = obj(controller, "state")?;
    let at = crate::fps_state::get(&state, "position").to::<Vector3>();
    let height = if let Some(motor) = obj(controller, "motor") {
        crate::script_answers::eye(&motor, &state)?.y - at.y
    } else {
        let tuning = obj(controller, "tunables")?;
        (tuning.get("stand_height").to::<f64>() - tuning.get("radius").to::<f64>() * 0.5) as f32
    };
    let (yaw, pitch) = KEYS.with(|k| {
        (
            crate::fps_state::read::<f64>(&state, "yaw"),
            read::<f64>(&state, &k.pitch),
        )
    });
    let basis = Basis::from_axis_angle(Vector3::UP, yaw.to_radians() as f32)
        * Basis::from_axis_angle(Vector3::RIGHT, pitch.to_radians() as f32);
    Some(Transform3D::new(basis, at + Vector3::UP * height))
}
