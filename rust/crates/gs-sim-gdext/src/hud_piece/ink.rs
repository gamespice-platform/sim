//! Shared native HUD drawing. The theme, the font and the style boxes are
//! owned by the original control, so a style change affects the next redraw.
use crate::stock::Stock;
use godot::classes::{Control, Font, FontVariation, StyleBoxFlat, ThemeDb};
use godot::global::HorizontalAlignment;
use godot::prelude::*;

pub(super) type Piece = Gd<Control>;
pub(super) const CLEAR: Color = Color::from_rgba(0., 0., 0., 0.);
pub(super) const DEFAULT: Color = Color::from_rgba(0., 0., 0., -1.);
const THEME: &str = "GSHudPiece";
static PIECE: Stock = Stock::new(
    "gs_hud_piece.gd",
    &[
        "colour",
        "font",
        "text_width",
        "ink_text",
        "ink_plate",
        "_theme_font",
        "_theme_font_walk",
    ],
);

pub(super) fn alpha(mut value: Color, a: f32) -> Color {
    value.a = a;
    value
}

pub(crate) fn theme(piece: &Piece, key: &str) -> Color {
    if piece.has_theme_color_ex(key).theme_type(THEME).done() {
        return piece.get_theme_color_ex(key).theme_type(THEME).done();
    }
    match key {
        "plate" => Color::from_rgba(0.025, 0.03, 0.05, 0.74),
        "plate_edge" => Color::from_rgba(1., 1., 1., 0.12),
        "text" => Color::from_rgb(0.97, 0.98, 1.),
        "dim" => Color::from_rgb(0.72, 0.76, 0.84),
        "low" => Color::from_rgb(1., 0.34, 0.3),
        "good" => Color::from_rgb(0.42, 0.9, 0.55),
        "highlight" => Color::from_rgb(1., 0.8, 0.22),
        "ink" => Color::from_rgba(0., 0., 0., 0.9),
        "keycap" => Color::from_rgba(0.13, 0.15, 0.2, 0.96),
        "keycap_text" => Color::from_rgb(0.95, 0.96, 0.99),
        "keycap_edge" => Color::from_rgba(1., 1., 1., 0.3),
        "accent" => Color::from_rgb(0.36, 0.78, 1.),
        "faint" => Color::from_rgb(0.42, 0.47, 0.55),
        "track" => Color::from_rgba(0., 0., 0., 0.45),
        "shade" => Color::from_rgba(0., 0., 0.05, 0.45),
        "field" => Color::from_rgba(0., 0., 0., 0.28),
        "strip" => CLEAR,
        _ => Color::WHITE,
    }
}

pub(super) fn colour(piece: &Piece, key: &str) -> Color {
    let name = StringName::from(key);
    if PIECE.own(piece) & 1 != 0 {
        return piece.clone().call("colour", vslice![name]).to();
    }
    let mut cache = piece.get("_colours").to::<Dictionary<StringName, Color>>();
    if let Some(value) = cache.get(&name) {
        return value;
    }
    let value = theme(piece, key);
    if piece.is_inside_tree() {
        cache.set(&name, value);
    }
    value
}

pub(crate) fn themed(piece: &Piece, field: &str, key: &str) -> Color {
    let own = piece.get(field).to::<Color>();
    if own.a > 0.0 { own } else { theme(piece, key) }
}

pub(super) fn constant(piece: &Piece, key: &str, default: i32) -> i32 {
    if piece.has_theme_constant_ex(key).theme_type(THEME).done() {
        piece.get_theme_constant_ex(key).theme_type(THEME).done()
    } else {
        default
    }
}

pub(super) fn font(piece: &Piece, italic: bool) -> Option<Gd<Font>> {
    let own = PIECE.own(piece);
    if own & 98 != 0 {
        return piece.clone().call("font", vslice![italic]).try_to().ok();
    }
    let cache = piece.get("_theme_font_known").to::<VarArray>();
    let chosen = if cache.is_empty() {
        let found = super::pips::theme_font_walk(piece);
        if piece.is_inside_tree() {
            piece.clone().set(
                "_theme_font_known",
                &varray![&found.to_variant()].to_variant(),
            );
        }
        found
    } else {
        cache.at(0).try_to().ok()
    };
    if chosen.is_some() {
        return chosen;
    }
    thread_local! {static BOLD:std::cell::RefCell<[Option<Gd<Font>>;2]>=const{std::cell::RefCell::new([None,None])};}
    Some(BOLD.with(|cache| {
        let mut fonts = cache.borrow_mut();
        fonts[usize::from(italic)]
            .get_or_insert_with(|| {
                let mut font = FontVariation::new_gd();
                if let Some(base) = ThemeDb::singleton().get_fallback_font() {
                    font.set_base_font(&base);
                }
                font.set_variation_embolden(0.85);
                if italic {
                    font.set(
                        "variation_transform",
                        &Transform2D::from_cols(
                            Vector2::RIGHT,
                            Vector2::new(-0.2, 1.),
                            Vector2::ZERO,
                        )
                        .to_variant(),
                    );
                }
                font.upcast()
            })
            .clone()
    }))
}

pub(super) fn width(piece: &Piece, words: &GString, size: i32) -> f32 {
    if PIECE.own(piece) & 4 != 0 {
        return piece
            .clone()
            .call("text_width", vslice![*words, size])
            .to::<f64>() as f32;
    }
    font(piece, false).map_or(0., |font| {
        font.get_string_size_ex(words).font_size(size).done().x
    })
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(super) fn text(
    piece: &mut Piece,
    at: Vector2,
    words: &GString,
    size: i32,
    fill: Color,
    align: HorizontalAlignment,
    box_width: f32,
    outline: i32,
    italic: bool,
) {
    if PIECE.own(piece) & 8 != 0 {
        piece.call(
            "ink_text",
            vslice![at, *words, size, fill, align, box_width, outline, italic],
        );
        return;
    }
    let Some(font) = font(piece, italic) else {
        return;
    };
    if outline > 0 {
        let ink = colour(piece, "ink");
        piece.call(
            "draw_string_outline",
            vslice![
                font,
                at,
                *words,
                align,
                box_width,
                size,
                outline,
                alpha(ink, ink.a * fill.a)
            ],
        );
    }
    piece
        .draw_string_ex(&font, at, words)
        .alignment(align)
        .width(box_width)
        .font_size(size)
        .modulate(fill)
        .done();
}

pub(super) fn label(
    piece: &mut Piece,
    at: Vector2,
    words: &GString,
    size: i32,
    fill: Color,
    outline: i32,
) {
    text(
        piece,
        at,
        words,
        size,
        fill,
        HorizontalAlignment::LEFT,
        -1.,
        outline,
        false,
    );
}

pub(super) fn plate(
    piece: &mut Piece,
    rect: Rect2,
    fill: Color,
    mut radius: i32,
    edge: Color,
    width: i32,
) {
    if PIECE.own(piece) & 16 != 0 {
        piece.call("ink_plate", vslice![rect, fill, radius, edge, width]);
        return;
    }
    let mut style = piece
        .get("_plate_box")
        .try_to::<Gd<StyleBoxFlat>>()
        .unwrap_or_else(|_| {
            let mut style = StyleBoxFlat::new_gd();
            style.set_anti_aliased(true);
            piece.set("_plate_box", &style.to_variant());
            style
        });
    let fill = if fill.a < 0.0 {
        colour(piece, "plate")
    } else {
        fill
    };
    let edge = if edge.a < 0.0 {
        colour(piece, "plate_edge")
    } else {
        edge
    };
    if radius >= 6 {
        let r = constant(piece, "plate_radius", -1);
        if r >= 0 {
            radius = r;
        }
    }
    let width = if edge.a <= 0.0 {
        0
    } else if width == 1 {
        constant(piece, "plate_border", 1)
    } else {
        width
    };
    if piece.get("_plate_bg") != fill.to_variant()
        || piece.get("_plate_line") != edge.to_variant()
        || piece.get("_plate_radius") != radius.to_variant()
        || piece.get("_plate_width") != width.to_variant()
    {
        piece.set("_plate_bg", &fill.to_variant());
        piece.set("_plate_line", &edge.to_variant());
        piece.set("_plate_radius", &radius.to_variant());
        piece.set("_plate_width", &width.to_variant());
        style.set_bg_color(fill);
        style.set_corner_radius_all(radius);
        if width > 0 {
            style.set_border_color(edge);
        }
        style.set_border_width_all(width);
    }
    piece.draw_style_box(&style, rect);
    if radius >= 6 && rect.size.y >= 40. && fill.a > 0.3 {
        let strip = colour(piece, "strip");
        if strip.a > 0. {
            let r = radius as f32;
            piece.draw_rect(
                Rect2::new(
                    rect.position + Vector2::new(r, 0.),
                    Vector2::new(36f32.min(rect.size.x - 2. * r), 2.),
                ),
                strip,
            );
        }
    }
}

pub(super) fn keycap(
    piece: &mut Piece,
    at: Vector2,
    key: &GString,
    size: i32,
    opacity: f32,
) -> f32 {
    let h = size as f32 + 10.;
    let w = (width(piece, key, size) + 12.).max(h);
    let rect = Rect2::new(at - Vector2::new(0., h * 0.5), Vector2::new(w, h));
    plate(
        piece,
        Rect2::new(rect.position + Vector2::new(0., 2.), rect.size),
        Color::from_rgba(0., 0., 0., 0.45 * opacity),
        5,
        CLEAR,
        0,
    );
    let cap = colour(piece, "keycap");
    let edge = colour(piece, "keycap_edge");
    plate(
        piece,
        rect,
        alpha(cap, cap.a * opacity),
        5,
        alpha(edge, edge.a * opacity),
        1,
    );
    text(
        piece,
        Vector2::new(rect.position.x, rect.position.y + h - 6.),
        key,
        size,
        alpha(colour(piece, "keycap_text"), opacity),
        HorizontalAlignment::CENTER,
        w,
        0,
        false,
    );
    w
}
