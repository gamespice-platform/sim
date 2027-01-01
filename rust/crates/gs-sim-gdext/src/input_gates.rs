//! Shared input gates for screen stacks, chat, console focus and pointer modals.
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::Control;
use godot::prelude::*;

type Obj = Gd<Object>;

fn stock(rule: &Stock, node: &Obj) -> bool {
    rule.extends(node) && rule.own(node) == 0
}

pub(crate) fn screens(mut stack: Obj) -> bool {
    static STACK: Stock = Stock::new("gs_screen_stack.gd", &["any_open"]);
    static MENU: Stock = Stock::new("gs_menu.gd", &["any_open"]);
    if stock(&MENU, &stack) {
        return crate::menu::any(&stack);
    }
    if stock(&STACK, &stack) {
        !stack.get("_stack").to::<Array<StringName>>().is_empty()
    } else {
        stack.call("any_open", &[]).booleanize()
    }
}

pub(crate) fn open(mut panel: Obj) -> bool {
    static CHAT: Stock = Stock::new("gs_chat_window.gd", &["is_open"]);
    static CONSOLE: Stock = Stock::new("gs_console_controller.gd", &["is_open"]);
    static PANEL: Stock = Stock::new("gs_console_panel.gd", &["is_open"]);
    static ATTACH: Stock = Stock::new("fc_attach_panel.gd", &["is_open"]);
    static WORKBENCH: Stock = Stock::new("gs_workbench_overlay.gd", &["is_open"]);
    static EDIT: Stock = Stock::new("gs_game_map_edit_mode.gd", &["is_open"]);
    static SETTINGS: Stock = Stock::new("gs_menu_settings.gd", &["is_open"]);
    static MENU: Stock = Stock::new("gs_menu.gd", &["is_open"]);
    if stock(&SETTINGS, &panel) {
        return obj(&panel, "menu").is_some_and(screens);
    }
    if stock(&MENU, &panel) {
        return obj(&panel, "screen").is_some_and(|screen| screen.get("visible").booleanize());
    }
    if stock(&CHAT, &panel) || stock(&CONSOLE, &panel) {
        panel.get("_open").booleanize()
    } else if stock(&PANEL, &panel) {
        obj(&panel, "controller").is_some_and(open)
    } else if stock(&ATTACH, &panel) {
        obj(&panel, "menu").is_some_and(|m| m.get("visible").booleanize())
    } else if stock(&WORKBENCH, &panel) {
        panel.get("visible").booleanize()
    } else if stock(&EDIT, &panel) {
        obj(&panel, "shell").is_some()
    } else {
        panel.call("is_open", &[]).booleanize()
    }
}

pub(crate) fn busy(presentation: &Obj) -> bool {
    for field in ["console", "chat_window"] {
        if obj(presentation, field).is_some_and(open) {
            return true;
        }
    }
    let Some(mut panel) = obj(presentation, "console_panel") else {
        return false;
    };
    static FOCUS: Stock = Stock::new("gs_console_panel.gd", &["has_keyboard_focus"]);
    if !stock(&FOCUS, &panel) {
        return panel.call("has_keyboard_focus", &[]).booleanize();
    }
    panel.get("visible").booleanize()
        && ["_input", "_search"].iter().any(|field| {
            obj(&panel, field)
                .and_then(|c| c.try_cast::<Control>().ok())
                .is_some_and(|c| c.has_focus())
        })
}

pub(crate) fn modal(tree: &Gd<SceneTree>) -> bool {
    static BALLOT: Stock = Stock::new("gs_ballot_panel.gd", &["is_pointer_mode"]);
    static EDIT: Stock = Stock::new("gs_game_map_edit_shell.gd", &["is_pointer_mode"]);
    static PROFILER: Stock = Stock::new("gs_profiler_window.gd", &["is_pointer_mode"]);
    let group = StringName::from("gs_pointer_modal");
    tree.has_group(&group)
        && tree
            .get_nodes_in_group(&group)
            .iter_shared()
            .any(|mut node| {
                static POINTER: Stock =
                    Stock::new("gs_menu_scoreboard_cursor.gd", &["is_pointer_mode"]);
                if stock(&POINTER, &node.clone().upcast()) {
                    return true;
                }
                if stock(&PROFILER, &node.clone().upcast()) {
                    node.get("_open").booleanize()
                } else if stock(&BALLOT, &node.clone().upcast()) {
                    node.get("_pointer").booleanize()
                } else if stock(&EDIT, &node.clone().upcast()) {
                    node.get("frees_pointer").booleanize()
                        && (!node.get("looking").booleanize() || node.get("flying").booleanize())
                } else {
                    node.has_method("is_pointer_mode")
                        && node.call("is_pointer_mode", &[]).booleanize()
                }
            })
}
