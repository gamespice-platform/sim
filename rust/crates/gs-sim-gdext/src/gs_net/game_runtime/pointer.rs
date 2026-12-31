//! Pointer capture, menu release and browser gesture handling.
use super::{
    BUSY, CLIENT, GSSimGameClientNode, GSSimGameFrame, MENU_OPEN, Obj, SHOWN, TYPING, asked, flag,
    shown, told,
};
use crate::stock::Stock;
use godot::classes::{
    Input, InputEvent, InputEventKey, InputEventMouseButton, Node, Os, input::MouseMode,
};
use godot::global::Key;
use godot::prelude::*;
static SEAMS: Stock = Stock::new(
    "gs_game_client_seams.gd",
    &["_pointer_captured", "_free_pointer"],
);
static POINTER: Stock = Stock::new(
    "gs_game_client.gd",
    &["_release_pointer_on_escape", "_pointer_wanted"],
);
static HOLDS: Stock = Stock::new(
    "gs_game_client.gd",
    &["hold_pointer", "release_pointer", "_refresh_blocked"],
);
fn change(host: &mut Obj, key: &Variant, on: bool) {
    let mut holds = host.get("_pointer_holds").to::<VarDictionary>();
    if on {
        holds.set(key, true);
        if active(host) {
            if SEAMS.own(host) & 2 != 0 {
                host.call("_free_pointer", &[]);
            } else {
                Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            }
        }
    } else if holds.remove(key).is_none() {
        return;
    }
    if HOLDS.own(host) & 4 != 0 {
        host.call("_refresh_blocked", &[]);
    } else {
        GSSimGameFrame::refresh_blocked(host);
    }
    if !on
        && active(host)
        && !Os::singleton().has_feature("web")
        && !blocked(host)
        && requested(host)
    {
        Input::singleton().set_mouse_mode(MouseMode::CAPTURED);
    }
}

pub(crate) fn hold(host: &mut Obj, key: &str, on: bool) {
    update(host, StringName::from(key).to_variant(), on);
}

fn update(host: &mut Obj, key: Variant, on: bool) {
    let bit = if on { 1 } else { 2 };
    if !HOLDS.extends(host) || HOLDS.own(host) & bit != 0 {
        host.call(
            if on {
                "hold_pointer"
            } else {
                "release_pointer"
            },
            &[key],
        );
    } else {
        change(host, &key, on);
    }
}

fn active(host: &Obj) -> bool {
    flag(host, "capture_pointer") && flag(host, "_set_up") && !flag(host, "gate_only")
}
fn wanted(host: &Obj) -> bool {
    asked(host, "pointer_fn").is_none_or(|value| value.booleanize())
}
fn requested(host: &mut Obj) -> bool {
    if POINTER.own(host) & 2 != 0 {
        told(host, "_pointer_wanted")
    } else {
        wanted(host)
    }
}
fn busy(host: &mut Obj) -> bool {
    if CLIENT.own(host) & BUSY != 0 {
        told(host, "_busy")
    } else {
        GSSimGameFrame::holds(host)
    }
}
fn blocked(host: &mut Obj) -> bool {
    let hooks = CLIENT.own(host);
    let menu = if hooks & MENU_OPEN != 0 {
        told(host, "is_menu_open")
    } else {
        GSSimGameFrame::menu(host)
    };
    if menu {
        return true;
    }
    let typing = if hooks & TYPING != 0 {
        told(host, "_chat_typing")
    } else {
        GSSimGameFrame::types(host)
    };
    typing || busy(host)
}
fn escape(host: &mut Obj, event: Gd<InputEvent>) -> bool {
    if !flag(host, "escape_releases_pointer") || !active(host) {
        return false;
    }
    let Ok(key) = event.try_cast::<InputEventKey>() else {
        return false;
    };
    if !key.is_pressed() || key.is_echo() || key.get_physical_keycode() != Key::ESCAPE {
        return false;
    }
    let hooks = SEAMS.own(host);
    let captured = if hooks & 1 != 0 {
        told(host, "_pointer_captured")
    } else {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    };
    if !captured || blocked(host) {
        return false;
    }
    if hooks & 2 != 0 {
        host.call("_free_pointer", &[]);
    } else {
        Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
    }
    true
}
pub(super) fn input(host: &mut Obj, event: Gd<InputEvent>) -> bool {
    if POINTER.own(host) & 1 != 0 {
        host.call("_release_pointer_on_escape", vslice![event])
            .booleanize()
    } else {
        escape(host, event)
    }
}
pub(super) fn click(host: &mut Obj, event: Gd<InputEvent>) {
    if !active(host) {
        return;
    }
    let Ok(click) = event.try_cast::<InputEventMouseButton>() else {
        return;
    };
    if !click.is_pressed()
        || Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
        || blocked(host)
    {
        return;
    }
    let visible = if CLIENT.own(host) & SHOWN != 0 {
        told(host, "is_shown")
    } else {
        shown(host)
    };
    if visible && requested(host) {
        Input::singleton().set_mouse_mode(MouseMode::CAPTURED);
    }
}
fn menu(host: &mut Obj, open: bool) {
    host.set("_menu_open", &open.to_variant());
    if flag(host, "capture_pointer") {
        if open {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
        } else if !Os::singleton().has_feature("web") && !busy(host) && requested(host) {
            Input::singleton().set_mouse_mode(MouseMode::CAPTURED);
        }
    }
    host.emit_signal("menu_state_changed", vslice![open]);
    GSSimGameFrame::refresh_blocked(host);
}
#[godot_api(secondary)]
impl GSSimGameClientNode {
    #[func]
    fn _pointer_captured(&self) -> bool {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    }
    #[func]
    fn _free_pointer(&self) {
        Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
    }
    #[func(gd_self)]
    fn _pointer_wanted(this: Gd<Self>) -> bool {
        wanted(&this.upcast())
    }
    #[func(gd_self)]
    fn _release_pointer_on_escape(this: Gd<Self>, event: Gd<InputEvent>) -> bool {
        escape(&mut this.upcast(), event)
    }
    #[func(gd_self)]
    fn _on_menu_state(this: Gd<Self>, any_open: bool) {
        menu(&mut this.upcast(), any_open);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimGameClientPointer {}
#[godot_api]
impl GSSimGameClientPointer {
    #[func]
    fn set_hold(c: Gd<Node>, key: Variant, on: bool) {
        change(&mut c.upcast(), &key, on);
    }
    #[func]
    fn modal_mode(on: bool, c: Gd<Node>, node: Gd<Node>) {
        update(&mut c.upcast(), node.to_variant(), on);
    }
    #[func]
    fn escape_frees(c: Gd<Node>, event: Gd<InputEvent>) -> bool {
        escape(&mut c.upcast(), event)
    }
    #[func]
    fn click_captures(c: Gd<Node>, event: Gd<InputEvent>) {
        click(&mut c.upcast(), event);
    }
    #[func]
    fn menu_state(c: Gd<Node>, any_open: bool) {
        menu(&mut c.upcast(), any_open);
    }
}
