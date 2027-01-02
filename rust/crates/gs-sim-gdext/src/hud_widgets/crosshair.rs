use crate::game_frame::{float, num};
use crate::net_glue::flag;
use crate::stock::Stock;
use godot::classes::{Control, Time};
use godot::prelude::*;

pub(super) static CROSS: Stock = Stock::new(
    "gs_crosshair.gd",
    &[
        "_on_value",
        "set_alive",
        "follow_aim",
        "set_aim",
        "ease_spread",
        "is_shown",
        "gap_pixels",
    ],
);

pub(super) fn value(widget: &mut Gd<Control>, current: &Variant) {
    let target = float(current);
    widget.set("_target_degrees", &target.to_variant());
    if num(&widget.clone().upcast(), "close_sec") <= 0.0
        || target >= num(&widget.clone().upcast(), "_spread_degrees")
    {
        widget.set("_spread_degrees", &target.to_variant());
    }
    widget.queue_redraw();
}

fn sample(widget: &Gd<Control>, field: &str) -> Option<Variant> {
    let source = widget.get(field).try_to::<Callable>().ok()?;
    source.is_valid().then(|| super::read(&source))
}

pub(super) fn frame(widget: &mut Gd<Control>, delta: f64) {
    let hooks = CROSS.own(widget);
    if let Some(value) = sample(widget, "alive_source") {
        let alive = value.booleanize();
        if hooks & 2 != 0 {
            widget.call("set_alive", &[alive.to_variant()]);
        } else if flag(&widget.clone().upcast(), "_alive") != alive {
            widget.set("_alive", &alive.to_variant());
            widget.queue_redraw();
        }
    }
    if hooks & 4 != 0 {
        widget.call("follow_aim", &[delta.to_variant()]);
    } else {
        aim(widget, delta);
    }
    if hooks & 16 != 0 {
        widget.call("ease_spread", &[delta.to_variant()]);
    } else {
        ease(widget, delta);
    }
    let end = widget.get("_hit_until_ms").to::<i64>();
    if end > 0 && Time::singleton().get_ticks_msec() as i64 >= end {
        widget.set("_hit_until_ms", &0i64.to_variant());
        widget.queue_redraw();
    }
}

pub(super) fn aim(widget: &mut Gd<Control>, delta: f64) {
    if let Some(value) = sample(widget, "aim_source") {
        let fraction = float(&value);
        if CROSS.own(widget) & 8 != 0 {
            widget.call("set_aim", &[fraction.to_variant()]);
        } else {
            let aim = if fraction.is_finite() {
                fraction.clamp(0.0, 1.0)
            } else {
                0.0
            };
            widget.set("_aim", &aim.to_variant());
        }
    }
    let hud = &widget.clone().upcast();
    let x = (num(hud, "_aim") / num(hud, "aim_hide_by").max(0.001)).clamp(0.0, 1.0);
    let target = 1.0 - x * x * (3.0 - 2.0 * x);
    let old = num(hud, "aim_opacity");
    let time = num(hud, "aim_fade_sec");
    let next = if time <= 0.0 {
        target
    } else {
        old + (target - old).clamp(-delta / time, delta / time)
    };
    widget.set("aim_opacity", &next.to_variant());
    if !godot::global::is_equal_approx(old, next) {
        widget.queue_redraw();
    }
}

pub(super) fn ease(widget: &mut Gd<Control>, delta: f64) {
    let spread = num(&widget.clone().upcast(), "_spread_degrees");
    let target = num(&widget.clone().upcast(), "_target_degrees");
    if spread <= target {
        return;
    }
    let close = num(&widget.clone().upcast(), "close_sec");
    let remaining = if close <= 0.0 {
        0.0
    } else {
        (spread - target) * (-delta / close).exp()
    };
    let next = if remaining < 0.001 {
        target
    } else {
        target + remaining
    };
    widget.set("_spread_degrees", &next.to_variant());
    widget.queue_redraw();
}

fn tint(widget: &Gd<Control>, field: &str, key: &str, default: Color) -> Color {
    let own = widget.get(field).to::<Color>();
    if own.a > 0.0 {
        own
    } else if widget
        .has_theme_color_ex(key)
        .theme_type("GSHudPiece")
        .done()
    {
        widget
            .get_theme_color_ex(key)
            .theme_type("GSHudPiece")
            .done()
    } else {
        default
    }
}

pub(super) fn draw(widget: &mut Gd<Control>) {
    let hooks = CROSS.own(widget);
    let opacity = num(&widget.clone().upcast(), "aim_opacity") as f32;
    let shown = if hooks & 32 != 0 {
        widget.call("is_shown", &[]).booleanize()
    } else {
        let hud = &widget.clone().upcast();
        !flag(hud, "suppressed")
            && opacity > 0.01
            && (flag(hud, "_alive") || !flag(hud, "hide_when_dead"))
    };
    if !shown {
        return;
    }
    let center = widget.get_size() * 0.5;
    let gap = if hooks & 64 != 0 {
        widget.call("gap_pixels", &[]).to::<f64>()
    } else {
        let hud = &widget.clone().upcast();
        let scale = num(hud, "gap_scale");
        let base = num(hud, "base_gap");
        let spread = num(hud, "_spread_degrees");
        if spread <= 0.0 || !flag(hud, "dynamic") || center.y <= 0.0 {
            base * scale
        } else {
            let focal = center.y as f64 / (num(hud, "fov_degrees").to_radians() * 0.5).tan();
            ((base + focal * spread.to_radians().tan()) * scale).min(num(hud, "max_gap"))
        }
    } as f32;
    let mut color = if widget.get("_hit_until_ms").to::<i64>() > 0 {
        tint(widget, "hit_colour", "low", Color::from_rgb(1.0, 0.34, 0.3))
    } else {
        tint(widget, "colour", "text", Color::from_rgb(0.97, 0.98, 1.0))
    };
    color.a *= opacity;
    let mut edge = tint(
        widget,
        "outline_colour",
        "ink",
        Color::from_rgba(0.0, 0.0, 0.0, 0.9),
    );
    edge.a *= 0.67 * opacity;
    let length = num(&widget.clone().upcast(), "length") as f32;
    let width = num(&widget.clone().upcast(), "thickness") as f32;
    let outline = flag(&widget.clone().upcast(), "outline");
    let arms = [Vector2::LEFT, Vector2::RIGHT, Vector2::DOWN, Vector2::UP];
    let count = if flag(&widget.clone().upcast(), "top_arm") {
        4
    } else {
        3
    };
    for (enabled, tint, thick) in [(outline, edge, width + 2.0), (true, color, width)] {
        if enabled {
            for direction in &arms[..count] {
                widget
                    .draw_line_ex(
                        center + *direction * gap,
                        center + *direction * (gap + length),
                        tint,
                    )
                    .width(thick)
                    .done();
            }
        }
    }
    let hold = num(&widget.clone().upcast(), "hold_progress") as f32;
    if hold > 0.0 {
        let radius = gap + length + 7.0;
        let start = -std::f32::consts::FRAC_PI_2;
        let circle = std::f32::consts::TAU;
        widget
            .draw_arc_ex(center, radius, 0.0, circle, 48, edge)
            .width(width + 3.0)
            .antialiased(true)
            .done();
        widget
            .draw_arc_ex(center, radius, start, start + circle * hold, 48, color)
            .width(width + 1.0)
            .antialiased(true)
            .done();
    }
    if flag(&widget.clone().upcast(), "centre_dot") {
        let radius = num(&widget.clone().upcast(), "dot_radius") as f32;
        if outline {
            widget.draw_circle(center, radius + 1.0, edge);
        }
        widget.draw_circle(center, radius, color);
    }
}
