use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{Control, Input, InputEvent, Os, input::MouseMode};
use godot::prelude::*;

type Panel = Gd<Control>;
pub(super) static STACK: Stock = Stock::new(
    "gs_screen_stack.gd",
    &[
        "wanted_mouse_mode",
        "_pointer_modal_open",
        "top",
        "top_id",
        "screen",
        "pop",
    ],
);
static BALLOT: Stock = Stock::new("gs_ballot_panel.gd", &["is_pointer_mode"]);
static SCREEN: Stock = Stock::new("gs_screen.gd", &["can_pop", "_can_pop"]);

fn top(panel: &mut Panel) -> Option<Gd<Object>> {
    if STACK.own(panel) & 28 != 0 {
        return panel.call("top", &[]).try_to().ok();
    }
    let stack = panel.get("_stack").to::<Array<StringName>>();
    let id = stack.get(stack.len().checked_sub(1)?)?;
    panel
        .get("_registered")
        .to::<VarDictionary>()
        .get(&id)?
        .try_to()
        .ok()
}

fn modal(panel: &mut Panel) -> bool {
    if STACK.own(panel) & 2 != 0 {
        return panel.call("_pointer_modal_open", &[]).booleanize();
    }
    let Some(tree) = panel.get_tree() else {
        return false;
    };
    if !tree.has_group("gs_pointer_modal") {
        return false;
    }
    tree.get_nodes_in_group("gs_pointer_modal")
        .iter_shared()
        .any(|mut node| {
            if BALLOT.extends(&node) && BALLOT.own(&node) == 0 {
                node.get("_pointer").booleanize()
            } else {
                node.has_method("is_pointer_mode") && node.call("is_pointer_mode", &[]).booleanize()
            }
        })
}

pub(super) fn input(panel: &mut Panel, event: Gd<InputEvent>) {
    if !panel.get("manage_mouse").booleanize()
        || !Os::singleton().has_feature("web")
        || !event.is_pressed()
        || !event.is_class("InputEventMouseButton")
    {
        return;
    }
    let capture = if STACK.own(panel) & 1 != 0 {
        panel.call("wanted_mouse_mode", &[]).to::<i64>() == 2
    } else {
        let mut mode = panel.get("idle_mouse_mode").to::<i64>();
        if let Some(current) = top(panel) {
            let requested = current.get("mouse_mode").to::<i64>();
            if requested != 0 {
                mode = requested;
            }
        }
        mode == 2 && !modal(panel)
    };
    let mut input = Input::singleton();
    if capture && input.get_mouse_mode() != MouseMode::CAPTURED {
        input.set_mouse_mode(MouseMode::CAPTURED);
    }
}

pub(super) fn unhandled(panel: &mut Panel, event: Gd<InputEvent>) {
    if !obj(panel.upcast_ref(), "config")
        .is_some_and(|config| config.get("back_pops_screen").booleanize())
        || !event.is_action_pressed("ui_cancel")
        || panel.get("_stack").to::<Array<StringName>>().is_empty()
    {
        return;
    }
    if let Some(mut screen) = top(panel) {
        let allowed = if SCREEN.extends(&screen) && SCREEN.own(&screen) == 0 {
            screen.get("closable").booleanize()
        } else {
            screen.call("can_pop", &[]).booleanize()
        };
        if allowed {
            panel.call("pop", &[]);
        }
    }
    if let Some(mut viewport) = panel.get_viewport() {
        viewport.set_input_as_handled();
    }
}
