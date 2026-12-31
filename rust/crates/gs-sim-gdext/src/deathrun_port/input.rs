//! Input edges for the Deathrun client. Touch goes to the sampler before GUI handling,
//! while a spectator's tap or click steps exactly once, ignoring the emulated mouse press.
use super::draw::GSSimDeathrunDraw;
use super::{Obj, client};
use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{
    Input, InputEvent, InputEventJoypadButton, InputEventMouseButton, InputEventMouseMotion,
    InputMap, input::MouseMode,
};
use godot::global::{JoyButton, MouseButton};
use godot::prelude::*;
type Event = Gd<InputEvent>;

fn sampler(host: &Obj) -> Option<Obj> {
    if flag(host, "_offline") {
        obj(&obj(host, "player")?, "sampler")
    } else {
        obj(host, "_sampler")
    }
}

pub(super) fn touch(host: &Obj, event: Event) {
    if !event.is_class("InputEventScreenTouch") && !event.is_class("InputEventScreenDrag") {
        return;
    }
    if client::covered(host)
        || obj(host, "_touch")
            .is_some_and(|mut t| t.call("takes", &[event.to_variant()]).booleanize())
    {
        return;
    }
    if let Some(sampler) = sampler(host) {
        let stick = flag(&sampler, "shift_can_stick");
        crate::player_controller::sampler::GSSimSampler::new_gd()
            .bind()
            .handle_touch_event(sampler, Some(event), stick);
    }
}

pub(super) fn wheel(host: &mut Obj, event: &Event, watching: bool) -> bool {
    let map = InputMap::singleton();
    let mut step = 0;
    for (name, direction) in [
        ("gs_menu_weapon_next", 1_i64),
        ("gs_menu_weapon_previous", -1),
    ] {
        if map.has_action(name) && event.is_action_pressed(name) {
            step = direction;
            break;
        }
    }
    if step == 0
        && event.is_pressed()
        && let Ok(button) = event.clone().try_cast::<InputEventJoypadButton>()
    {
        step = match button.get_button_index() {
            JoyButton::RIGHT_SHOULDER => 1,
            JoyButton::LEFT_SHOULDER => -1,
            _ => 0,
        };
    }
    if step == 0 || watching || Input::singleton().get_mouse_mode() != MouseMode::CAPTURED {
        return false;
    }
    if let Some(arsenal) = obj(host, "weapons").and_then(|rig| obj(&rig, "arsenal")) {
        let slots = crate::held_slot::slots(&arsenal);
        if slots.len() > 1 {
            let mut current = whole(host, "_slot");
            if current == 0 {
                current = crate::held_slot::current_slot(&arsenal).to();
            }
            let next = slots
                .iter()
                .position(|&slot| slot == current)
                .map_or(0, |i| {
                    (i as i64 + step).rem_euclid(slots.len() as i64) as usize
                });
            host.set("_slot", &slots[next].to_variant());
        }
    }
    true
}

fn key(host: &mut Obj, event: &Event, watching: bool) -> bool {
    if event.is_action_pressed("dr_roam") && watching {
        host.call("toggle_roam", &[]);
        return true;
    }
    if event.is_action_pressed("dr_flashlight")
        && !watching
        && obj(host, "player").is_some_and(|player| super::Names::new().plays(&player))
    {
        if let Some(mut flash) = obj(host, "flash") {
            flash.call("toggle", &[]);
        }
        return true;
    }
    if event.is_action_pressed("dr_view") {
        if watching {
            host.call("spectate_step", &[0_i64.to_variant()]);
        } else {
            host.call("toggle_view", &[]);
        }
        return true;
    }
    if event.is_action_pressed("dr_drop_weapon")
        && obj(host, "player").is_some_and(|p| flag(&p, "at_end"))
    {
        host.call("ask_drop_weapon", &[]);
        return true;
    }
    for (slot, name) in [
        "dr_slot_1",
        "dr_slot_2",
        "dr_slot_3",
        "dr_slot_4",
        "dr_slot_5",
    ]
    .iter()
    .enumerate()
    {
        if event.is_action_pressed(*name) {
            host.set("_slot", &((slot + 1) as i64).to_variant());
            return true;
        }
    }
    for (name, field) in [
        ("dr_reload", "_reloading"),
        ("dr_aim", "_aiming"),
        ("dr_use", "_use"),
    ] {
        if event.is_action(name) {
            host.set(field, &event.is_pressed().to_variant());
            return true;
        }
    }
    false
}

pub(super) fn unhandled(host: &mut Obj, event: Event) {
    if event.is_action_pressed("ui_cancel") {
        if let Some(mut settings) = obj(host, "settings") {
            settings.call("open", &[]);
        }
        return;
    }
    if client::covered(host) {
        return;
    }
    let mode = client::watching(host).0;
    let watching = mode != 0;
    if wheel(host, &event, watching)
        || (event.is_class("InputEventKey") && key(host, &event, watching))
    {
        return;
    }
    let button = event.clone().try_cast::<InputEventMouseButton>().ok();
    let pressed = event.is_pressed();
    if watching
        && pressed
        && event.get_device() != -1
        && (event.is_class("InputEventScreenTouch")
            || button
                .as_ref()
                .is_some_and(|b| b.get_button_index() == MouseButton::LEFT))
    {
        host.set("_firing", &false.to_variant());
        host.call("spectate_step", &[1_i64.to_variant()]);
        return;
    }
    if let Some(button) = button {
        let index = button.get_button_index();
        if watching {
            host.set("_firing", &false.to_variant());
            host.set("_alt", &false.to_variant());
            if pressed && index == MouseButton::RIGHT {
                host.call("spectate_step", &[(-1_i64).to_variant()]);
            }
            return;
        }
        if index == MouseButton::LEFT {
            host.set("_firing", &pressed.to_variant());
        } else if event.is_action("dr_aim") {
            host.set("_aiming", &pressed.to_variant());
        } else if index == MouseButton::RIGHT {
            host.set("_alt", &pressed.to_variant());
        }
    }
    if obj(host, "player").is_none() || Input::singleton().get_mouse_mode() != MouseMode::CAPTURED {
        return;
    }
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
        if mode == 6 {
            let turn = host.get("_roam_look").to::<Vector2>() + motion.get_relative();
            host.set("_roam_look", &turn.to_variant());
        } else if let Some(sampler) = sampler(host) {
            crate::player_controller::sampler::mouse_motion(sampler, event);
        }
    }
}

/// Follows the live sampler and pauses the phone's controls while the cover, a spectated view or a menu has the
/// screen, once a frame.
pub(super) fn sync(host: &Obj, touch: &mut Obj) {
    static PLATFORM: Stock = Stock::new("gs_game_client.gd", &["is_input_blocked"]);
    let busy = client::covered(host)
        || client::watching(host).0 != 0
        || obj(host, "platform").is_some_and(|mut platform| {
            if !PLATFORM.extends(&platform) || PLATFORM.own(&platform) != 0 {
                return platform.call("is_input_blocked", &[]).booleanize();
            }
            obj(&platform, "_frame").is_some()
                && crate::game_frame::GSSimGameFrame::blocks(&mut platform)
        });
    follow(touch, sampler(host), busy);
}

fn follow(touch: &mut Obj, sampler: Option<Obj>, busy: bool) {
    let Some(mut controls) = obj(touch, "controls") else {
        return;
    };
    if let Some(sampler) = sampler
        && obj(&controls, "sampler").as_ref() != Some(&sampler)
    {
        controls.call("setup", &[sampler.to_variant(), touch.get("_layout")]);
    }
    if flag(&controls, "paused") != busy {
        controls.set("paused", &busy.to_variant());
    }
    // A use key held into a menu is let go with it.
    if busy && flag(touch, "_use_down") {
        touch.call("_pressed", vslice![StringName::from("use"), false]);
    }
}

#[godot_api(secondary)]
impl GSSimDeathrunDraw {
    /// One frame of `DrTouch`, for a caller with no client around it.
    #[func]
    fn follow_touch(mut touch: Obj, sampler: Option<Obj>, busy: bool) {
        follow(&mut touch, sampler, busy);
    }
}
