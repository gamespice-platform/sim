//! A captured click and an editor wheel must never become a shot or a jump. The release of
//! a held weapon always reaches the server, even when a menu opened since the press.
use super::client::{covered, sampler};
use crate::game_frame::{num, obj};
use crate::net_glue::flag;
use godot::classes::{
    Input, InputEvent, InputEventKey, InputEventMouseButton, InputEventMouseMotion, Node,
    input::MouseMode,
};
use godot::global::{Key, MouseButton};
use godot::prelude::*;
type Obj = Gd<Object>;

fn consumed(client: &Obj) {
    if let Ok(node) = client.clone().try_cast::<Node>()
        && let Some(mut viewport) = node.get_viewport()
    {
        viewport.set_input_as_handled();
    }
}

fn clear_prompt(client: &mut Obj) {
    client.set("_awaiting_click", &false.to_variant());
    if let Some(mut hud) = obj(client, "hud") {
        hud.call("notice", &[GString::new().to_variant()]);
    }
}

/// A touch the overlay forwards, or the mouse Godot emulates from it, which would turn the view a second time.
fn touched(touch: &Obj, event: &Gd<InputEvent>) -> bool {
    const EMULATED: i32 = -1;
    obj(touch, "controls").is_some_and(|mut controls| {
        flag(&controls, "touch")
            && (crate::gs_mobile::controls::takes(&mut controls, event)
                || (event.is_class("InputEventMouse") && event.get_device() == EMULATED))
    })
}

fn busy(client: &Obj) -> bool {
    if obj(client, "menu").is_some_and(crate::input_gates::screens) {
        return true;
    }
    obj(client, "presentation").is_some_and(|p| crate::input_gates::busy(&p))
}

fn roaming(client: &mut Obj, relative: Vector2) {
    let tuning = sampler(client).and_then(|s| obj(&s, "tunables"));
    let degrees = tuning
        .as_ref()
        .map_or(0.12, |t| num(t, "mouse_sensitivity"));
    let invert = if tuning.as_ref().is_some_and(|t| flag(t, "invert_look_y")) {
        -1.0
    } else {
        1.0
    };
    let turn = client.get("_roam_look").to::<Vector2>()
        + Vector2::new(-relative.x, -relative.y * invert) * degrees.to_radians() as f32;
    client.set("_roam_look", &turn.to_variant());
}

pub(super) fn event(client: &mut Obj, event: Gd<InputEvent>) {
    if event.is_action_released("airdrift_drop_weapon")
        && let Some(bridge) = obj(client, "bridge")
    {
        crate::gs_net::airdrift::requests::index(&bridge, 11, 0);
        return;
    }
    if covered(client) || busy(client) {
        return;
    }
    let pressed = event.is_pressed();
    if obj(client, "touch").is_some_and(|touch| touched(&touch, &event))
    {
        if flag(client, "_awaiting_click") && pressed && event.is_class("InputEventScreenTouch") {
            clear_prompt(client);
        }
        return;
    }
    let button = event.clone().try_cast::<InputEventMouseButton>().ok();
    if button.is_some()
        && pressed
        && Input::singleton().get_mouse_mode() != MouseMode::CAPTURED
        && client.call("click_may_capture", &[]).booleanize()
    {
        Input::singleton().set_mouse_mode(MouseMode::CAPTURED);
        clear_prompt(client);
        return;
    }
    let editor = obj(client, "zone_editor");
    if pressed
        && !event.is_echo()
        && event
            .clone()
            .try_cast::<InputEventKey>()
            .is_ok_and(|key| key.get_physical_keycode() == Key::ESCAPE)
        && let Some(mut editor) = editor.clone().filter(|e| flag(e, "is_open"))
    {
        if !editor
            .call("handle_input", &[event.to_variant()])
            .booleanize()
        {
            editor.call("close", &[]);
        }
        return;
    }
    if obj(client, "player").is_none() {
        return;
    }
    if editor.is_some_and(|mut e| e.call("handle_input", &[event.to_variant()]).booleanize()) {
        consumed(client);
        return;
    }
    if let Some(button) = button.as_ref().filter(|_| pressed)
        && (flag(client, "roaming") || !client.get("spectating").to::<StringName>().is_empty())
    {
        let index = button.get_button_index();
        if index == MouseButton::LEFT || index == MouseButton::RIGHT {
            client.call(
                "cycle_spectate",
                &[(index == MouseButton::RIGHT).to_variant()],
            );
            consumed(client);
            return;
        }
    }
    let override_mode = client.get("mouse_capture_override");
    let drives = if override_mode.is_nil() {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    } else {
        override_mode.booleanize()
    };
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
        if drives {
            if flag(client, "roaming") {
                roaming(client, motion.get_relative());
            } else if let Some(sampler) = sampler(client) {
                crate::player_controller::sampler::mouse_motion(sampler, event);
            }
        }
        return;
    }
    if event.is_action("gs_voice_talk") && !event.is_echo() {
        if let Some(mut extras) = obj(client, "extras") {
            extras.call("set_talking", &[pressed.to_variant()]);
        }
        return;
    }
    if drives
        && button.is_some()
        && let Some(sampler) = sampler(client)
    {
        crate::player_controller::sampler::mouse_motion(sampler, event.clone());
    }
    if pressed && !event.is_echo() {
        if event.is_action_pressed("airdrift_drop_weapon")
            && let Some(bridge) = obj(client, "bridge")
        {
            crate::gs_net::airdrift::requests::index(&bridge, 11, 1);
        } else {
            client.call("_press_action", &[event.to_variant()]);
        }
    }
}
