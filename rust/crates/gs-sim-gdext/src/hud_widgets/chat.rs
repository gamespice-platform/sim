use super::GSSimHudNode;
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
        "_recall_step",
        "cycle_channel",
        "set_channel",
        "_show_history",
        "_max_scroll",
        "_rows",
        "place_tabs",
    ],
);
type Panel = Gd<Control>;

pub(super) fn frame(panel: &mut Panel) {
    if panel.get("_open").booleanize()
        || !panel.get("hover_history").booleanize()
        || num(&panel.clone().upcast(), "history_limit") <= 0.0
    {
        return;
    }
    let Some(feed) =
        obj(&panel.clone().upcast(), "_feed").and_then(|f| f.try_cast::<Control>().ok())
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
        apply(panel);
    }
}

fn pressed(panel: &mut Panel, event: &Gd<InputEvent>, field: &str) -> bool {
    let action = panel.get(field).to::<StringName>();
    if CHAT.own(panel) & 4 != 0 {
        return panel.call("_pressed", vslice![*event, action]).booleanize();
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
            close(panel);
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
    apply(panel);
    entry.call_deferred("grab_focus", &[]);
    let opened = panel.get("_channel");
    panel.emit_signal("opened", &[opened]);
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
    scroll(panel, notch * direction);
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
    let height =
        num(&panel.clone().upcast(), "line_height") + num(&panel.clone().upcast(), "line_gap");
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

fn history(panel: &mut Panel) -> VarArray {
    if CHAT.own(panel) & 4096 != 0 {
        return panel.call("_rows", &[]).to();
    }
    if num(&panel.clone().upcast(), "history_limit") > 0. {
        let rows = panel.get("_history").to::<VarArray>();
        let filter = panel.get("_filter").to::<StringName>();
        if filter.is_empty() {
            return rows;
        }
        let channels = panel.get("_row_channel").to::<Array<StringName>>();
        let mut kept = VarArray::new();
        for (n, row) in rows.iter_shared().enumerate() {
            if channels
                .get(n)
                .is_none_or(|id| id.is_empty() || id == filter)
            {
                kept.push(&row);
            }
        }
        return kept;
    }
    let mut rows = VarArray::new();
    if let Some(feed) = obj(&panel.clone().upcast(), "_feed") {
        for line in feed
            .get("_lines")
            .to::<Array<VarDictionary>>()
            .iter_shared()
        {
            rows.push(&line.at("parts"));
        }
    }
    rows
}

fn show(panel: &mut Panel, rows: VarArray) {
    let Some(mut view) =
        obj(&panel.clone().upcast(), "_history_view").and_then(|v| v.try_cast::<Control>().ok())
    else {
        return;
    };
    if CHAT.own(panel) & 1024 != 0 {
        panel.call("_show_history", &[]);
        return;
    }
    let scroll = panel.get("_scroll").to::<i64>();
    let end = rows.len().saturating_sub(scroll as usize);
    let start = end.saturating_sub(panel.get("history_lines").to::<i64>() as usize);
    let mut lines = view.get("_lines").to::<Array<VarDictionary>>();
    lines.clear();
    let now = godot::classes::Time::singleton().get_ticks_msec() as i64;
    let limit = view.get("max_lines").to::<i64>().max(0) as usize;
    for i in start..end {
        let line = vdict! {"parts"=>&rows.at(i),"at_ms"=>now};
        lines.push(&line);
        if lines.len() > limit {
            let old = lines.at(0);
            lines.remove(0);
            view.emit_signal("line_expired", vslice![old]);
        }
        view.emit_signal("line_added", vslice![line]);
    }
    if scroll > 0 && !lines.is_empty() {
        let note = vdict! {"text"=>format!("▼ {scroll} newer — Page Down"),"colour"=>Color::from_rgb(0.7,0.72,0.78)};
        lines.set(
            lines.len() - 1,
            &vdict! {"parts"=>&varray![&note],"at_ms"=>now},
        );
    }
    let count = lines.len().max(1) as i64;
    let height = (num(&panel.clone().upcast(), "line_height")
        + num(&panel.clone().upcast(), "line_gap"))
        * count as f64
        + num(&panel.clone().upcast(), "entry_height");
    view.set_offset(godot::builtin::Side::TOP, -height as f32);
    panel.call("place_tabs", vslice![count]);
    view.queue_redraw();
}

fn scroll(panel: &mut Panel, n: i64) {
    if CHAT.own(panel) & 8 != 0 || panel.get("_entry").is_nil() {
        panel.call("scroll_history", vslice![n]);
        return;
    }
    let rows = history(panel);
    let limit = if CHAT.own(panel) & 2048 != 0 {
        panel.call("_max_scroll", &[]).to::<i64>()
    } else {
        (rows.len() as i64 - panel.get("history_lines").to::<i64>()).max(0)
    };
    let pos = (panel.get("_scroll").to::<i64>() + n).clamp(0, limit);
    panel.set("_scroll", &pos.to_variant());
    if panel.get("_open").booleanize() {
        show(panel, rows);
    }
}

fn apply(panel: &mut Panel) {
    if CHAT.own(panel) & 16 != 0 {
        panel.call("_apply_open_state", &[]);
        return;
    }
    let open = panel.get("_open").booleanize();
    let held = open || panel.get("_hover").booleanize();
    let history_view = obj(&panel.clone().upcast(), "_history_view");
    if let Some(mut feed) = obj(&panel.clone().upcast(), "_feed") {
        feed.set("hold", &held.to_variant());
        feed.set("visible", &(!held || history_view.is_none()).to_variant());
    }
    if let Some(mut view) = history_view {
        view.set("visible", &held.to_variant());
        if held {
            let rows = history(panel);
            show(panel, rows);
        }
    }
    if let Some(mut assist) = obj(&panel.clone().upcast(), "_assist") {
        let emoji = if crate::zz_own::says_again(&panel.clone().upcast(), &["emoji_allowed"]) {
            panel.call("emoji_allowed", &[])
        } else {
            (panel.get("emoji_enabled").booleanize() && panel.get("_emoji_policy").booleanize())
                .to_variant()
        };
        assist.call("apply_state", vslice![open, emoji]);
        assist.call(
            "rebuild_tabs",
            &[panel.get("channels"), panel.get("_filter")],
        );
        let count = obj(&panel.clone().upcast(), "_history_view").map_or(1, |view| {
            view.get("_lines").to::<Array<VarDictionary>>().len().max(1) as i64
        });
        panel.call("place_tabs", vslice![count]);
    }
    if let Some(mut prompt) = obj(&panel.clone().upcast(), "_prompt") {
        let channel = panel.get("_channel");
        let channels = panel.get("channels").to::<Array<VarDictionary>>();
        let row = channels
            .iter_shared()
            .find(|row| row.get("id").is_some_and(|v| v == channel));
        let label = row
            .as_ref()
            .and_then(|r| r.get("label"))
            .map(|v| v.stringify())
            .unwrap_or_else(|| GString::from("Say"));
        let colour = row
            .and_then(|r| r.get("colour"))
            .and_then(|v| v.try_to::<Color>().ok())
            .unwrap_or(Color::from_rgb(0.88, 0.90, 0.94));
        if let Ok(mut node) = prompt.clone().try_cast::<godot::classes::Label>() {
            if !node.has_meta("label")
                || node.get_meta("label") != label.to_variant()
                || node.get_theme_color("font_color") != colour
            {
                node.set_meta("label", &label.to_variant());
                node.set_text(&format!("{label}: "));
                node.add_theme_color_override("font_color", colour);
            }
        }
        prompt.set("visible", &open.to_variant());
    }
    if let Some(mut entry) = obj(&panel.clone().upcast(), "_entry") {
        entry.set("visible", &open.to_variant());
        entry.set("editable", &open.to_variant());
    }
}

fn close(panel: &mut Panel) {
    if CHAT.own(panel) & 2 != 0 {
        panel.call("close", &[]);
        return;
    }
    if !panel.get("_open").booleanize() {
        return;
    }
    panel.set("_open", &false.to_variant());
    if let Ok(mut entry) = panel.get("_entry").try_to::<Gd<LineEdit>>() {
        entry.set_text("");
        entry.release_focus();
    }
    apply(panel);
    panel.emit_signal("closed", &[]);
}

fn cycle(panel: &mut Panel) {
    if CHAT.own(panel) & (256 | 512 | 64) != 0 {
        panel.call("cycle_channel", &[]);
        return;
    }
    let rows = panel.get("channels").to::<Array<VarDictionary>>();
    if rows.len() < 2 {
        return;
    }
    let current = panel.get("_channel").to::<StringName>();
    let index = rows.iter_shared().position(|v| {
        v.get("id")
            .is_some_and(|id| StringName::from(&id.stringify()) == current)
    });
    let next = index.map_or(0, |i| (i + 1) % rows.len());
    let id = rows.at(next).get("id").map_or_else(
        || StringName::from("all"),
        |v| StringName::from(&v.stringify()),
    );
    if id == current {
        return;
    }
    panel.set("_channel", &id.to_variant());
    apply(panel);
    panel.emit_signal("channel_changed", vslice![id]);
}

fn recall(panel: &mut Panel, entry: &mut Gd<LineEdit>, direction: i64) {
    if CHAT.own(panel) & 128 != 0 {
        panel.call("_recall_step", vslice![direction]);
        return;
    }
    let sent = panel.get("_sent").to::<PackedStringArray>();
    if sent.is_empty() {
        return;
    }
    let pos = (panel.get("_recall").to::<i64>() + direction).clamp(-1, sent.len() as i64 - 1);
    panel.set("_recall", &pos.to_variant());
    let text = if pos < 0 {
        GString::new()
    } else {
        sent.as_slice()[sent.len() - 1 - pos as usize].clone()
    };
    entry.set_text(&text);
    entry.set_caret_column(text.len() as i32);
}

#[godot_api(secondary)]
impl GSSimHudNode {
    #[func(gd_self)]
    fn _draw_backdrop(this: Gd<Self>) {
        let mut window = this.upcast::<Control>();
        let Some(mut view) = obj(&window.clone().upcast(), "_history_view")
            .and_then(|v| v.try_cast::<Control>().ok())
        else {
            return;
        };
        let mut shape = window
            .get("_box")
            .try_to::<Gd<godot::classes::StyleBoxFlat>>()
            .unwrap_or_else(|_| godot::classes::StyleBoxFlat::new_gd());
        shape.set_anti_aliased(true);
        shape.set_bg_color(crate::hud_piece::ink::themed(
            &window,
            "open_backdrop",
            "plate",
        ));
        shape.set_border_color(crate::hud_piece::ink::theme(&window, "plate_edge"));
        let n = |key: &str, default: i32| {
            if window
                .has_theme_constant_ex(key)
                .theme_type("GSHudPiece")
                .done()
            {
                window
                    .get_theme_constant_ex(key)
                    .theme_type("GSHudPiece")
                    .done()
            } else {
                default
            }
        };
        shape.set_border_width_all(n("plate_border", 1));
        shape.set_corner_radius_all(n("plate_radius", 6).max(0));
        let top = -num(&window.clone().upcast(), "line_gap") as f32 * 2. - 4.;
        let size = view.get_size();
        view.draw_style_box(
            &shape,
            Rect2::new(
                Vector2::new(-8., top),
                Vector2::new(
                    size.x + 16.,
                    size.y - top + num(&window.clone().upcast(), "entry_height") as f32 + 4.,
                ),
            ),
        );
        window.set("_box", &shape.to_variant());
    }

    #[func(gd_self)]
    fn _on_entry_gui_input(this: Gd<Self>, event: Gd<InputEvent>) {
        use godot::global::Key;
        let Ok(key) = event.clone().try_cast::<godot::classes::InputEventKey>() else {
            return;
        };
        if !key.is_pressed() {
            return;
        }
        let mut panel = this.upcast::<Control>();
        let Ok(mut entry) = panel.get("_entry").try_to::<Gd<LineEdit>>() else {
            return;
        };
        let assist = obj(&panel.clone().upcast(), "_assist");
        match key.get_keycode() {
            Key::ESCAPE => {
                if let Some(mut assist) = assist
                    && obj(&assist, "_picker").is_some_and(|v| v.get("visible").booleanize())
                {
                    assist.call("toggle_picker", &[]);
                } else {
                    close(&mut panel);
                }
            }
            Key::UP => recall(&mut panel, &mut entry, 1),
            Key::DOWN => recall(&mut panel, &mut entry, -1),
            Key::PAGEUP | Key::PAGEDOWN => {
                let n = panel.get("history_page").to::<i64>();
                scroll(
                    &mut panel,
                    if key.get_keycode() == Key::PAGEUP {
                        n
                    } else {
                        -n
                    },
                );
            }
            Key::TAB => {
                if assist.is_none_or(|mut a| !a.call("accept_suggestion", &[]).booleanize()) {
                    let action = panel.get("cycle_action").to::<StringName>();
                    if action.is_empty() || !InputMap::singleton().has_action(&action) {
                        cycle(&mut panel);
                    }
                }
            }
            _ if pressed(&mut panel, &event, "cycle_action") => cycle(&mut panel),
            _ => return,
        }
        entry.accept_event();
    }
}
