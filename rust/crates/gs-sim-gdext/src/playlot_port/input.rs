//! Input order matters: text entry, voice, recapture, selector, touch, look, then actions.
use super::{child, client, flag};
use crate::stock::Stock;
use godot::classes::{
    InputEvent, InputEventJoypadMotion, InputEventKey, InputEventMouseButton,
    InputEventMouseMotion, Node,
};
use godot::global::{JoyAxis, Key, MouseButton};
use godot::prelude::*;

type Obj = Gd<Object>;
type Event = Gd<InputEvent>;

fn consume(client: &Obj) {
    if let Ok(node) = client.clone().try_cast::<Node>()
        && let Some(mut viewport) = node.get_viewport()
    {
        viewport.set_input_as_handled();
    }
}

fn call(client: &mut Obj, method: &str) {
    client.call(method, &[]);
}

pub(super) fn busy(client: &Obj) -> bool {
    child(client, "presentation").is_some_and(|p| {
        [
            ("console", "is_open"),
            ("console_panel", "has_keyboard_focus"),
            ("chat_window", "is_open"),
        ]
        .iter()
        .any(|&(key, method)| {
            child(&p, key).is_some_and(|mut field| field.call(method, &[]).booleanize())
        })
    })
}

fn touch_owns(client: &Obj, event: &Event) -> bool {
    let Some(mut controls) = child(client, "_touch").and_then(|t| child(&t, "controls")) else {
        return false;
    };
    flag(&controls, "touch")
        && (controls.call("takes", &[event.to_variant()]).booleanize()
            || (event.is_class("InputEventMouse") && event.get_device() == -1))
}

fn sampler(client: &Obj) -> Option<Obj> {
    if !client.get("link").is_nil() {
        child(client, "_sampler")
    } else {
        child(&child(client, "player")?, "sampler")
    }
}

fn motion(client: &Obj, player: &Obj, event: Event, relative: Vector2) {
    if !client::driving(client) {
        return;
    }
    if flag(client, "_rotating") && flag(client, "_holding") {
        if let Some(mut gun) = child(player, "phys_gun")
            && child(&gun, "held").is_some()
        {
            let yaw = Basis::from_axis_angle(Vector3::UP, (-relative.x * 0.4).to_radians());
            let pitch = Basis::from_axis_angle(Vector3::RIGHT, (-relative.y * 0.4).to_radians());
            let rotation: Basis = gun.get("hold_rotation").to();
            gun.set("hold_rotation", &(yaw * pitch * rotation).to_variant());
        }
        return;
    }
    if let Some(sampler) = sampler(client) {
        crate::player_controller::sampler::mouse_motion(sampler, event);
    }
}

fn touch(client: &Obj, event: Event) {
    static TOUCH: Stock = Stock::new("gs_fps_touch_sampler.gd", &["handle_event"]);
    let Some(mut sampler) = sampler(client) else {
        return;
    };
    if TOUCH.extends(&sampler) {
        if let Ok(node) = client.clone().try_cast::<Node>()
            && let Some(viewport) = node.get_viewport()
        {
            sampler.call(
                "set_screen_width",
                &[viewport.get_visible_rect().size.x.to_variant()],
            );
        }
        if TOUCH.own(&sampler) == 0 {
            let stick = flag(&sampler, "shift_can_stick");
            crate::player_controller::sampler::GSSimSampler::new_gd()
                .bind()
                .handle_touch_event(sampler, Some(event), stick);
            return;
        }
    }
    sampler.call("handle_event", &[event.to_variant()]);
}

fn push(player: &Obj, step: f64) {
    let Some(mut gun) = child(player, "phys_gun") else {
        return;
    };
    if child(&gun, "held").is_none() {
        return;
    }
    let limits = child(&gun, "spawner").and_then(|s| child(&s, "limits"));
    let (min, max) = limits.map_or((1.5, 25.0), |l| {
        (
            l.get("hold_distance_min").to(),
            l.get("hold_distance_max").to(),
        )
    });
    let distance =
        gun.get("hold_distance").to::<f64>() + step * gun.get("push_speed").to::<f64>() * 0.1;
    gun.set("hold_distance", &distance.max(min).min(max).to_variant());
}

fn button(client: &mut Obj, player: &Obj, event: &Event, button: MouseButton) {
    let pressed = event.is_pressed();
    match button {
        MouseButton::LEFT => call(
            client,
            if pressed {
                "_primary_down"
            } else {
                "_primary_up"
            },
        ),
        MouseButton::RIGHT => call(
            client,
            if pressed {
                "_secondary_down"
            } else {
                "_secondary_up"
            },
        ),
        MouseButton::WHEEL_UP | MouseButton::WHEEL_DOWN => {
            if flag(client, "_holding") {
                push(
                    player,
                    if button == MouseButton::WHEEL_UP {
                        1.0
                    } else {
                        -1.0
                    },
                );
            } else if pressed {
                client.call("_wheel_cycle", &[event.to_variant()]);
            }
        }
        _ => {}
    }
}

fn number(code: Key) -> Option<i64> {
    let code = code.ord();
    // Godot's physical key codes for the top row and the numeric keypad.
    for start in [i32::from(b'0'), 4_194_438] {
        if (start..=start + 9).contains(&code) {
            return Some(((code - start + 9) % 10) as i64);
        }
    }
    None
}

pub(super) fn multi(client: &mut Obj, event: &Event) -> bool {
    if let Ok(key) = event.clone().try_cast::<InputEventKey>() {
        if event.is_action("pg_reload") {
            if !event.is_echo() {
                call(
                    client,
                    if event.is_pressed() {
                        "_multi_press"
                    } else {
                        "_multi_release"
                    },
                );
            }
            return true;
        }
        if !flag(client, "_multi_held") {
            return false;
        }
        let Some(index) = number(key.get_physical_keycode()) else {
            return false;
        };
        if event.is_pressed() && !event.is_echo() {
            client.call("_multi_pick", &[index.to_variant()]);
        }
        return true;
    }
    if !flag(client, "_multi_held") {
        return false;
    }
    let open = flag(client, "_multi_open");
    let mut move_rows = 0.0;
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
        if open {
            move_rows = motion.get_relative().y as f64 / 24.0;
        }
    } else if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>() {
        if open && button.is_pressed() {
            match button.get_button_index() {
                MouseButton::LEFT => {
                    let index = client.call("_multi_hover", &[]);
                    client.call("_multi_commit", &[index]);
                }
                MouseButton::WHEEL_UP => move_rows = -1.0,
                MouseButton::WHEEL_DOWN => move_rows = 1.0,
                _ => {}
            }
        }
    } else if let Ok(stick) = event.clone().try_cast::<InputEventJoypadMotion>()
        && open
        && stick.get_axis() == JoyAxis::RIGHT_Y
    {
        let value = stick.get_axis_value();
        if value.abs() < 0.6 {
            client.set("_multi_stick_armed", &true.to_variant());
        } else if flag(client, "_multi_stick_armed") {
            client.set("_multi_stick_armed", &false.to_variant());
            move_rows = value.signum() as f64;
        }
    } else {
        return false;
    }
    if move_rows != 0.0 {
        client.call("_multi_move", &[move_rows.to_variant()]);
    }
    true
}

pub(super) fn unhandled(client: &mut Obj, event: Event) {
    if super::drive::is_covered(client) || busy(client) {
        return;
    }
    let key = event.clone().try_cast::<InputEventKey>().ok();
    let mouse = event.clone().try_cast::<InputEventMouseButton>().ok();
    let pressed = event.is_pressed();
    if key.is_some()
        && !event.is_echo()
        && event.is_action("gs_voice_talk")
        && let Some(mut voice) = child(client, "voice")
    {
        voice.call("set_talking", &[pressed.to_variant()]);
        consume(client);
        return;
    }
    let menu = client::menu(client);
    if mouse.is_some() && pressed && !menu && !flag(client, "_was_driving") {
        return;
    }
    let Some(player) = child(client, "player") else {
        return;
    };
    if !menu && multi(client, &event) {
        consume(client);
        return;
    }
    if event.is_class("InputEventScreenTouch") || event.is_class("InputEventScreenDrag") {
        if !menu && !touch_owns(client, &event) {
            touch(client, event);
        }
        return;
    }
    if event.is_class("InputEventMouse") && touch_owns(client, &event) {
        return;
    }
    if let Ok(motion_event) = event.clone().try_cast::<InputEventMouseMotion>() {
        if !menu {
            motion(client, &player, event, motion_event.get_relative());
        }
        return;
    }
    if menu
        && (key.is_none()
            || !client
                .call("_is_menu_key", &[event.to_variant()])
                .booleanize())
    {
        return;
    }
    if event.is_class("InputEventJoypadButton") {
        client.call("_wheel_cycle", &[event.to_variant()]);
        return;
    }
    if key.is_some()
        && client
            .call("_on_toggle_key", &[event.to_variant()])
            .booleanize()
    {
        return;
    }
    if child(&player, "zee_rig").is_some() && (key.is_some() || mouse.is_some()) {
        if event.is_action("pg_aim") {
            client.set("_aiming", &pressed.to_variant());
            return;
        }
        if event.is_action("pg_bash") {
            call(
                client,
                if pressed {
                    "_secondary_down"
                } else {
                    "_secondary_up"
                },
            );
            return;
        }
        if key.is_some() && pressed && !event.is_echo() && event.is_action("pg_drop_weapon") {
            if let Some(bridge) = child(client, "bridge") {
                crate::gs_net::playlot::drop_weapon(&bridge);
            }
            return;
        }
    }
    if let Some(mouse) = mouse {
        button(client, &player, &event, mouse.get_button_index());
        return;
    }
    if let Some(key) = key
        && pressed
        && !event.is_echo()
    {
        client.call("_on_press_key", &[key.to_variant()]);
        if key.get_physical_keycode() == Key::ESCAPE
            && !client::menu(client)
            && let Some(mut menu) = child(client, "game_menu")
        {
            call(&mut menu, "open");
        }
    }
}
