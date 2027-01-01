use super::ink::{self, CLEAR, DEFAULT, Piece, alpha, colour, label, plate, width};
use super::paint::{i, n, on};
use crate::stock::Stock;
use godot::classes::{StyleBoxFlat, Texture2D};
use godot::prelude::*;

pub(super) static VITALS: Stock = Stock::new(
    "gs_vitals.gd",
    &[
        "footprint",
        "_plate",
        "is_low",
        "fraction",
        "number_text",
        "_pill",
        "_bar_h",
        "_armour_h",
        "_draw_streak",
        "streak_text",
    ],
);

fn pill(p: &mut Piece, rect: Rect2, tint: Color, edge: Color) {
    if VITALS.own(p) & 32 != 0 {
        p.call("_pill", vslice![rect, tint, edge]);
        return;
    }
    if rect.size.x <= 0.5 {
        return;
    }
    let mut box_ = p
        .get("_pill_box")
        .try_to::<Gd<StyleBoxFlat>>()
        .unwrap_or_else(|_| {
            let box_ = StyleBoxFlat::new_gd();
            p.set("_pill_box", &box_.to_variant());
            box_
        });
    let radius = (rect.size.x.min(rect.size.y) * 0.5) as i32;
    let border = i32::from(edge.a > 0.);
    if box_.get_bg_color() != tint {
        box_.set_bg_color(tint);
    }
    if box_.get("corner_radius_top_left").to::<i32>() != radius {
        box_.set_corner_radius_all(radius);
    }
    if border > 0 && box_.get_border_color() != edge {
        box_.set_border_color(edge);
    }
    if box_.get("border_width_top").to::<i32>() != border {
        box_.set_border_width_all(border);
    }
    p.draw_style_box(&box_, rect);
}

fn bar(p: &mut Piece, x: f32, y: f32, w: f32, h: f32, fill: f32, tint: Color) {
    pill(
        p,
        Rect2::new(Vector2::new(x, y), Vector2::new(w, h)),
        Color::from_rgba(0., 0., 0., 0.55),
        alpha(Color::WHITE, 0.14),
    );
    pill(
        p,
        Rect2::new(Vector2::new(x + 1., y + 1.), Vector2::new(fill, h - 2.)),
        tint,
        CLEAR,
    );
}

fn streak(p: &mut Piece, y: f32, w: f32) {
    if VITALS.own(p) & 256 != 0 {
        p.call("_draw_streak", vslice![y, w]);
        return;
    }
    let x = n(p, "bar_start");
    let gold = colour(p, "highlight");
    let count = i(p, "streak");
    let tint = if count > 0 {
        gold
    } else {
        alpha(colour(p, "dim"), 0.6)
    };
    let side = 22. * (1. + 0.35 * (1. - n(p, "_since_streak") / 0.3).max(0.));
    let center = Vector2::new(x - 18., y + 12.);
    let rect = Rect2::new(center - Vector2::ONE * side * 0.5, Vector2::ONE * side);
    if let Ok(icon) = p.get("streak_icon").try_to::<Gd<Texture2D>>() {
        p.draw_texture_rect_ex(&icon, rect.grow(1.5), false)
            .modulate(Color::from_rgba(0.1, 0.05, 0., 0.6))
            .done();
        p.draw_texture_rect_ex(&icon, rect, false)
            .modulate(tint)
            .done();
    } else {
        p.draw_circle(center + Vector2::new(0., 2.), side * 0.32, tint);
        p.draw_colored_polygon(
            &PackedVector2Array::from([
                center + Vector2::new(-side * 0.3, 2.),
                center + Vector2::new(0., -side * 0.5),
                center + Vector2::new(side * 0.3, 2.),
            ]),
            tint,
        );
    }
    let words = if VITALS.own(p) & 512 != 0 {
        p.call("streak_text", &[]).to()
    } else {
        p.get("streak_format")
            .evaluate(&count.to_variant(), godot::builtin::VariantOperator::MODULO)
            .unwrap_or_default()
            .stringify()
    };
    label(p, Vector2::new(x, y + 12.), &words, 15, tint, 5);
    bar(p, x, y + 17., w, 7., (w - 2.) * n(p, "_shown_streak"), gold);
}

pub(super) fn vitals(p: &mut Piece, draw: bool) -> Rect2 {
    let hooks = VITALS.own(p);
    let status = p.get("status").to::<GString>();
    let words = if hooks & 16 != 0 {
        p.call("number_text", &[]).to()
    } else if status.is_empty() {
        GString::from(&(n(p, "health").ceil() as i64).to_string())
    } else {
        status.clone()
    };
    let armour = n(p, "armour");
    let has_streak = i(p, "streak_full") > 0;
    let end = n(p, "bar_end");
    let mut height = if armour > 0. { 72. } else { 56. };
    if has_streak {
        height += 32.;
    }
    let rect = if hooks & 2 != 0 {
        p.call("_plate", &[]).to()
    } else {
        Rect2::new(
            Vector2::ZERO,
            Vector2::new(end + 22. + width(p, &words, 30), height),
        )
    };
    if !draw {
        return rect;
    }
    let low = if hooks & 4 != 0 {
        p.call("is_low", &[]).booleanize()
    } else {
        let frac = if hooks & 8 != 0 {
            p.call("fraction", &[]).to::<f64>() as f32
        } else {
            (n(p, "health") / n(p, "max_health")).clamp(0., 1.)
        };
        frac <= n(p, "low_fraction")
    };
    let text = colour(p, "text");
    let warning = colour(p, "low");
    plate(p, rect, DEFAULT, 12, DEFAULT, 1);
    let slim = on(p, "slim");
    let x = n(p, "bar_start");
    let w = end - x;
    let y = if slim { 18. } else { 14. };
    let h = if hooks & 64 != 0 {
        p.call("_bar_h", &[]).to::<f64>() as f32
    } else {
        n(p, if slim { "slim_height" } else { "bar_height" })
    };
    if on(p, "show_cross") {
        let center = Vector2::new(x - 18., y + h * 0.5);
        let mark = if low { warning } else { colour(p, "good") };
        p.draw_circle(center, 11., Color::from_rgba(0., 0., 0., 0.45));
        for half in [Vector2::new(2., 6.), Vector2::new(6., 2.)] {
            p.draw_rect(Rect2::new(center - half, half * 2.), mark);
        }
    }
    let fill = (w - 2.) * n(p, "_shown");
    let body = if low {
        warning
    } else {
        ink::themed(p, "fill_colour", "accent")
    };
    bar(p, x, y, w, h, fill, body);
    let bonus = n(p, "bonus");
    if bonus > 0. {
        let extra = ((w - 2.) * (bonus / n(p, "max_health")).clamp(0., 1.)).min(w - 2. - fill);
        if extra > 1. {
            pill(
                p,
                Rect2::new(
                    Vector2::new(x + 1. + fill, y + 1.),
                    Vector2::new(extra, h - 2.),
                ),
                ink::themed(p, "bonus_colour", "dim"),
                CLEAR,
            );
        }
    }
    if !slim {
        if fill > 6. {
            pill(
                p,
                Rect2::new(
                    Vector2::new(x + 4., y + 3.),
                    Vector2::new(fill - 6., h * 0.28),
                ),
                alpha(Color::WHITE, 0.22),
                CLEAR,
            );
        }
        for q in 1..4 {
            let at = x + w * 0.25 * q as f32;
            p.draw_line_ex(
                Vector2::new(at, y + 3.),
                Vector2::new(at, y + h - 3.),
                Color::from_rgba(0., 0., 0., 0.4),
            )
            .width(1.)
            .done();
        }
    }
    label(
        p,
        Vector2::new(end + 10., 40.),
        &words,
        30,
        if low || !status.is_empty() {
            warning
        } else {
            text
        },
        6,
    );
    let mut next = y + h + 6.;
    if armour > 0. {
        let h = if hooks & 128 != 0 {
            p.call("_armour_h", &[]).to::<f64>() as f32
        } else {
            n(
                p,
                if slim {
                    "slim_armour_height"
                } else {
                    "armour_height"
                },
            )
        };
        let fill = ink::themed(p, "armour_colour", "highlight");
        pill(
            p,
            Rect2::new(Vector2::new(x, next), Vector2::new(w, h)),
            Color::from_rgba(0., 0., 0., 0.45),
            CLEAR,
        );
        pill(
            p,
            Rect2::new(
                Vector2::new(x + 1., next + 1.),
                Vector2::new((w - 2.) * n(p, "_shown_armour"), h - 2.),
            ),
            fill,
            CLEAR,
        );
        let tone = if text.luminance() >= 0.5 {
            fill.lightened(0.3)
        } else {
            fill.darkened(0.35)
        };
        label(
            p,
            Vector2::new(end + 10., 62.),
            &GString::from(&(armour.ceil() as i64).to_string()),
            16,
            tone,
            4,
        );
        next += h + 8.;
    }
    if has_streak {
        streak(p, next + 2., w);
    }
    rect
}
