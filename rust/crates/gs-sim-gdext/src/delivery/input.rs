//! Driver and walker input. The clock keeps advancing under the loading
//! cover, but a covered client never sends a command or a position.
use super::game::{dict, int};
use super::tick::GSSimDeliveryTick;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Input, InputMap, Node3D, RigidBody3D, Script, node::ProcessMode};
use godot::global::Key;
use godot::prelude::*;
type Obj = Gd<Object>;

static CLIENT: Stock = Stock::new(
    "dd_client.gd",
    &[
        "_driver",
        "_covered",
        "_sample",
        "_speed_of",
        "_walk",
        "_sample_walk",
        "_on_road",
        "_tv",
    ],
);
static TOUCH: Stock = Stock::new("dd_touch.gd", &["held"]);
static TRUCK: Stock = Stock::new("dd_truck.gd", &["forward_speed"]);
static TRUCK_NET: Stock = Stock::new("dd_truck_net.gd", &["speed_ms"]);
static WALKER: Stock = Stock::new("dd_walker.gd", &["step", "facing"]);
static GAME: Stock = Stock::new("dd_game.gd", &["set_command"]);

pub(super) fn driver(client: &mut Obj) -> Option<Obj> {
    if CLIENT.own(client) & 1 != 0 {
        return client.call("_driver", &[]).try_to().ok();
    }
    let game = obj(client, "game")?;
    dict(&game, "drivers")
        .get(&client.get("local_key"))?
        .try_to()
        .ok()
}

pub(super) fn covered(client: &mut Obj) -> bool {
    if CLIENT.own(client) & 2 != 0 {
        return client.call("_covered", &[]).booleanize();
    }
    crate::game_input::covered(client)
}

pub(super) fn forward_speed(truck: &Obj) -> f64 {
    if !TRUCK.extends(truck) || TRUCK.own(truck) != 0 {
        return truck.clone().call("forward_speed", &[]).to();
    }
    let Ok(body) = truck.clone().try_cast::<RigidBody3D>() else {
        return 0.;
    };
    f64::from(
        -body
            .get_global_basis()
            .col_c()
            .dot(body.get_linear_velocity()),
    )
}
pub(super) fn speed(client: &mut Obj, me: &Obj) -> f64 {
    if CLIENT.own(client) & 8 != 0 {
        return client.call("_speed_of", vslice![*me]).to();
    }
    let Some(mut truck) = obj(me, "truck") else {
        return 0.;
    };
    if client.get("_offline").booleanize() {
        return forward_speed(&truck);
    }
    let Some(mut net) = truck
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_node_or_null("Net"))
    else {
        return 0.;
    };
    if !TRUCK_NET.extends(&net) || TRUCK_NET.own(&net) != 0 {
        return net.call("speed_ms", &[]).to();
    }
    num(&net.clone().upcast(), "net_speed") / 3.6
}

fn held(action: &str, key: Key) -> f64 {
    let input = Input::singleton();
    let pressed = if InputMap::singleton().has_action(action) {
        input.is_action_pressed(action)
    } else {
        input.is_key_pressed(key)
    };
    if pressed { 1. } else { 0. }
}

fn touch(client: &mut Obj, id: &str) -> f64 {
    let Some(mut touch) = obj(client, "touch") else {
        return 0.;
    };
    let name = StringName::from(id);
    if CLIENT.own(client) & 128 != 0 {
        return client.call("_tv", vslice![name]).to();
    }
    if !TOUCH.extends(&touch) || TOUCH.own(&touch) != 0 {
        return touch.call("held", vslice![name]).to();
    }
    if dict(&touch, "down")
        .get(&name)
        .is_some_and(|v| v.booleanize())
    {
        1.
    } else {
        0.
    }
}

fn directions(client: &mut Obj) -> [f64; 4] {
    let input = Input::singleton();
    [
        f64::from(input.get_action_strength("ui_up"))
            + held("dd_throttle", Key::W)
            + touch(client, "gas"),
        f64::from(input.get_action_strength("ui_down"))
            + held("dd_brake", Key::S)
            + touch(client, "brake"),
        f64::from(input.get_action_strength("ui_left"))
            + held("dd_left", Key::A)
            + touch(client, "left"),
        f64::from(input.get_action_strength("ui_right"))
            + held("dd_right", Key::D)
            + touch(client, "right"),
    ]
}

fn busy(client: &Obj) -> bool {
    obj(client, "garage").is_some_and(|garage| garage.get("visible").booleanize())
        || super::nodes::typing(client)
}

fn fresh(client: &Obj, name: &str) -> Option<Obj> {
    let mut script = client.get(name).try_to::<Gd<Script>>().ok()?;
    script.call("new", &[]).try_to().ok()
}

fn sample(client: &mut Obj, me: &Option<Obj>, covered: bool) -> Option<Obj> {
    if CLIENT.own(client) & 4 != 0 {
        return client.call("_sample", vslice![*me]).try_to().ok();
    }
    if !covered && let Some(command) = obj(client, "command_override") {
        return Some(command);
    }
    let mut command = fresh(client, "_command_type")?;
    let Some(me) = me.as_ref().filter(|me| {
        !covered && obj(me, "truck").is_some() && !me.get("on_foot").booleanize() && !busy(client)
    }) else {
        command.set("brake", &1.0.to_variant());
        return Some(command);
    };
    let [forward, back, left, right] = directions(client);
    if back > 0. && speed(client, me) > 0.8 {
        command.set("brake", &back.clamp(0., 1.).to_variant());
    } else {
        command.set(
            "throttle",
            &(forward.clamp(0., 1.) - back.clamp(0., 1.)).to_variant(),
        );
    }
    command.set("steer", &(right - left).clamp(-1., 1.).to_variant());
    let hand = held("dd_handbrake", Key::SPACE) + touch(client, "hand") > 0.;
    command.set("handbrake", &hand.to_variant());
    Some(command)
}

fn intent(client: &mut Obj, covered: bool) -> Option<Obj> {
    if !covered && CLIENT.own(client) & 32 != 0 {
        return client.call("_sample_walk", &[]).try_to().ok();
    }
    if !covered && let Some(mut command) = obj(client, "walk_override") {
        return command.call("copy_intent", &[]).try_to().ok();
    }
    let mut intent = fresh(client, "_intent_type")?;
    let menu = obj(client, "settings")
        .and_then(|settings| obj(&settings, "menu"))
        .is_some_and(crate::input_gates::screens);
    let mouse = client.get("_mouse").to::<Vector2>();
    let jump = client.get("_wheel_jump").booleanize();
    client.set("_mouse", &Vector2::ZERO.to_variant());
    client.set("_wheel_jump", &false.to_variant());
    if covered || menu || busy(client) {
        return Some(intent);
    }
    let [forward, back, left, right] = directions(client);
    let movement = Vector2::new(
        (right - left).clamp(-1., 1.) as f32,
        (forward - back).clamp(-1., 1.) as f32,
    );
    let jump = held("dd_handbrake", Key::SPACE) > 0. || jump || touch(client, "jump") > 0.;
    let sprint = held("dd_run", Key::SHIFT) > 0.;
    let buttons = i64::from(jump) | (i64::from(sprint) << 2);
    intent.set("move", &movement.to_variant());
    intent.set("buttons", &buttons.to_variant());
    intent.set("look", &(mouse * 0.0025).to_variant());
    Some(intent)
}

fn facing(walker: &mut Obj) -> f64 {
    if WALKER.own(walker) & 2 != 0 {
        return walker.call("facing", &[]).to();
    }
    obj(walker, "controller")
        .and_then(|controller| obj(&controller, "state"))
        .map_or(0., |state| num(&state, "facing"))
}

fn walk(client: &mut Obj, me: &Option<Obj>, covered: bool, delta: f64) {
    if CLIENT.own(client) & 16 != 0 {
        client.call("_walk", vslice![*me, delta]);
        return;
    }
    let Some(mut walker) = obj(client, "walker") else {
        return;
    };
    let offline = client.get("_offline").booleanize();
    let on_road = if CLIENT.own(client) & 64 != 0 {
        client.call("_on_road", &[]).booleanize()
    } else if offline {
        me.as_ref()
            .is_some_and(|driver| obj(driver, "truck").is_some() && obj(driver, "trip").is_some())
    } else {
        obj(client, "bridge").is_some_and(|bridge| {
            dict(&bridge, "trip_view")
                .get("on_road")
                .is_some_and(|v| v.booleanize())
        })
    };
    let walking = me
        .as_ref()
        .is_some_and(|driver| driver.get("on_foot").booleanize())
        && !on_road;
    walker.set("visible", &walking.to_variant());
    let Ok(mut node) = walker.clone().try_cast::<Node3D>() else {
        return;
    };
    node.set_process_mode(if walking {
        ProcessMode::INHERIT
    } else {
        ProcessMode::DISABLED
    });
    if !walking {
        return;
    }
    let Some(mut move_intent) = intent(client, covered) else {
        return;
    };
    if !WALKER.extends(&walker) || WALKER.own(&walker) & 1 != 0 {
        walker.call("step", vslice![move_intent, delta]);
    } else {
        let tick = int(&walker, "tick") + 1;
        walker.set("tick", &tick.to_variant());
        move_intent.set("tick", &tick.to_variant());
        if let Some(mut controller) = obj(&walker, "controller") {
            #[cfg(all(
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present"
            ))]
            crate::player_controller::tps::simulate(&mut controller, &walker, move_intent, delta);
            #[cfg(not(all(
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present"
            )))]
            controller.call("simulate", vslice![move_intent, delta]);
            if let Some(mut figure) =
                obj(&walker, "figure").and_then(|figure| figure.try_cast::<Node3D>().ok())
            {
                let mut rotation = figure.get_rotation();
                rotation.y = facing(&mut walker) as f32;
                figure.set_rotation(rotation);
            }
        }
    }
    if offline
        && !covered
        && let Some(mut game) = obj(client, "game")
    {
        let key = client.get("local_key").to::<StringName>();
        let at = node.get_global_position();
        let yaw = facing(&mut walker);
        #[cfg(all(feature = "net_core", feature = "net_bits"))]
        super::net::walk_player(&mut game, &key, at, yaw);
        #[cfg(not(all(feature = "net_core", feature = "net_bits")))]
        game.call("walk", vslice![key, at, yaw]);
    }
}

pub(super) fn physics(client: &mut Obj, delta: f64) {
    let me = driver(client);
    let covered = covered(client);
    let command = sample(client, &me, covered);
    client.set("command", &command.to_variant());
    walk(client, &me, covered, delta);
    if client.get("_offline").booleanize() {
        if !covered
            && let Some(mut me) = me
            && obj(&me, "truck").is_some()
            && !me.get("on_foot").booleanize()
            && !me.get("assisted").booleanize()
            && !obj(client, "garage").is_some_and(|garage| garage.get("visible").booleanize())
            && let Some(mut game) = obj(client, "game")
        {
            if GAME.extends(&game) && GAME.own(&game) == 0 {
                me.set("command", &command.to_variant());
            } else {
                game.call("set_command", vslice![client.get("local_key"), command]);
            }
        }
        return;
    }
    #[cfg(all(feature = "net_core", feature = "net_bits"))]
    {
        let (Some(net), Some(mut bridge)) = (obj(client, "net"), obj(client, "bridge")) else {
            return;
        };
        if !crate::net_frame::running(&net) {
            return;
        }
        if let Some(mut link) = obj(client, "link")
            && link.has_method("is_playing")
            && !link.call("is_playing", &[]).booleanize()
        {
            return;
        }
        let Some(clock) = obj(&net, "clock") else {
            return;
        };
        let ticks = crate::net_clock_frame::advance(&clock, delta);
        if covered {
            return;
        }
        let mut report = VarArray::new();
        if let Some(mut walker) = obj(client, "walker")
            && walker.get("visible").booleanize()
            && me.is_some_and(|me| me.get("on_foot").booleanize())
            && let Ok(node) = walker.clone().try_cast::<Node3D>()
        {
            report = varray![node.get_global_position(), facing(&mut walker)];
        }
        bridge.set("walk_report", &report.to_variant());
        for i in 0..ticks {
            if crate::net_clock_frame::synced(&clock) {
                let tick = crate::net_clock_frame::input_tick(&clock) - (ticks - 1 - i);
                super::net::client_tick(&mut bridge, tick, command.clone());
            }
        }
    }
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn client_input(mut client: Obj, delta: f64) {
        physics(&mut client, delta);
    }
    /// What the keys, the wheel and the touch pad ask of the walker now; the wheel's jump is used up by it.
    #[func]
    fn sample_walk(mut client: Obj) -> Option<Obj> {
        intent(&mut client, false)
    }
    #[func]
    fn driver_speed(mut client: Obj, me: Option<Obj>) -> f64 {
        let _entered = crate::stock::entered(&client, "_speed_of");
        me.map_or(0., |me| speed(&mut client, &me))
    }
}
