use super::ink::{self, DEFAULT, Piece, alpha, colour, label, plate, text, width};
use super::paint::{i, n, on};
use crate::stock::Stock;
use godot::global::HorizontalAlignment;
use godot::prelude::*;

const CENTER: HorizontalAlignment = HorizontalAlignment::CENTER;
const RIGHT: HorizontalAlignment = HorizontalAlignment::RIGHT;

pub(super) static PROMPT: Stock = Stock::new("gs_key_prompt.gd", &["footprint", "_total"]);
pub(super) static HINT: Stock = Stock::new("gs_key_hints.gd", &["footprint", "_row_width"]);
pub(super) static STATUS: Stock = Stock::new(
    "gs_status_lines.gd",
    &["footprint", "_row_width", "_text_of"],
);
pub(super) static TOUCH: Stock =
    Stock::new("gs_touch_buttons.gd", &["footprint", "_centre", "is_held"]);

fn cap_width(p: &Piece, key: &GString, size: i32) -> f32 {
    (width(p, key, size) + 12.).max(size as f32 + 10.)
}

pub(super) fn prompt(p: &mut Piece, draw: bool) -> Rect2 {
    let words = p.get("words").to::<GString>();
    if words.is_empty() {
        return Rect2::default();
    }
    let key = p.get("key").to::<GString>();
    let size = i(p, "font_size") as i32;
    let body = width(p, &words, size);
    let total = if PROMPT.own(p) & 2 != 0 {
        p.call("_total", &[]).to::<f64>() as f32
    } else {
        body + if key.is_empty() {
            0.
        } else {
            cap_width(p, &key, size - 4) + 10.
        }
    };
    let h = size as f32 + 17.;
    let x = (p.get_size().x - total) * 0.5;
    let box_ = Rect2::new(Vector2::new(x - 12., 0.), Vector2::new(total + 24., h));
    if draw {
        plate(p, box_, DEFAULT, 8, DEFAULT, 1);
        label(
            p,
            Vector2::new(x, h * 0.5 + size as f32 * 0.36),
            &words,
            size,
            colour(p, "text"),
            4,
        );
        if !key.is_empty() {
            ink::keycap(p, Vector2::new(x + body + 10., h * 0.5), &key, size - 4, 1.);
        }
    }
    box_
}

pub(super) fn hints(p: &mut Piece, draw: bool) -> Rect2 {
    let rows = p.get("rows").to::<godot::builtin::AnyArray>();
    if rows.is_empty() {
        return Rect2::default();
    }
    let size = i(p, "font_size") as i32;
    let right = on(p, "align_right");
    let h = n(p, "row_height");
    let mut w = 0.0f32;
    let mut y = h * 0.5;
    for value in rows.iter_shared() {
        let row = value.to::<godot::builtin::AnyArray>();
        let words = row.at(0).stringify();
        let key = row.at(1).stringify();
        let row_width = if HINT.own(p) & 2 != 0 {
            p.call("_row_width", vslice![value]).to::<f64>() as f32
        } else {
            cap_width(p, &key, size - 4) + 8. + width(p, &words, size)
        };
        w = w.max(row_width);
        if draw {
            let x = if right {
                p.get_size().x - row_width
            } else {
                0.
            };
            let cap = ink::keycap(p, Vector2::new(x, y), &key, size - 4, 1.);
            label(
                p,
                Vector2::new(x + cap + 8., y + size as f32 * 0.38),
                &words,
                size,
                colour(p, "text"),
                5,
            );
        }
        y += h;
    }
    Rect2::new(
        Vector2::new(if right { p.get_size().x - w } else { 0. }, 0.),
        Vector2::new(w, rows.len() as f32 * h),
    )
}

pub(super) fn lines(p: &mut Piece, draw: bool) -> Rect2 {
    let rows = p.get("rows").to::<godot::builtin::AnyArray>();
    if rows.is_empty() {
        return Rect2::default();
    }
    let size = i(p, "font_size") as i32;
    let right = on(p, "align_right");
    let h = n(p, "row_height");
    let pad = if on(p, "show_plate") { 8. } else { 0. };
    let mut w = 0.0f32;
    let key = p.get("colour_key").stringify().to_string();
    let mut entries = Vec::new();
    for value in rows.iter_shared() {
        let row = value.try_to::<VarDictionary>().ok();
        let words = if STATUS.own(p) & 4 != 0 {
            p.call("_text_of", vslice![value]).to()
        } else if let Some(dict) = &row {
            dict.get("text")
                .map_or_else(GString::new, |v| v.stringify())
        } else {
            value.stringify()
        };
        let row_width = if STATUS.own(p) & 2 != 0 {
            p.call("_row_width", vslice![value]).to::<f64>() as f32
        } else {
            width(p, &words, size)
        };
        w = w.max(row_width);
        if draw {
            let tint = row
                .and_then(|d| d.get("colour"))
                .map_or_else(|| colour(p, &key), |v| v.to());
            entries.push((words, tint));
        }
    }
    w += pad * 2.;
    let rect = Rect2::new(
        Vector2::new(if right { p.get_size().x - w } else { 0. }, 0.),
        Vector2::new(w, h * rows.len() as f32),
    );
    if !draw {
        return rect;
    }
    if pad > 0. {
        plate(p, rect, DEFAULT, 7, DEFAULT, 1);
    }
    let mut y = h * 0.5 + size as f32 * 0.38;
    for (words, fill) in entries {
        if right {
            text(
                p,
                Vector2::new(0., y),
                &words,
                size,
                fill,
                RIGHT,
                p.get_size().x - pad,
                5,
                false,
            );
        } else {
            label(p, Vector2::new(pad, y), &words, size, fill, 5);
        }
        y += h;
    }
    rect
}

pub(super) fn touch(p: &mut Piece, draw: bool) -> Rect2 {
    let mut rect = Rect2::default();
    let scale = n(p, "button_scale");
    let fingers = p.get("_fingers").to::<VarDictionary>();
    let hooks = TOUCH.own(p);
    for button in p.get("_buttons").to::<Array<VarDictionary>>().iter_shared() {
        let id = button.at("id");
        let c = if hooks & 2 != 0 && !super::touch::native_centre(p) {
            p.call("_centre", vslice![button]).to::<Vector2>()
        } else {
            super::touch::centre(p, &button)
        };
        let r = crate::game_frame::float(&button.at("radius")) as f32 * scale;
        let box_ = Rect2::new(c - Vector2::ONE * r, Vector2::ONE * r * 2.);
        rect = if rect.has_area() {
            rect.merge(box_)
        } else {
            box_
        };
        if !draw {
            continue;
        }
        let held = if hooks & 4 != 0 {
            p.call("is_held", vslice![id]).booleanize()
        } else {
            fingers.values_array().iter_shared().any(|v| v == id)
        };
        let bg = colour(p, "plate");
        p.draw_circle(
            c,
            r,
            alpha(
                bg,
                if held {
                    (bg.a + 0.25).min(1.)
                } else {
                    bg.a * 0.8
                },
            ),
        );
        let edge = colour(p, if held { "text" } else { "plate_edge" });
        p.draw_arc_ex(c, r - 1., 0., std::f32::consts::TAU, 48, edge)
            .width(if held { 3. } else { 2. })
            .antialiased(true)
            .done();
        let size = (r * 0.38).clamp(11., 24.) as i32;
        text(
            p,
            Vector2::new(c.x - r, c.y + size as f32 * 0.36),
            &button.at("label").stringify(),
            size,
            colour(p, "text"),
            CENTER,
            r * 2.,
            4,
            false,
        );
    }
    rect
}
