use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{
    Control, Input, InputEvent, InputEventMouseButton, InputMap, LineEdit, input::MouseMode,
};
use godot::global::MouseButton;
use godot::prelude::*;

pub(super) static CHAT: Stock = Stock::new(
    "gs_chat_window.gd",
    &[
        "open",
        "close",
        "_pressed",
        "scroll_history",
        "_apply_open_state",
        "_ensure_built",
        "_index_of",
    ],
);
type Panel = Gd<Control>;

pub(super) fn frame(panel: &mut Panel) {
    if panel.get("_open").booleanize()
        || !panel.get("hover_history").booleanize()
        || num(panel.upcast_ref(), "history_limit") <= 0.0
    {
        return;
    }
    let Some(feed) = obj(panel.upcast_ref(), "_feed").and_then(|f| f.try_cast::<Control>().ok())
    else {
        return;
    };
    let over = Input::singleton().get_mouse_mode() == MouseMode::VISIBLE
        && feed
            .get_global_rect()
            .grow(4.0)
            .contains_point(panel.get_global_mouse_position());
    if over != panel.get("_hover").booleanize() {
        panel.set("_hover", &over.to_variant());
        panel.call("_apply_open_state", &[]);
    }
}

fn pressed(panel: &mut Panel, event: &Gd<InputEvent>, field: &str) -> bool {
    let action = panel.get(field).to::<StringName>();
    if CHAT.own(panel) & 4 != 0 {
        return panel.call("_pressed", &vslice![event, action]).booleanize();
    }
    action.len() != 0
        && InputMap::singleton().has_action(&action)
        && event.is_action_pressed(&action)
}

pub(super) fn unhandled(panel: &mut Panel, event: Gd<InputEvent>) {
    let Some(mut viewport) = panel.get_viewport() else {
        return;
    };
    let hooks = CHAT.own(panel);
    if panel.get("_open").booleanize() {
        if event.is_action_pressed("ui_cancel") {
            if hooks & 2 != 0 {
                panel.call("close", &[]);
            } else {
                panel.set("_open", &false.to_variant());
                if let Ok(mut entry) = panel.get("_entry").try_to::<Gd<LineEdit>>() {
                    entry.set_text("");
                    entry.release_focus();
                }
                panel.call("_apply_open_state", &[]);
                panel.emit_signal("closed", &[]);
            }
            viewport.set_input_as_handled();
        }
        return;
    }
    if !panel.get("enabled").booleanize() {
        return;
    }
    let team = if pressed(panel, &event, "open_action") {
        false
    } else if pressed(panel, &event, "team_action") {
        true
    } else {
        return;
    };
    viewport.set_input_as_handled();
    let channels = panel.get("channels").to::<Array<VarDictionary>>();
    let id = channels
        .iter_shared()
        .find(|c| !team || c.get("team").is_some_and(|v| v.booleanize()))
        .map(|c| {
            c.get("id").map_or_else(
                || StringName::from("all"),
                |id| StringName::from(&id.stringify()),
            )
        })
        .unwrap_or_else(|| {
            if team {
                panel.get("_channel").to()
            } else {
                StringName::from("all")
            }
        });
    if hooks & 97 != 0 || panel.get("_entry").is_nil() {
        panel.call("open", &[id.to_variant()]);
        return;
    }
    if id.len() != 0
        && channels.iter_shared().any(|c| {
            c.get("id")
                .is_some_and(|v| StringName::from(&v.stringify()) == id)
        })
    {
        panel.set("_channel", &id.to_variant());
    }
    panel.set("_open", &true.to_variant());
    panel.set("_recall", &(-1i64).to_variant());
    panel.set("_scroll", &0i64.to_variant());
    let mut entry = panel.get("_entry").to::<Gd<LineEdit>>();
    entry.set_text("");
    panel.call("_apply_open_state", &[]);
    entry.call_deferred("grab_focus", &[]);
    panel.emit_signal("opened", &[panel.get("_channel")]);
}

pub(super) fn input(panel: &mut Panel, event: Gd<InputEvent>) {
    if !panel.get("_open").booleanize() {
        return;
    }
    let Ok(button) = event.try_cast::<InputEventMouseButton>() else {
        return;
    };
    if !button.is_pressed() {
        return;
    }
    let direction = match button.get_button_index() {
        MouseButton::LEFT => {
            link(panel);
            return;
        }
        MouseButton::WHEEL_UP => 1,
        MouseButton::WHEEL_DOWN => -1,
        _ => return,
    };
    let notch = (panel.get("history_page").to::<i64>() / 3).max(1);
    panel.call("scroll_history", &[(notch * direction).to_variant()]);
    if let Some(mut viewport) = panel.get_viewport() {
        viewport.set_input_as_handled();
    }
}

fn link(panel: &mut Panel) {
    if !panel.get("links_allowed").booleanize() || !panel.get("make_links").booleanize() {
        return;
    }
    let Ok(view) = panel.get("_history_view").try_to::<Gd<Control>>() else {
        return;
    };
    let point = view.get_local_mouse_position();
    let size = view.get_size();
    if !view.is_visible() || point.x < 0.0 || point.y < 0.0 || point.x > size.x || point.y > size.y
    {
        return;
    }
    let height = num(panel.upcast_ref(), "line_height") + num(panel.upcast_ref(), "line_gap");
    if height <= 0.0 {
        return;
    }
    let lines = view.get("_lines").to::<Array<VarDictionary>>();
    let Some(row) = lines.get((point.y as f64 / height) as usize) else {
        return;
    };
    let mut text = String::new();
    for part in row.at("parts").to::<VarArray>().iter_shared() {
        if let Some(s) = part.to::<VarDictionary>().get("text") {
            text.push_str(&s.to_string());
        }
    }
    for (at, _) in text.match_indices("http") {
        let tail = &text[at..];
        let prefix = if tail.starts_with("https://") {
            8
        } else if tail.starts_with("http://") {
            7
        } else {
            continue;
        };
        let link = tail.split_whitespace().next().unwrap_or_default();
        if link.len() > prefix {
            panel.emit_signal("link_clicked", &[link.to_variant()]);
            break;
        }
    }
}
