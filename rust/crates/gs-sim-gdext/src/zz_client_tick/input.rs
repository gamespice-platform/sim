//! Local gameplay input and weapon selection.
use super::{Obj, covered, flag, int, obj, said};
use crate::{held_slot, zz_asks::is_spectating};
use godot::classes::{
    Input, InputEvent, InputEventKey, InputEventMouseButton, InputEventMouseMotion,
    InputEventScreenTouch, InputMap, Node, input::MouseMode,
};
use godot::global::MouseButton;
use godot::prelude::*;

fn pointer(c: &Obj) -> bool {
    flag(c, "pointer_forced")
        || obj(c, "_touch").is_some()
        || Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
}

fn arsenal(c: &Obj) -> Option<Obj> {
    obj(&obj(c, "weapons")?, "arsenal")
}

fn clear(c: &Obj) {
    if let Some(mut items) = obj(c, "_items") {
        items.set("held", &StringName::default().to_variant());
    }
}

pub(super) fn step_slot(c: &mut Obj, step: i64, touch: bool) -> bool {
    if touch {
        clear(c)
    }
    let Some(a) = arsenal(c) else { return false };
    let slots = held_slot::slots(&a);
    if slots.len() < 2 {
        return false;
    }
    let mut current = int(c, "_slot");
    if current == 0 {
        current = held_slot::current_slot(&a).to()
    }
    let next = slots.iter().position(|&n| n == current).map_or(0, |at| {
        (at as i64 + step).rem_euclid(slots.len() as i64) as usize
    });
    clear(c);
    c.set("_slot", &slots[next].to_variant());
    true
}

fn wheel(c: &mut Obj, event: &Gd<InputEvent>) -> bool {
    if !pointer(c) {
        return false;
    }
    let map = InputMap::singleton();
    for (name, step) in [("gs_menu_weapon_next", 1), ("gs_menu_weapon_previous", -1)] {
        let action = StringName::from(name);
        if map.has_action(&action) && event.is_action_pressed(&action) {
            step_slot(c, step, false);
            return true;
        }
    }
    false
}

fn moved_key(c: &mut Obj, a: &Obj, moved: &VarDictionary, key: i64, holding: bool) {
    let mut choices = Vec::new();
    crate::gs_weapon::carry::visit(a, |slot, w| {
        let Some(def) = obj(&w, "def") else { return };
        let id = def.get("id").to::<StringName>();
        let default = match slot {
            4 => 3,
            5 => 4,
            n => n,
        };
        if moved.get(&id).map_or(default, |v| v.to::<i64>()) == key {
            choices.push((slot, id.to_string(), id));
        }
    });
    if choices.is_empty() {
        return;
    }
    choices.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let current = held_slot::current_def(a)
        .try_to::<Obj>()
        .ok()
        .map(|d| d.get("id").to::<StringName>());
    let next = choices
        .iter()
        .position(|(_, _, id)| Some(id) == current.as_ref())
        .map_or(0, |at| (at + 1) % choices.len());
    let id = &choices[next].2;
    if !id.to_string().is_empty() && (holding || Some(id) != current.as_ref()) {
        c.emit_signal("weapon_wanted", &[id.to_variant()]);
    }
    clear(c);
}

fn select(c: &mut Obj, key: i64) {
    let Some(mut items) = obj(c, "_items") else {
        return;
    };
    let mut a = arsenal(c);
    if let Some(a) = a.as_mut() {
        if let Ok(hands) = c
            .get("_hands")
            .try_to::<Gd<crate::zz_hands::GSSimZzHands>>()
        {
            if hands.bind().cooking(a) {
                return;
            }
        }
    }
    if key >= 5 {
        let assigned = items
            .get("assigned")
            .try_to::<AnyDictionary>()
            .unwrap_or_else(|_| crate::any_dict::no_dict());
        if let Some(id) = assigned.get(key).filter(|v| !v.stringify().is_empty()) {
            let field = if id.stringify() == "medkit" {
                "medkits"
            } else {
                "pills"
            };
            if obj(c, "player").is_some_and(|p| int(&p, field) > 0) {
                items.set("held", &id);
                c.set("_firing", &false.to_variant());
            }
        }
        return;
    }
    let holding = !items.get("held").stringify().is_empty();
    let wanted = int(c, "_slot");
    let mut to = if key == 4 { 5 } else { key };
    if let Some(mut a) = a {
        let moved = crate::any_dict::element(&items.get("moved"));
        if !moved.is_empty() {
            moved_key(c, &a, &moved, key, holding);
            return;
        }
        if key == 3 {
            let from = if wanted != 0 {
                wanted
            } else {
                held_slot::current_slot(&a).to()
            };
            let primary = held_slot::has_slot(&a, 3);
            let heavy = held_slot::has_slot(&a, 4);
            if (from == 3 && heavy) || (from != 3 && !primary && (from == 4 || heavy)) {
                to = 4
            }
        }
        if wanted == to && !holding {
            let mut count = 0;
            crate::gs_weapon::carry::visit(&a, |number, _| {
                if number == to {
                    count += 1
                }
            });
            if count > 1 {
                c.set("_cycle_ticks", &3i64.to_variant());
                let round = obj(c, "game").map_or(0, |g| int(&g, "round_number"));
                let tick = round * super::ROUND_TICKS
                    + super::Engine::singleton().get_physics_frames() as i64;
                crate::zz_hands::cycle(&mut a, tick);
            }
        }
    }
    clear(c);
    c.set("_slot", &to.to_variant());
}

fn fire_mode(c: &mut Obj) {
    c.set("_fire_mode_ticks", &3i64.to_variant());
    let Some(a) = arsenal(c) else { return };
    if !flag(c, "_offline") {
        crate::gs_weapon::turn::GSSimArsenalTurn::cycle_fire_mode(a.clone());
    }
    if let Some(mut audio) = obj(c, "audio") {
        if let Ok(def) = held_slot::current_def(&a).try_to::<Obj>() {
            if crate::gs_weapon::carry::modes_count(&a, &def) > 1 {
                if crate::zz_own::says_again(&audio, &["click"]) {
                    audio.call("click", &[]);
                } else {
                    crate::zz_frame::notices::play(c, "ui_click");
                }
            }
        }
    }
}

fn aim(c: &mut Obj, pressed: bool) {
    c.set("_aiming", &pressed.to_variant());
    if let Ok(slide) = c
        .get("_slide_view")
        .try_to::<Gd<crate::zz_frame::slide::GSSimZzSlideView>>()
    {
        slide.bind().aim_changed(c.get("view_model").try_to().ok());
    }
}

fn trader(c: &mut Obj) -> bool {
    let Ok(frame) = c
        .get("_frame")
        .try_to::<Gd<crate::zz_frame::GSSimZzFrame>>()
    else {
        return false;
    };
    let node = c.clone().cast::<Node>();
    let open = frame.bind().near_trader(node.clone(), true);
    if !open && !frame.bind().near_trader(node, false) {
        return false;
    }
    if !crate::zz_frame::prompt::prompt(c).is_empty() {
        return false;
    }
    if open {
        crate::zz_frame::prompt::shop::open(c);
        return true;
    }
    let shop = c
        .get("shop_state")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    if let Some(message) = shop
        .get("closed_message")
        .filter(|v| !v.stringify().is_empty())
    {
        if let Some(mut game) = obj(c, "game") {
            game.emit_signal("notice", &[message.stringify().to_variant()]);
        }
    }
    false
}

fn key(c: &mut Obj, event: &Gd<InputEvent>) -> bool {
    let pressed = event.is_pressed();
    let action = |name: &str| event.is_action(&StringName::from(name));
    let down = |name: &str| event.is_action_pressed(&StringName::from(name));
    if action("zz_use") {
        if pressed && trader(c) {
            return true;
        }
        c.set("_using", &pressed.to_variant());
        return true;
    }
    for (binding, field) in [
        ("zz_heal", "_healing"),
        ("zz_pills", "_pills"),
        ("zz_fire", "_firing"),
        ("zz_box", "_box_key"),
        ("zz_reload", "_reloading"),
    ] {
        if action(binding) {
            c.set(field, &pressed.to_variant());
            return true;
        }
    }
    if action("zz_aim") {
        aim(c, pressed);
        return true;
    }
    if action("zz_drop_weapon") {
        c.set("_drop_down", &pressed.to_variant())
    }
    if !pressed {
        return false;
    }
    if down("gs_menu_weapon_attach") {
        if !is_spectating(c) {
            #[cfg(all(
                feature = "present",
                feature = "survivors",
                feature = "weapon",
                feature = "zombie"
            ))]
            crate::zz_client_fx::menus::inventory::fits::open(c);
            #[cfg(not(all(
                feature = "present",
                feature = "survivors",
                feature = "weapon",
                feature = "zombie"
            )))]
            c.call("open_fitting", &[]);
        }
    } else if down("zz_view") {
        if is_spectating(c) {
            crate::zz_frame::camera::spectate_step(c, 0);
        } else {
            crate::zz_frame::camera::toggle(c);
        }
    } else if down("zz_flashlight") {
        if let Some(mut flash) = obj(c, "flash") {
            crate::flashlight::nodes::toggle(&mut flash);
        }
    } else if down("zz_drop_weapon") {
        c.set("_drop_ticks", &3i64.to_variant());
        c.set("_slot", &0i64.to_variant());
    } else {
        if down("zz_give_pills") {
            c.set("_give_pills_ticks", &3i64.to_variant())
        }
        if down("zz_give_medkit") {
            c.set("_give_kit_ticks", &3i64.to_variant())
        }
        if down("zz_fire_mode") {
            fire_mode(c)
        } else if down("zz_shove") {
            c.set("_shoving", &true.to_variant());
            if let Some(mut timer) = c
                .clone()
                .cast::<Node>()
                .get_tree_or_null()
                .map(|mut tree| tree.create_timer(0.1))
            {
                timer.connect("timeout", &c.callable("_release_shove"));
            }
        } else {
            for n in 1..=9 {
                if down(&format!("zz_slot_{n}")) {
                    select(c, n);
                    return true;
                }
            }
            return wheel(c, event);
        }
    }
    true
}

fn handled(c: &Obj) {
    if let Some(mut viewport) = c.clone().cast::<Node>().get_viewport() {
        viewport.set_input_as_handled()
    }
}

pub(super) fn unhandled(c: &mut Obj, event: Gd<InputEvent>) {
    let cancel = event.is_action_pressed("ui_cancel");
    let shop = obj(c, "_shop_menu").is_some_and(|menu| flag(&menu, "visible"));
    if cancel && shop {
        crate::zz_frame::prompt::shop::close(c);
        handled(c);
        return;
    }
    if cancel && obj(c, "_bestiary_menu").is_some_and(|menu| flag(&menu, "visible")) {
        crate::zz_frame::prompt::shop::bestiary(c, false);
        handled(c);
        return;
    }
    if obj(c, "_inventory").is_some_and(|menu| flag(&menu, "visible")) {
        return;
    }
    if cancel {
        if let Some(mut settings) = obj(c, "settings") {
            crate::menu::overlays::settings(&mut settings);
        }
        return;
    }
    if covered(c) {
        return;
    }
    if shop {
        if event.is_action_pressed("zz_use") {
            crate::zz_frame::prompt::shop::close(c);
            handled(c);
        }
        return;
    }
    if event.clone().try_cast::<InputEventKey>().is_ok() && !event.is_echo() && key(c, &event) {
        handled(c);
        return;
    }
    let watching = is_spectating(c);
    let button = event.clone().try_cast::<InputEventMouseButton>().ok();
    if watching
        && event.get_device() != -1
        && event.is_pressed()
        && (event.clone().try_cast::<InputEventScreenTouch>().is_ok()
            || button
                .as_ref()
                .is_some_and(|b| b.get_button_index() == MouseButton::LEFT))
    {
        c.set("_firing", &false.to_variant());
        c.set("_shoving", &false.to_variant());
        crate::zz_frame::camera::spectate_step(c, 1);
        return;
    }
    if obj(c, "_touch").is_some_and(|mut touch| super::touch::takes(&mut touch, &event)) {
        return;
    }
    if let Some(button) = button {
        if watching {
            c.set("_firing", &false.to_variant());
            c.set("_shoving", &false.to_variant());
            if button.is_pressed() && button.get_button_index() == MouseButton::RIGHT {
                crate::zz_frame::camera::spectate_step(c, -1);
            }
        } else if event.is_action("zz_fire") {
            c.set("_firing", &event.is_pressed().to_variant());
        } else if event.is_action("zz_aim") {
            aim(c, event.is_pressed());
        } else if event.is_pressed() {
            wheel(c, &event);
        }
    } else if event.clone().try_cast::<InputEventMouseMotion>().is_ok() && pointer(c) {
        let Some(player) = obj(c, "player") else {
            return;
        };
        let sampler = flag(c, "_offline")
            .then(|| obj(&player, "sampler"))
            .flatten()
            .or_else(|| obj(c, "_sampler"));
        if let Some(sampler) = sampler {
            crate::player_controller::sampler::mouse_motion(sampler, event)
        }
    }
}
