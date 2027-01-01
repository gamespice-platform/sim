use super::ink::{self, CLEAR, DEFAULT, Piece, alpha, colour, label, plate, text, width};
use super::paint::{i, n, on};
use crate::stock::Stock;
use godot::classes::{Texture2D, canvas_item::TextureFilter};
use godot::global::HorizontalAlignment;
use godot::prelude::*;

const CENTER: HorizontalAlignment = HorizontalAlignment::CENTER;
const RIGHT: HorizontalAlignment = HorizontalAlignment::RIGHT;

pub(super) static SLOTS: Stock = Stock::new(
    "gs_loadout_bar.gd",
    &[
        "footprint",
        "_stack_backdrop",
        "_draw_slot",
        "_draw_stack",
        "_draw_buttons",
        "_draw_button",
        "_draw_weight",
        "_stack_plate",
        "_used_rect",
        "_accented",
        "_row_width",
        "_stack_footprint",
        "_buttons_footprint",
        "_buttons_width",
        "weight_text",
        "pack_text",
    ],
);
static FC: Stock =
    Stock::inner("res://game/fc_hud_glance.gd", "WeaponSlots", &["_stack_backdrop"]);

fn word(slot: &VarDictionary, key: &str) -> GString {
    slot.get(key).map_or_else(GString::new, |v| v.stringify())
}
fn number(slot: &VarDictionary, key: &str) -> f32 {
    slot.get(key)
        .map_or(0., |v| crate::game_frame::float(&v) as f32)
}
fn enabled(slot: &VarDictionary, key: &str) -> bool {
    slot.get(key).is_some_and(|v| v.booleanize())
}
fn accent(p: &Piece, slot: &VarDictionary) -> Color {
    slot.get("accent")
        .map_or_else(|| colour(p, "highlight"), |v| v.to())
}
fn key_width(p: &Piece, key: &GString) -> f32 {
    if key.is_empty() {
        0.
    } else {
        (width(p, key, 12) + 12.).max(22.)
    }
}

fn weight(p: &mut Piece, rect: Rect2) {
    if SLOTS.own(p) & 64 != 0 {
        p.call("_draw_weight", vslice![rect]);
        return;
    }
    let carried = n(p, "_carried");
    let limit = n(p, "_limit");
    let share = carried / limit;
    let tone = colour(
        p,
        if share > 1. {
            "low"
        } else if share > 0.8 {
            "highlight"
        } else {
            "good"
        },
    );
    plate(
        p,
        Rect2::new(
            rect.position - Vector2::new(6., 4.),
            rect.size + Vector2::new(12., 8.),
        ),
        alpha(colour(p, "shade"), 0.62),
        7,
        CLEAR,
        0,
    );
    let at = rect.position + Vector2::new(0., 12.);
    let dim = colour(p, "dim");
    label(p, at, &GString::from("WEIGHT"), 12, dim, 4);
    let words = if SLOTS.own(p) & 16384 != 0 {
        p.call("weight_text", &[]).to()
    } else {
        GString::from(&format!("{carried:.1} / {limit:.1}"))
    };
    label(p, at + Vector2::new(62., 0.), &words, 13, tone, 4);
    let pack = if SLOTS.own(p) & 32768 != 0 {
        p.call("pack_text", &[]).to()
    } else if i(p, "_pack_max") > 0 {
        GString::from(&format!("PACK SLOTS {}", i(p, "_pack")))
    } else {
        GString::new()
    };
    if !pack.is_empty() {
        text(p, at, &pack, 12, dim, RIGHT, rect.size.x, 4, false);
    }
    let bar = Rect2::new(
        rect.position + Vector2::new(0., rect.size.y - 6.),
        Vector2::new(rect.size.x, 6.),
    );
    plate(p, bar, colour(p, "track"), 3, CLEAR, 0);
    let fill = bar.size.x * n(p, "_shown_share").clamp(0., 1.);
    if fill >= 3. {
        plate(
            p,
            Rect2::new(bar.position, Vector2::new(fill, 6.)),
            tone,
            3,
            CLEAR,
            0,
        );
    }
}

fn used(p: &mut Piece, icon: &Gd<Texture2D>) -> Rect2 {
    if SLOTS.own(p) & 256 != 0 {
        return p.call("_used_rect", vslice![*icon]).to();
    }
    if icon.is_class("ViewportTexture") {
        return Rect2::new(Vector2::ZERO, icon.get_size());
    }
    let id = icon.instance_id().to_i64();
    let mut cache = p.get("_used").to::<VarDictionary>();
    if let Some(rect) = cache.get(id) {
        return rect.to();
    }
    if let Some(image) = icon.get_image()
        && !image.is_empty()
        && !image.is_compressed()
    {
        let box_ = image.get_used_rect();
        if box_.size.x > 0 && box_.size.y > 0 {
            let rect = Rect2::new(
                Vector2::new(box_.position.x as f32, box_.position.y as f32),
                Vector2::new(box_.size.x as f32, box_.size.y as f32),
            );
            cache.set(id, rect);
            return rect;
        }
    }
    Rect2::new(Vector2::ZERO, icon.get_size())
}

fn glyph(p: &mut Piece, kind: &str, box_: Rect2, opacity: f32) {
    let size = box_.size.x.min(box_.size.y);
    let center = box_.position + box_.size * 0.5;
    let start = center - Vector2::ONE * size * 0.5;
    let red = Color::from_rgba(0.84, 0.1, 0.12, opacity);
    let white = Color::from_rgba(0.97, 0.97, 0.98, opacity);
    let ink = Color::from_rgba(0.1, 0.12, 0.16, opacity);
    if kind == "medkit" {
        let body = Rect2::new(
            start + Vector2::new(0., size * 0.18),
            Vector2::new(size, size * 0.82),
        );
        let handle = Rect2::new(
            start + Vector2::new(size * 0.32, 0.),
            Vector2::new(size * 0.36, size * 0.18 + 1.),
        );
        for (rect, tint) in [(body, red), (handle, red.darkened(0.25))] {
            p.draw_rect(rect.grow(1.5), ink);
            p.draw_rect(rect, tint);
        }
        let arm = body.size.y * 0.5;
        let thick = (body.size.y * 0.2).max(2.);
        for size in [Vector2::new(arm, thick), Vector2::new(thick, arm)] {
            p.draw_rect(
                Rect2::new(body.position + (body.size - size) * 0.5, size),
                white,
            );
        }
    } else {
        let r = size * 0.17;
        let offset = Vector2::new(1., -1.).normalized() * size * 0.24;
        let a = center - offset;
        let b = center + offset;
        p.draw_line_ex(a, b, ink).width(r * 2. + 3.).done();
        for (at, tint) in [(a, red), (b, white)] {
            p.draw_circle(at, r + 1.5, ink);
            p.draw_line_ex(at, center, tint).width(r * 2.).done();
            p.draw_circle(at, r, tint);
        }
    }
}

fn row(p: &mut Piece, slot: &VarDictionary, mut rect: Rect2, mut lift: f32, any_fill: bool) {
    if SLOTS.own(p) & 4 != 0 {
        p.call("_draw_slot", vslice![*slot, rect, lift]);
        return;
    }
    let opacity = if enabled(slot, "empty") { 0.4 } else { 1. };
    let accent = accent(p, slot);
    let filling = number(slot, "fill");
    if !(if SLOTS.own(p) & 512 != 0 {
        p.call("_accented", vslice![*slot]).booleanize()
    } else {
        !any_fill || filling > 0.
    }) {
        lift = 0.;
    }
    rect.position.y -= 5. * lift;
    let bg = colour(p, "plate").lightened(0.1);
    let bg = bg.lerp(alpha(bg.lerp(accent, 0.22), 0.94), lift as f64 * 0.7);
    let edge = colour(p, "plate_edge").lerp(accent, lift as f64);
    plate(
        p,
        rect,
        alpha(bg, bg.a * (0.6 + 0.4 * opacity)),
        9,
        edge,
        if lift > 0.5 { 2 } else { 1 },
    );
    let key = word(slot, "key");
    if !key.is_empty() {
        ink::keycap(p, rect.position + Vector2::new(7., 14.), &key, 11, opacity);
    }
    let icon = slot
        .get("icon")
        .and_then(|v| v.try_to::<Gd<Texture2D>>().ok());
    let kind = word(slot, "glyph").to_string();
    let picture = Rect2::new(
        rect.position + Vector2::new(8., 7.),
        rect.size - Vector2::new(16., 29.),
    );
    let known = matches!(kind.as_str(), "medkit" | "pills");
    if icon.is_some() || known {
        plate(
            p,
            picture.grow(2.),
            Color::from_rgba(0.82, 0.88, 0.95, 0.26 * opacity),
            6,
            CLEAR,
            0,
        );
    }
    if let Some(icon) = icon {
        let used = used(p, &icon);
        let size = used.size * (picture.size.x / used.size.x).min(picture.size.y / used.size.y);
        let at = Rect2::new(picture.position + (picture.size - size) * 0.5, size);
        let rim = Color::from_rgba(0.86, 0.92, 1., 0.55 * opacity);
        for offset in [Vector2::LEFT, Vector2::RIGHT, Vector2::UP, Vector2::DOWN] {
            p.call(
                "draw_texture_rect_region",
                vslice![
                    icon,
                    Rect2::new(at.position + offset * 1.5, size),
                    used,
                    rim
                ],
            );
        }
        p.call(
            "draw_texture_rect_region",
            vslice![
                icon,
                at,
                used,
                alpha(Color::WHITE, opacity * (0.8 + 0.2 * lift))
            ],
        );
    } else if known {
        glyph(p, &kind, picture, opacity);
    } else {
        text(
            p,
            picture.position + Vector2::new(0., picture.size.y * 0.5 + 5.),
            &word(slot, "name"),
            14,
            alpha(colour(p, "text"), opacity),
            CENTER,
            picture.size.x,
            4,
            false,
        );
    }
    if filling > 0. {
        let at = rect.position + Vector2::new(8., rect.size.y - 5.);
        let size = Vector2::new(rect.size.x - 16., 3.);
        let track = colour(p, "track");
        p.draw_rect(Rect2::new(at, size), track);
        p.draw_rect(
            Rect2::new(at, Vector2::new(size.x * filling.min(1.), 3.)),
            accent,
        );
    } else {
        let words = word(slot, "text");
        if !words.is_empty() {
            let tone = if enabled(slot, "low") {
                colour(p, "low")
            } else {
                colour(p, "text").lerp(colour(p, "dim"), 1. - lift as f64)
            };
            text(
                p,
                rect.position + Vector2::new(0., rect.size.y - 8.),
                &words,
                13,
                alpha(tone, opacity),
                CENTER,
                rect.size.x,
                4,
                false,
            );
        }
    }
}

fn button(p: &mut Piece, slot: &VarDictionary, rect: Rect2) {
    if SLOTS.own(p) & 32 != 0 {
        p.call("_draw_button", vslice![rect, *slot]);
        return;
    }
    let left = number(slot, "left");
    let ready = left <= 0.;
    let active = enabled(slot, "active");
    let bright = ((ink::constant(p, "team_fill", 38) as f64 - 38.) / 62.).clamp(0., 1.);
    let fill = if ready {
        Color::from_rgba(0.11, 0.16, 0.26, 0.92)
            .lerp(Color::from_rgba(0.2, 0.55, 0.95, 0.88), bright)
    } else {
        Color::from_rgba(0.04, 0.05, 0.08, 0.86)
            .lerp(Color::from_rgba(0.16, 0.2, 0.3, 0.85), bright)
    };
    let tone = colour(p, "text");
    let border = if bright < 0.5 {
        if ready { 0.7 } else { 0.22 }
    } else if ready {
        0.55
    } else {
        0.25
    };
    let edge = if active {
        colour(p, "highlight")
    } else {
        alpha(tone, border)
    };
    plate(
        p,
        Rect2::new(rect.position + Vector2::new(0., 3.), rect.size),
        Color::from_rgba(0., 0., 0., 0.4),
        10,
        CLEAR,
        0,
    );
    plate(p, rect, fill, 10, edge, if active { 3 } else { 2 });
    let light = if ready {
        0.06 + 0.08 * bright as f32
    } else {
        0.04
    };
    plate(
        p,
        Rect2::new(
            rect.position + Vector2::ONE * 3.,
            Vector2::new(50., 56. * 0.42),
        ),
        alpha(Color::WHITE, light),
        8,
        CLEAR,
        0,
    );
    let center = rect.position + rect.size * 0.5;
    if let Some(icon) = slot
        .get("icon")
        .and_then(|v| v.try_to::<Gd<Texture2D>>().ok())
    {
        let size = Vector2::ONE * (56. * 0.62);
        p.draw_texture_rect_ex(&icon, Rect2::new(center - size * 0.5, size), false)
            .modulate(alpha(Color::WHITE, if ready { 1. } else { 0.45 }))
            .done();
    } else {
        let name = GString::from(
            &word(slot, "name")
                .to_string()
                .chars()
                .take(5)
                .collect::<String>()
                .to_uppercase(),
        );
        text(
            p,
            rect.position + Vector2::new(0., 33.),
            &name,
            12,
            tone,
            CENTER,
            56.,
            3,
            false,
        );
    }
    if !ready {
        // A row without a total counts down over one second.
        let total = slot
            .get("total")
            .map_or(1.0, |_| number(slot, "total"))
            .max(0.001);
        plate(
            p,
            Rect2::new(
                rect.position,
                Vector2::new(56., 56. * (left / total).clamp(0., 1.)),
            ),
            Color::from_rgba(0., 0., 0.02, 0.5),
            10,
            CLEAR,
            0,
        );
        let words = if left < 10. {
            format!("{left:.1}")
        } else {
            (left as i64).to_string()
        };
        text(
            p,
            rect.position + Vector2::new(0., 36.),
            &GString::from(&words),
            20,
            tone,
            CENTER,
            56.,
            5,
            false,
        );
    }
    let max = number(slot, "pips_max") as i32;
    let count = number(slot, "pips") as i32;
    for index in 0..max {
        let at = Vector2::new(
            center.x + 16. * index as f32 - 8. * (max - 1) as f32,
            rect.position.y - 9.,
        );
        p.draw_circle(at, 5., Color::from_rgba(0., 0., 0., 0.55));
        let highlight = if index < count {
                colour(p, "highlight")
            } else {
                alpha(Color::WHITE, 0.25)
            };
        p.draw_circle(
            at,
            3.8,
            highlight,
        );
    }
    let key = word(slot, "key");
    if !key.is_empty() {
        ink::keycap(
            p,
            Vector2::new(center.x - key_width(p, &key) * 0.5, rect.position.y + 58.),
            &key,
            12,
            1.,
        );
    }
}

fn style(p: &Piece) -> Option<Gd<Object>> {
    if !FC.extends(p) || !p.has_method("weapon_slot_layout") {
        return None;
    }
    let class = crate::game_frame::obj(&p.clone().upcast(), "FcWeaponIcons")?;
    crate::game_frame::obj(&class, "shared")
}

fn halo(p: &mut Piece, slot: &VarDictionary, at: Vector2, height: f32, opacity: f32) {
    let Some(mut style) = style(p) else {
        if SLOTS.own(p) & 2 != 0 {
            p.call("_stack_backdrop", vslice![*slot, at, height, opacity, 90.]);
        }
        return;
    };
    if style.get("style").stringify() != "pixel" {
        return;
    }
    let Some(mut set) = crate::game_frame::obj(&style, "_set") else {
        return;
    };
    let tint = alpha(Color::WHITE, 0.9);
    let id = slot.at("id");
    let tag = StringName::default();
    let key = varray![&id, &tag, tint, &set.get("profile")];
    let cached = set.get("_flat_cache").to::<VarDictionary>().get(&key);
    let Some(icon) = cached
        .unwrap_or_else(|| set.call("silhouette_for", vslice![id, tag, tint]))
        .try_to::<Gd<Texture2D>>()
        .ok()
    else {
        return;
    };
    let src = icon.get_size();
    let w = (src.x * height / src.y.max(1.)).min(90.);
    let h = w * src.y / src.x.max(1.);
    for d in [Vector2::LEFT, Vector2::RIGHT, Vector2::UP, Vector2::DOWN] {
        p.draw_texture_rect_ex(
            &icon,
            Rect2::new(at + d - Vector2::new(0., h * 0.5), Vector2::new(w, h)),
            false,
        )
        .modulate(alpha(Color::WHITE, opacity * 0.55))
        .done();
    }
}

fn stack(p: &mut Piece, slot: &VarDictionary, rect: Rect2) {
    let on = enabled(slot, "selected");
    let opacity = if on { 1. } else { 0.72 };
    let edge = if on {
        alpha(accent(p, slot), 0.85)
    } else {
        alpha(colour(p, "plate_edge"), 0.1)
    };
    plate(
        p,
        rect,
        alpha(colour(p, "plate"), if on { 0.8 } else { 0.6 }),
        7,
        edge,
        if on { 2 } else { 1 },
    );
    let key = word(slot, "key");
    let x = rect.position.x + rect.size.x - 4. - key_width(p, &key);
    let y = rect.position.y + rect.size.y * 0.5;
    if !key.is_empty() {
        ink::keycap(p, Vector2::new(x, y), &key, 12, opacity);
    }
    if let Some(icon) = slot
        .get("icon")
        .and_then(|v| v.try_to::<Gd<Texture2D>>().ok())
    {
        let height = rect.size.y.min(if on { 26. } else { 20. }) - 2.;
        let dim = icon.get_size();
        let w = (dim.x * height / dim.y.max(1.)).min(90.);
        let h = w * dim.y / dim.x.max(1.);
        let at = Vector2::new(x - 10. - w, y);
        halo(p, slot, at, height, opacity);
        let image = Rect2::new(at - Vector2::new(0., h * 0.5), Vector2::new(w, h));
        p.draw_texture_rect_ex(
            &icon,
            Rect2::new(image.position + Vector2::ONE * 1.5, image.size),
            false,
        )
        .modulate(Color::from_rgba(0., 0., 0., 0.55 * opacity))
        .done();
        p.draw_texture_rect_ex(&icon, image, false)
            .modulate(alpha(Color::WHITE, opacity))
            .done();
    } else {
        text(
            p,
            Vector2::new(rect.position.x, y + 5.),
            &word(slot, "name"),
            13,
            alpha(colour(p, "text"), opacity),
            RIGHT,
            x - 10. - rect.position.x,
            4,
            false,
        );
    }
}

pub(super) fn slots(p: &mut Piece, draw: bool) -> Rect2 {
    let slots = p.get("_slots").to::<VarArray>();
    let hooks = SLOTS.own(p);
    let size = p.get_size();
    let layout = i(p, "layout_kind");
    if slots.is_empty() && (layout != 0 || !on(p, "_weight_on")) {
        return Rect2::default();
    }
    if layout == 1 {
        if draw && hooks & 8 != 0 {
            p.call("_draw_stack", &[]);
            return Rect2::default();
        }
        if !draw && hooks & 2048 != 0 {
            return p.call("_stack_footprint", &[]).to();
        }
        if draw && let Some(style) = style(p) {
            let filter = if style.get("style").stringify() == "silhouette" {
                TextureFilter::PARENT_NODE
            } else {
                TextureFilter::NEAREST
            };
            if p.get_texture_filter() != filter {
                p.set_texture_filter(filter);
            }
        }
        let mut area = Rect2::default();
        let pitch = n(p, "stack_pitch");
        let foot = n(p, "stack_foot");
        for (index, raw) in slots.iter_shared().enumerate() {
            let row = raw.to::<VarDictionary>();
            let w = 116. + key_width(p, &word(&row, "key"));
            let y = size.y - foot - (slots.len() - 1 - index) as f32 * pitch;
            let h = pitch - 6.;
            let rect = if hooks & 128 != 0 {
                p.call("_stack_plate", vslice![row, index as i64]).to()
            } else {
                Rect2::new(
                    Vector2::new(size.x + 4. - w, y - h * 0.5),
                    Vector2::new(w, h),
                )
            };
            area = if index == 0 { rect } else { area.merge(rect) };
            if draw {
                stack(p, &row, rect);
            }
        }
        return area;
    }
    if layout == 2 {
        if draw && hooks & 16 != 0 {
            p.call("_draw_buttons", &[]);
            return Rect2::default();
        }
        if !draw && hooks & 4096 != 0 {
            return p.call("_buttons_footprint", &[]).to();
        }
        let w = if hooks & 8192 != 0 {
            p.call("_buttons_width", &[]).to::<f64>() as f32
        } else {
            slots.len() as f32 * 70. - 14.
        };
        let x = (size.x - w) * 0.5;
        if draw {
            for (index, row) in slots.iter_shared().enumerate() {
                button(
                    p,
                    &row.to(),
                    Rect2::new(Vector2::new(x + 70. * index as f32, 0.), Vector2::ONE * 56.),
                );
            }
        }
        return Rect2::new(Vector2::new(x, -14.), Vector2::new(w, 96.));
    }
    let width = if hooks & 1024 != 0 {
        p.call("_row_width", &[]).to::<f64>() as f32
    } else {
        slots.len().max(1) as f32 * 112. - 8.
    };
    let x = size.x - width;
    let top = if on(p, "_weight_on") { 0. } else { 30. };
    if draw {
        if top == 0. {
            weight(p, Rect2::new(Vector2::new(x, 0.), Vector2::new(width, 22.)));
        }
        let lift = p.get("_lift").to::<Array<f64>>();
        let any = slots.iter_shared().any(|v| number(&v.to(), "fill") > 0.);
        for (index, raw) in slots.iter_shared().enumerate() {
            let rect = Rect2::new(
                Vector2::new(x + 112. * index as f32, size.y - 66.),
                Vector2::new(104., 66.),
            );
            row(
                p,
                &raw.to(),
                rect,
                lift.get(index).unwrap_or_default() as f32,
                any,
            );
        }
    }
    Rect2::new(Vector2::new(x, top), Vector2::new(width, size.y - top))
}
