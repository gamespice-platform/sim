//! The stage strip, speed plate and use prompt. Keep the controls' own
//! animation and theme hooks, but avoid assigning identical label text.
use super::tick::GSSimDeliveryTick;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::builtin::Side;
use godot::classes::{Control, Label};
use godot::prelude::*;
type Obj = Gd<Object>;
static HUD: Stock = Stock::new(
    "dd_hud.gd",
    &["show_trip", "show_off_road", "show_prompt", "prompt_parts"],
);
static GARAGE: Stock = Stock::new(
    "dd_garage.gd",
    &["make_room", "fitted_size", "covered_rect", "chat_log_rect"],
);

fn text(hud: &Obj, name: &str, text: &str) {
    if let Some(mut label) = obj(hud, name).and_then(|label| label.try_cast::<Label>().ok())
        && label.get_text() != text
    {
        label.set_text(text);
    }
}

fn visible(hud: &Obj, key: &str, on: bool) {
    if let Some(mut node) = obj(hud, key).and_then(|node| node.try_cast::<Control>().ok())
        && node.is_visible() != on
    {
        node.set_visible(on);
    }
}

pub(super) fn show(hud: &mut Obj, facts: &VarDictionary) {
    if !HUD.extends(hud) || HUD.own(hud) & 1 != 0 {
        hud.call("show_trip", vslice![*facts]);
        return;
    }
    for name in ["_bar", "_cargo", "_speed_plate"] {
        visible(hud, name, true);
    }
    let value = |key: &str, or: f64| facts.get(key).map_or(or, |v| float(&v));
    let delivered = facts
        .get("state")
        .is_some_and(|state| state.stringify() == "delivered");
    let stage = if delivered {
        "DELIVERED".to_owned()
    } else {
        format!(
            "STAGE {}/{}",
            value("stage", 0.) as i64 + 1,
            value("stages", 1.) as i64
        )
    };
    text(hud, "_stage", &stage);
    if let Some(mut bar) = obj(hud, "_bar") {
        bar.set("value", &value("fraction", 0.).clamp(0., 1.).to_variant());
    }
    let cargo = value("cargo", 1.);
    let load = facts
        .get("cargo_name")
        .map_or_else(String::new, |v| v.stringify().to_string().to_uppercase());
    let load = if load.is_empty() { "CARGO" } else { &load };
    text(
        hud,
        "_cargo",
        &format!("{load} {}%", (cargo * 100.).round() as i64),
    );
    if let Some(mut label) = obj(hud, "_cargo").and_then(|label| label.try_cast::<Label>().ok()) {
        if cargo > 0.6 {
            if label.has_theme_color_override("font_color") {
                label.remove_theme_color_override("font_color");
            }
        } else {
            let color = if cargo > 0.3 {
                Color::from_rgb(1., 0.75, 0.3)
            } else {
                hud.call("colour", vslice![StringName::from("low")]).to()
            };
            if !label.has_theme_color_override("font_color")
                || label.get_theme_color("font_color") != color
            {
                label.add_theme_color_override("font_color", color);
            }
        }
    }
    let offer = if delivered {
        String::new()
    } else {
        format!("Pays ${} on delivery", value("offer", 0.) as i64)
    };
    text(hud, "_offer", &offer);
    let gear = if facts.contains_key("gear") {
        match value("gear", 0.) as i64 {
            n if n < 0 => "   R".to_owned(),
            0 => "   N".to_owned(),
            n => format!("   {n}"),
        }
    } else {
        String::new()
    };
    text(
        hud,
        "_speed",
        &format!(
            "{} km/h{gear}",
            (value("speed", 0.).abs() * 3.6).round() as i64
        ),
    );
    let weather = facts
        .get("weather")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let storm = weather.get("storm").is_some_and(|v| v.booleanize());
    let sky = weather.get("sky").map_or(0, |v| v.to::<i64>());
    let mut words = Vec::new();
    if sky == 2 {
        words.push("SNOW: grip low");
    } else if storm {
        words.push("STORM: slippery, gusts");
    } else if sky == 1 {
        words.push("RAIN: slippery");
    }
    if weather.get("fog").is_some_and(|v| v.booleanize()) {
        words.push("FOG: low visibility");
    }
    if !storm && weather.get("wind").is_some_and(|v| v.booleanize()) {
        words.push("WIND");
    }
    let zone = facts
        .get("zone")
        .map_or_else(String::new, |v| v.stringify().to_string());
    let sky = if words.is_empty() {
        zone
    } else if zone.is_empty() {
        words.join(", ")
    } else {
        format!("{zone} — {}", words.join(", "))
    };
    text(hud, "_sky", &sky);
}

pub(super) fn off_road(hud: &mut Obj, where_: &str, speed: f64) {
    if !HUD.extends(hud) || HUD.own(hud) & 2 != 0 {
        hud.call("show_off_road", vslice![where_, speed]);
        return;
    }
    text(hud, "_stage", where_);
    visible(hud, "_bar", false);
    visible(hud, "_cargo", false);
    text(hud, "_offer", "");
    text(hud, "_sky", "");
    visible(hud, "_speed_plate", speed >= 0.);
    if speed >= 0. {
        text(
            hud,
            "_speed",
            &format!("{} km/h", (speed.abs() * 3.6).round() as i64),
        );
    }
}

pub(super) fn prompt(hud: &mut Obj, value: &str) {
    if !HUD.extends(hud) || HUD.own(hud) & 4 != 0 {
        hud.call("show_prompt", vslice![value]);
        return;
    }
    let Some(mut prompt) = obj(hud, "_prompt") else {
        return;
    };
    let (text, key) = value
        .split_once("  ")
        .filter(|(key, _)| (1..=4).contains(&key.chars().count()))
        .map_or((value, ""), |(key, text)| (text, key));
    prompt.call("show_prompt", vslice![text, key]);
}

fn ease(have: Vector2, want: Vector2, delta: f64) -> Vector2 {
    if delta <= 0. || have.distance_to(want) < 0.5 {
        want
    } else {
        have.lerp(want, (1. - (-14. * delta).exp()) as f32)
    }
}

fn covered(garage: &Gd<Control>) -> Rect2 {
    if !garage.is_inside_tree() {
        return Rect2::default();
    }
    let Some(tree) = garage.get_tree_or_null() else {
        return Rect2::default();
    };
    let local = garage.get_global_transform_with_canvas().affine_inverse();
    let mut bounds = Rect2::default();
    for node in tree.get_nodes_in_group("gs_hud_cover").iter_shared() {
        let Ok(other) = node.try_cast::<Control>() else {
            continue;
        };
        if !other.is_visible_in_tree() || garage.is_ancestor_of(&other.clone().upcast::<Node>()) {
            continue;
        }
        let rect = local
            * (other.get_global_transform_with_canvas()
                * Rect2::new(Vector2::ZERO, other.get_size()));
        if rect.has_area() {
            bounds = if bounds.has_area() {
                bounds.merge(rect)
            } else {
                rect
            };
        }
    }
    bounds
}

static CHAT: Stock = Stock::new("gs_chat_window.gd", &["line_count"]);
static FEED: Stock = Stock::new("gs_feed_view.gd", &["line_count"]);

/// The chat log's rows: read from the stock window, asked of one that counts its own.
fn chat_rows(log: &mut Obj) -> f64 {
    if CHAT.extends(log) && CHAT.own(log) == 0 {
        let Some(mut feed) = obj(log, "_feed") else {
            return 0.;
        };
        if FEED.extends(&feed) && FEED.own(&feed) == 0 {
            return feed
                .get("_lines")
                .try_to::<AnyArray>()
                .map_or(0., |lines| lines.len() as f64);
        }
        return float(&feed.call("line_count", &[]));
    }
    float(&log.call("line_count", &[]))
}

fn chat(garage: &Gd<Control>) -> Rect2 {
    let Some(log) =
        obj(&garage.clone().upcast(), "chat_window").and_then(|log| log.try_cast::<Control>().ok())
    else {
        return Rect2::default();
    };
    if !garage.is_inside_tree() || !log.is_visible_in_tree() || !log.has_method("line_count") {
        return Rect2::default();
    }
    let rows =
        chat_rows(&mut log.clone().upcast()).min(num(&log.clone().upcast(), "max_lines")) as f32;
    if rows <= 0. {
        return Rect2::default();
    }
    let local = garage.get_global_transform_with_canvas().affine_inverse();
    let bounds = local
        * (log.get_global_transform_with_canvas() * Rect2::new(Vector2::ZERO, log.get_size()));
    let row =
        (num(&log.clone().upcast(), "line_height") + num(&log.clone().upcast(), "line_gap")) as f32;
    let bottom = bounds.end().y - num(&log.clone().upcast(), "entry_height") as f32;
    Rect2::new(
        Vector2::new(bounds.position.x, bottom - row * rows),
        Vector2::new(bounds.size.x, row * rows),
    )
}

fn room(garage: &mut Gd<Control>, delta: f64) {
    let Some(mut frame) =
        obj(&garage.clone().upcast(), "_frame").and_then(|frame| frame.try_cast::<Control>().ok())
    else {
        return;
    };
    let size = garage.get_size();
    if size.x <= 0. {
        return;
    }
    let own = GARAGE.own(garage);
    let fit = if own & 2 != 0 {
        garage.call("fitted_size", &[]).to::<Vector2>()
    } else {
        Vector2::new(
            (size.x - 32.).clamp(200., 1120.),
            (size.y - 32.).clamp(200., 600.),
        )
    };
    let home = Rect2::new((size - fit) * 0.5, fit);
    let mut target = Vector2::new(home.position.x, home.end().x);
    let cover = if own & 4 != 0 {
        garage.call("covered_rect", &[]).to()
    } else {
        covered(garage)
    };
    if cover.has_area() && cover.intersects_exclude_borders(home) {
        let right = cover.position.x - 16.;
        let left = home.position.x.min(right - fit.x).max(16.);
        if right - left >= 720. {
            target = Vector2::new(left, right);
        }
    }
    garage.set("_room_target", &target.to_variant());
    let want = target - Vector2::splat(size.x * 0.5);
    let at = ease(
        Vector2::new(frame.get_offset(Side::LEFT), frame.get_offset(Side::RIGHT)),
        want,
        delta,
    );
    frame.set_offset(Side::LEFT, at.x);
    frame.set_offset(Side::RIGHT, at.y);
    let mut y = Vector2::new(home.position.y, home.end().y);
    let log = if own & 8 != 0 {
        garage.call("chat_log_rect", &[]).to()
    } else {
        chat(garage)
    };
    if log.has_area()
        && log.position.y < home.end().y + 16.
        && log.position.x < target.y
        && log.end().x > target.x
    {
        let bottom = log.position.y - 16.;
        let top = home.position.y.min(bottom - fit.y).max(16.);
        y = Vector2::new(top, bottom.max(top + 400.));
    }
    garage.set("_room_target_y", &y.to_variant());
    let want = y - Vector2::splat(size.y * 0.5);
    let at = ease(
        Vector2::new(frame.get_offset(Side::TOP), frame.get_offset(Side::BOTTOM)),
        want,
        delta,
    );
    frame.set_offset(Side::TOP, at.x);
    frame.set_offset(Side::BOTTOM, at.y);
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    pub(super) fn garage_frame(mut garage: Gd<Control>, delta: f64) {
        if !garage.is_visible() {
            return;
        }
        if GARAGE.own(&garage) & 1 != 0 {
            garage.call("make_room", vslice![delta]);
        } else {
            room(&mut garage, delta);
        }
    }
    #[func]
    fn make_room(mut garage: Gd<Control>, delta: f64) {
        room(&mut garage, delta);
    }
    #[func]
    fn show_trip(mut hud: Obj, facts: VarDictionary) {
        let _entered = crate::stock::entered(&hud, "show_trip");
        show(&mut hud, &facts);
    }
    #[func]
    fn show_off_road(mut hud: Obj, location: GString, speed: f64) {
        let _entered = crate::stock::entered(&hud, "show_off_road");
        off_road(&mut hud, &location.to_string(), speed);
    }
    #[func]
    fn show_prompt(mut hud: Obj, value: GString) {
        let _entered = crate::stock::entered(&hud, "show_prompt");
        prompt(&mut hud, &value.to_string());
    }
    #[func]
    pub(super) fn hud_frame(mut hud: Obj, delta: f64) {
        let left = num(&hud, "_message_left");
        if left <= 0. {
            return;
        }
        let left = left - delta;
        hud.set("_message_left", &left.to_variant());
        if let Some(mut message) =
            obj(&hud, "_message").and_then(|node| node.try_cast::<Label>().ok())
        {
            let mut color = message.get_modulate();
            color.a = (left / 0.4).clamp(0., 1.) as f32;
            message.set_modulate(color);
            if left <= 0. {
                message.set_text("");
            }
        }
    }
}
