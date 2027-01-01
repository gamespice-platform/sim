use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{
    Control, Input, InputEvent, InputEventKey, InputEventMouseButton, Texture2D, Time,
    control::MouseFilter, input::MouseMode,
};
use godot::global::MouseButton;
use godot::prelude::*;

type Panel = Gd<Control>;
mod draw;
pub(super) use draw::draw;
pub(super) static BALLOT: Stock = Stock::new(
    "gs_ballot_panel.gd",
    &[
        "choose",
        "allows_pointer",
        "allows_numbers",
        "_row_at",
        "_set_pointer",
        "_target_of",
        "_header_height",
        "dismiss",
        "_theme",
        "_hint",
        "seconds_left",
        "_strip_left",
        "_draw_avatar",
        "_name_of",
    ],
);

fn now() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}

fn number(code: i32) -> Option<usize> {
    // Godot's top number row and its keypad have separate contiguous key codes.
    match code {
        49..=57 => Some((code - 49) as usize),
        4194439..=4194447 => Some((code - 4194439) as usize),
        48 | 4194438 => Some(9),
        _ => None,
    }
}

fn choose(panel: &mut Panel, index: usize) {
    if BALLOT.own(panel) & 1 != 0 {
        panel.call("choose", &[(index as i64).to_variant()]);
        return;
    }
    let options = panel.get("_options").to::<Array<VarDictionary>>();
    if !panel.get("_open").booleanize() || index >= options.len() {
        return;
    }
    let voter = panel.get("local_voter").stringify();
    if voter.len() != 0 {
        panel
            .get("_voters")
            .to::<VarDictionary>()
            .set(&voter, index as i64);
        panel.set("_pending_choice", &(index as i64).to_variant());
        panel.set("_pending_until_ms", &(now() + 3000).to_variant());
        let mut ids = PackedStringArray::new();
        for row in options.iter_shared() {
            ids.push(&row.at("id").stringify());
        }
        panel.set("_pending_ids", &ids.to_variant());
    }
    let chosen = panel.get("_command");
    panel.emit_signal(
        "chosen",
        vslice![
            index as i64,
            options.at(index).at("id").stringify(),
            chosen
        ],
    );
    panel.queue_redraw();
}

fn pointer(panel: &mut Panel, on: bool) {
    if panel.get("_pointer").booleanize() == on {
        return;
    }
    if BALLOT.own(panel) & 16 != 0 {
        panel.call("_set_pointer", &[on.to_variant()]);
        return;
    }
    let mut input = Input::singleton();
    panel.set("_pointer", &on.to_variant());
    if on {
        panel.set("_mouse_before", &input.get_mouse_mode().to_variant());
        input.set_mouse_mode(MouseMode::VISIBLE);
        panel.set_mouse_filter(MouseFilter::STOP);
    } else {
        input.set_mouse_mode(panel.get("_mouse_before").to());
        panel.set_mouse_filter(MouseFilter::IGNORE);
        panel.set("_hover", &(-1i64).to_variant());
    }
    panel.emit_signal("pointer_mode_changed", &[on.to_variant()]);
    panel.queue_redraw();
}

fn row(panel: &mut Panel) -> i64 {
    let point = panel.get_local_mouse_position();
    if BALLOT.own(panel) & 8 != 0 {
        return panel.call("_row_at", &[point.to_variant()]).to();
    }
    panel
        .get("_row_rects")
        .to::<Array<Rect2>>()
        .iter_shared()
        .position(|rect| rect.contains_point(point))
        .map_or(-1, |i| i as i64)
}

pub(super) fn input(panel: &mut Panel, event: Gd<InputEvent>) {
    if !panel.get("_open").booleanize() || !panel.is_visible() {
        return;
    }
    let Some(mut viewport) = panel.get_viewport() else {
        return;
    };
    let hooks = BALLOT.own(panel);
    let active = panel.get("_pointer").booleanize();
    if let Ok(key) = event.clone().try_cast::<InputEventKey>() {
        if !key.is_pressed()
            || key.is_echo()
            || viewport
                .gui_get_focus_owner()
                .is_some_and(|c| c.is_class("LineEdit") || c.is_class("TextEdit"))
        {
            return;
        }
        let code = key.get_keycode();
        let mode = panel.get("_input_mode").to_string();
        if code.to_variant() == panel.get("pointer_key")
            && if hooks & 2 != 0 {
                panel.call("allows_pointer", &[]).booleanize()
            } else {
                mode != "numbers"
            }
        {
            pointer(panel, !active);
            viewport.set_input_as_handled();
        } else if panel.get("take_numbers").booleanize()
            && let Some(index) = number(code.ord())
            && index < panel.get("_options").to::<Array<VarDictionary>>().len()
            && if hooks & 4 != 0 {
                panel.call("allows_numbers", &[]).booleanize()
            } else {
                mode != "pointer"
            }
        {
            choose(panel, index);
            viewport.set_input_as_handled();
        }
    } else if active && event.is_class("InputEventMouseMotion") {
        let hovered = row(panel);
        if panel.get("_hover").to::<i64>() != hovered {
            panel.set("_hover", &hovered.to_variant());
            panel.queue_redraw();
        }
    } else if active
        && let Ok(button) = event.try_cast::<InputEventMouseButton>()
        && button.is_pressed()
        && button.get_button_index() == MouseButton::LEFT
    {
        let index = row(panel);
        if index >= 0 {
            choose(panel, index as usize);
        }
        viewport.set_input_as_handled();
    }
}

fn dismiss(panel: &mut Panel) {
    if BALLOT.own(panel) & 128 != 0 {
        panel.call("dismiss", &[]);
        return;
    }
    panel.set("_open", &false.to_variant());
    panel.set("_winner", &GString::new().to_variant());
    panel.set("_result_until_ms", &0i64.to_variant());
    pointer(panel, false);
    panel.get("_positions").to::<VarDictionary>().clear();
    panel.set("_pending_choice", &(-1i64).to_variant());
    panel.set_visible(false);
    panel.emit_signal("dismissed", &[]);
}

pub(super) fn frame(panel: &mut Panel, delta: f64) {
    if !panel.is_visible() {
        return;
    }
    let open = panel.get("_open").booleanize();
    let end = panel.get("_result_until_ms").to::<i64>();
    if !open && end > 0 && now() >= end {
        dismiss(panel);
        return;
    }
    let mut moved = false;
    let voters = panel.get("_voters").to::<VarDictionary>();
    let mut positions = panel.get("_positions").to::<VarDictionary>();
    let people = panel.get("_people").to::<VarDictionary>();
    let mut textures = panel.get("_textures").to::<VarDictionary>();
    let avatar = panel.get("avatar_fn").to::<Callable>();
    let size = num(&panel.clone().upcast(), "avatar_size") as f32;
    let rate = (1.0 - (-num(&panel.clone().upcast(), "avatar_speed") * delta).exp()) as f32;
    let rows = panel.get("_row_rects").to::<Array<Rect2>>();
    let mut groups = vec![Vec::new(); rows.len()];
    for (voter, index) in voters.iter_shared() {
        if let Some(group) = groups.get_mut(index.to::<i64>() as usize) {
            group.push(voter.to_string());
        }
    }
    for group in &mut groups {
        group.sort_unstable();
    }
    let hooks = BALLOT.own(panel);
    for (voter, index) in voters.iter_shared() {
        let i = index.to::<i64>() as usize;
        let target = if hooks & 32 != 0 {
            panel
                .call("_target_of", &[voter.stringify().to_variant()])
                .to::<Vector2>()
        } else if let Some(rect) = rows.get(i) {
            let group = &groups[i];
            let slot = group.binary_search(&voter.to_string()).unwrap_or_default();
            let step = (size + 3.0).min(rect.size.x * 0.45 / group.len().max(1) as f32);
            Vector2::new(
                rect.position.x + rect.size.x - 34.0 - size * 0.5 - step * slot as f32,
                rect.position.y + rect.size.y * 0.5,
            )
        } else {
            Vector2::new(-1.0, -1.0)
        };
        let at = if let Some(old) = positions.get(&voter) {
            old.to::<Vector2>()
        } else {
            let height = if hooks & 64 != 0 {
                panel.call("_header_height", &[]).to::<f64>()
            } else {
                obj(&panel.clone().upcast(), "ui_theme").map_or(0.0, |t| {
                    num(&t, "heading_size") + num(&t, "font_size") + 26.0
                })
            };
            let start = Vector2::new(target.x, height as f32 * 0.5);
            positions.set(&voter, start);
            start
        };
        if at.distance_to(target) > 0.25 {
            positions.set(&voter, at.lerp(target, rate));
            moved = true;
        }
        if !textures.contains_key(&voter)
            && avatar.is_valid()
            && let Some(url) = people
                .get(&voter)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .and_then(|person| person.get("avatar"))
                .map(|v| v.stringify())
                .filter(|s| s.len() != 0)
        {
            let texture = avatar.call(vslice![voter.stringify(), url]);
            if texture.try_to::<Gd<Texture2D>>().is_ok() {
                textures.set(&voter, &texture);
                moved = true;
            }
        }
    }
    if moved || open {
        panel.queue_redraw();
    }
}
