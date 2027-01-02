//! Shared menu input and pointer ownership. A held scoreboard owns its release even
//! when chat or another overlay opened after the press.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod controls;
mod indicators;
mod launch;
mod layout;
#[cfg(feature = "present")]
mod net_stat;
pub(crate) mod overlays;
mod pack_art;
mod panels;
mod scoreboard;
use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::input::MouseMode;
use godot::classes::{
    CanvasLayer, Control, Engine, ICanvasLayer, Input, InputEvent, InputEventKey, InputMap, Label,
    Node, Os, Time,
};
use godot::global::Key;
use godot::prelude::*;
type Obj = Gd<Object>;
static MENU: Stock = Stock::new(
    "gs_menu.gd",
    &[
        "any_open",
        "_overlays",
        "_watch_pointer",
        "_capture_pointer_now",
        "handle_event",
        "_handle_closed",
        "_is_scoreboard_key",
        "_typing",
    ],
);
static BOARDS: Stock = Stock::new(
    "gs_menu_scoreboard.gd",
    &["is_open", "is_sticky", "open", "close"],
);
static PANEL: [Stock; 6] = [
    Stock::new("gs_menu_screen.gd", &["is_open"]),
    Stock::new("gs_menu_picker.gd", &["is_open"]),
    Stock::new("gs_menu_layout_editor.gd", &["is_open"]),
    Stock::new("gs_menu_loadout_screen.gd", &["is_open"]),
    Stock::new("gs_menu_team_screen.gd", &["is_open"]),
    Stock::new("gs_menu_help.gd", &["is_open"]),
];
fn opened(mut panel: Obj) -> bool {
    if !flag(&panel, "visible") {
        return false;
    }
    if !panel.has_method("is_open") {
        return true;
    }
    if PANEL
        .iter()
        .chain([&BOARDS])
        .any(|s| s.extends(&panel) && s.own(&panel) & 1 == 0)
    {
        return true;
    }
    panel.call("is_open", &[]).booleanize()
}

pub(crate) fn any(menu: &Obj) -> bool {
    let hooks = MENU.own(menu);
    if hooks & 1 != 0 {
        return menu.clone().call("any_open", &[]).booleanize();
    }
    if hooks & 2 != 0 {
        return menu
            .clone()
            .call("_overlays", &[])
            .to::<godot::builtin::AnyArray>()
            .iter_shared()
            .filter_map(|v| v.try_to::<Obj>().ok())
            .any(opened);
    }
    [
        "team_screen",
        "loadout_screen",
        "layout_editor",
        "picker",
        "help",
        "screen",
    ]
    .iter()
    .filter_map(|key| obj(menu, key))
    .any(opened)
        || menu
            .get("_extra")
            .to::<Array<Gd<Control>>>()
            .iter_shared()
            .any(|c| opened(c.upcast()))
}
fn busy(menu: &Obj) -> bool {
    menu.get("busy")
        .try_to::<Callable>()
        .is_ok_and(|c| c.is_valid() && c.call(&[]).booleanize())
}
fn modal(menu: &Obj, escape: bool) -> bool {
    let Some(tree) = menu
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|node| node.get_tree_or_null())
    else {
        return false;
    };
    if !escape {
        return crate::input_gates::modal(&tree);
    }
    for mut node in tree.get_nodes_in_group("gs_pointer_modal").iter_shared() {
        if node.has_method("owns_escape") && node.call("owns_escape", &[]).booleanize() {
            return true;
        }
    }
    false
}
fn capture(menu: &mut Obj) {
    if MENU.own(menu) & 8 != 0 {
        menu.call("_capture_pointer_now", &[]);
        return;
    }
    menu.set("_capture_at_msec", &0i64.to_variant());
    Input::singleton().set_mouse_mode(MouseMode::CAPTURED);
    if Os::singleton().has_feature("web") {
        menu.set("_recapture_frames", &12i64.to_variant());
    }
}
fn pointer(menu: &mut Obj) {
    if MENU.own(menu) & 4 != 0 {
        menu.call("_watch_pointer", &[]);
        return;
    }
    let mut captured = Input::singleton().get_mouse_mode() == MouseMode::CAPTURED;
    let now = Time::singleton().get_ticks_msec() as i64;
    if flag(menu, "_was_captured") && !captured {
        menu.set("_lock_lost_msec", &now.to_variant());
    }
    menu.set("_was_captured", &captured.to_variant());
    let due = whole(menu, "_capture_at_msec");
    if due > 0 && now >= due {
        if any(menu) || modal(menu, false) {
            menu.set("_capture_at_msec", &0i64.to_variant());
        } else {
            capture(menu);
            captured = Input::singleton().get_mouse_mode() == MouseMode::CAPTURED;
        }
    }
    let frames = whole(menu, "_recapture_frames");
    if frames > 0 {
        menu.set("_recapture_frames", &(frames - 1).to_variant());
        if frames == 1 && !captured && !any(menu) {
            menu.emit_signal("click_to_play", &[]);
        }
    }
    if captured {
        menu.set("_lock_seen", &true.to_variant());
        return;
    }
    if modal(menu, false) || modal(menu, true) {
        menu.set("_lock_seen", &false.to_variant());
        return;
    }
    if flag(menu, "_lock_seen")
        && obj(menu, "config").is_some_and(|cfg| flag(&cfg, "open_on_pointer_release"))
        && !any(menu)
        && !busy(menu)
    {
        menu.set("_lock_seen", &false.to_variant());
        overlays::show(menu, &StringName::default());
    }
}

fn action(menu: &Obj, event: &Gd<InputEvent>, field: &str) -> bool {
    let name = menu.get(field).to::<StringName>();
    !name.is_empty() && InputMap::singleton().has_action(&name) && event.is_action_pressed(&name)
}
fn closed(menu: &mut Obj, event: &Gd<InputEvent>, escape: bool, score: bool) -> bool {
    if MENU.own(menu) & 32 != 0 {
        return menu
            .call("_handle_closed", vslice![*event, escape])
            .booleanize();
    }
    if modal(menu, true) {
        return false;
    }
    if score {
        if let Some(mut board) = obj(menu, "scoreboard") {
            scoreboard::press(&mut board);
        }
        return true;
    }
    if escape && flag(menu, "open_on_escape") {
        if let Some(mut board) = obj(menu, "scoreboard") {
            scoreboard::close(&mut board);
        }
        overlays::show(menu, &StringName::default());
        return true;
    }
    if action(menu, event, "help_action") {
        overlays::help(menu);
        return true;
    }
    if action(menu, event, "theme_action") {
        menu.call("cycle_theme", &[]);
        return true;
    }
    for (panel, field) in [
        ("maps", "maps_action"),
        ("loadout", "loadout_action"),
        ("teams", "teams_action"),
    ] {
        if let Some(mut panel) = obj(menu, panel)
            && flag(&panel, "enabled")
            && action(menu, event, field)
        {
            panel.call("open", &[]);
            return true;
        }
    }
    false
}
fn typing(menu: &mut Obj) -> bool {
    if MENU.own(menu) & 128 != 0 {
        return menu.call("_typing", &[]).booleanize();
    }
    menu.clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|n| n.get_viewport())
        .and_then(|vp| vp.gui_get_focus_owner())
        .is_some_and(|c| {
            (c.is_class("LineEdit") || c.is_class("TextEdit")) && c.get("editable").booleanize()
        })
}
fn handle(menu: &mut Obj, event: Gd<InputEvent>) -> bool {
    let hooks = MENU.own(menu);
    if hooks & 16 != 0 {
        return menu.call("handle_event", vslice![event]).booleanize();
    }
    let score = if hooks & 64 != 0 {
        menu.call("_is_scoreboard_key", vslice![event]).booleanize()
    } else {
        let name = menu.get("scoreboard_action").to::<StringName>();
        !name.is_empty() && InputMap::singleton().has_action(&name) && event.is_action(&name)
    };
    if score
        && !event.is_pressed()
        && let Some(mut board) = obj(menu, "scoreboard")
        && opened(board.clone())
        && !scoreboard::sticky(&board)
    {
        scoreboard::close(&mut board);
        return true;
    }
    let Ok(key) = event.clone().try_cast::<InputEventKey>() else {
        return false;
    };
    let open = any(menu);
    if !key.is_pressed() || key.is_echo() {
        return open;
    }
    let escape = key.get_physical_keycode() == Key::ESCAPE;
    if !open {
        return !busy(menu) && closed(menu, &event, escape, score);
    }
    if escape
        && obj(menu, "config").is_some_and(|cfg| {
            Time::singleton().get_ticks_msec() as i64 - whole(menu, "_opened_msec")
                < whole(&cfg, "escape_grace_ms")
        })
    {
        return true;
    }
    for field in [
        "team_screen",
        "loadout_screen",
        "layout_editor",
        "picker",
        "help",
    ] {
        let Some(mut panel) = obj(menu, field).filter(|node| opened(node.clone())) else {
            continue;
        };
        if field == "picker" {
            if !escape
                && panel.get("tabs").to::<VarArray>().len() > 1
                && action(menu, &event, "modes_action")
                && let Some(mut maps) = obj(menu, "maps")
            {
                if !typing(menu) {
                    maps.call("toggle_tab", &[]);
                }
                return true;
            }
            if !escape && !action(menu, &event, "_picker_close") {
                overlays::picker(&mut panel, key.get_keycode());
                return true;
            }
        }
        // A picker still here had Escape or its own toggle key pressed, and both close it.
        if escape || field == "picker" || (field == "help" && action(menu, &event, "help_action")) {
            match field {
                "team_screen" | "loadout_screen" => {
                    controls::close(&mut panel, field == "team_screen")
                }
                _ => {
                    overlays::close(&mut panel);
                }
            }
        }
        return true;
    }
    for mut panel in menu.get("_extra").to::<Array<Gd<Control>>>().iter_shared() {
        if panel.has_method("is_open") && opened(panel.clone().upcast()) {
            if escape {
                panel.call("close", &[]);
            }
            return true;
        }
    }
    if escape && let Some(mut panel) = obj(menu, "screen").filter(|node| opened(node.clone())) {
        overlays::close(&mut panel);
    }
    true
}

#[derive(GodotClass)]
#[class(base=CanvasLayer,init)]
pub struct GSSimMenuNode {
    base: Base<CanvasLayer>,
}
#[godot_api]
impl ICanvasLayer for GSSimMenuNode {
    fn process(&mut self, _delta: f64) {
        let mut menu = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if let Ok(mut label) = menu.get("_fps_label").try_to::<Gd<Label>>()
            && label.is_visible()
        {
            let value = GString::from(&format!(
                "{} fps",
                Engine::singleton().get_frames_per_second() as i64
            ));
            if label.get_text() != value {
                label.set_text(&value);
            }
        }
        if flag(&menu, "manage_pointer") && flag(&menu, "_ready_done") {
            pointer(&mut menu);
        }
    }
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let node = self.to_gd();
        let _free = self.base_mut();
        let mut menu = node.clone().upcast::<Object>();
        if flag(&menu, "handle_keys")
            && handle(&mut menu, event)
            && let Some(mut viewport) = node.get_viewport()
        {
            viewport.set_input_as_handled();
        }
    }
}
#[godot_api]
impl GSSimMenuNode {
    #[func(gd_self)]
    fn any_open(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "any_open");
        any(&this.clone().upcast())
    }
    /// One turn of the pointer watch the menu runs every frame.
    #[func(gd_self)]
    fn watch_pointer(this: Gd<Self>) {
        pointer(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _capture_pointer_now(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_capture_pointer_now");
        capture(&mut this.upcast());
    }
    #[func(gd_self)]
    fn handle_event(this: Gd<Self>, event: Gd<InputEvent>) -> bool {
        let _entered = crate::stock::entered(&this, "handle_event");
        handle(&mut this.upcast(), event)
    }
}
