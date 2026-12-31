//! Zombie Zone's down indicator. The fill values come from the existing
//! piece clock, and the same font measures and draws the chip.
use crate::stock::Stock;
use godot::classes::{Control, Font, FontVariation, Node, StyleBoxFlat, Theme, ThemeDb, Window};
use godot::prelude::*;

pub(super) static DOWNS: Stock =
    Stock::new("zz_downs_pips.gd", &["set_downs", "chip_width", "text"]);
const THEME: &str = "GSHudPiece";

fn theme_font(theme: Option<Gd<Theme>>) -> Option<Gd<Font>> {
    let theme = theme?;
    if !theme.get_font_list(THEME).contains(&GString::from("font")) {
        return None;
    }
    theme.get_font_ex("font").theme_type(THEME).done()
}

fn font(piece: &Gd<Control>) -> Option<Gd<Font>> {
    let mut node = Some(piece.clone().upcast::<Node>());
    while let Some(current) = node {
        let theme = if let Ok(control) = current.clone().try_cast::<Control>() {
            control.get_theme()
        } else {
            current
                .clone()
                .try_cast::<Window>()
                .ok()
                .and_then(|window| window.get_theme())
        };
        if let Some(font) = theme_font(theme) {
            return Some(font);
        }
        node = current.get_parent();
    }
    let db = ThemeDb::singleton();
    if let Some(font) = theme_font(db.get_project_theme()) {
        return Some(font);
    }
    thread_local! {static FALLBACK:std::cell::OnceCell<Gd<Font>>=const{std::cell::OnceCell::new()};}
    Some(FALLBACK.with(|cache| {
        cache
            .get_or_init(|| {
                let mut font = FontVariation::new_gd();
                if let Some(base) = db.get_fallback_font() {
                    font.set_base_font(&base);
                }
                font.set_variation_embolden(0.85);
                font.upcast()
            })
            .clone()
    }))
}

pub(crate) fn set(piece: &mut Gd<Object>, left: i64, total: i64) {
    if !DOWNS.extends(piece) || DOWNS.own(piece) & 1 != 0 {
        piece.call("set_downs", vslice![left, total]);
        return;
    }
    if piece.get("_left").to::<i64>() == left && piece.get("_total").to::<i64>() == total {
        return;
    }
    let total = total.max(0);
    piece.set("_left", &left.clamp(0, total).to_variant());
    piece.set("_total", &total.to_variant());
    if let Ok(mut node) = piece.clone().try_cast::<Control>() {
        node.set_visible(total > 0);
        node.queue_redraw();
    }
}

fn number(piece: &Gd<Control>, key: &str, default: i32) -> i32 {
    if piece.has_theme_constant_ex(key).theme_type(THEME).done() {
        piece.get_theme_constant_ex(key).theme_type(THEME).done()
    } else {
        default
    }
}

fn plate(piece: &mut Gd<Control>, width: f32) {
    let mut plate = piece
        .get("_plate_box")
        .try_to::<Gd<StyleBoxFlat>>()
        .unwrap_or_else(|_| {
            let mut made = StyleBoxFlat::new_gd();
            made.set_anti_aliased(true);
            piece.set("_plate_box", &made.to_variant());
            made
        });
    let edge = if piece
        .has_theme_color_ex("plate_edge")
        .theme_type(THEME)
        .done()
    {
        piece
            .get_theme_color_ex("plate_edge")
            .theme_type(THEME)
            .done()
    } else {
        Color::from_rgba(1., 1., 1., 0.12)
    };
    let radius = number(piece, "plate_radius", 12);
    let radius = if radius < 0 { 12 } else { radius };
    let border = if edge.a > 0. {
        number(piece, "plate_border", 1)
    } else {
        0
    };
    let fill = Color::from_rgba(0.04, 0.05, 0.06, 0.62);
    if piece.get("_plate_bg") != fill.to_variant()
        || piece.get("_plate_line") != edge.to_variant()
        || piece.get("_plate_radius") != radius.to_variant()
        || piece.get("_plate_width") != border.to_variant()
    {
        piece.set("_plate_bg", &fill.to_variant());
        piece.set("_plate_line", &edge.to_variant());
        piece.set("_plate_radius", &radius.to_variant());
        piece.set("_plate_width", &border.to_variant());
        plate.set_bg_color(fill);
        plate.set_corner_radius_all(radius);
        plate.set_border_color(edge);
        plate.set_border_width_all(border);
    }
    piece.draw_style_box(&plate, Rect2::new(Vector2::ZERO, Vector2::new(width, 24.)));
}

pub(super) fn draw(piece: &mut Gd<Control>) {
    let total = piece.get("_total").to::<i64>();
    if total <= 0 {
        return;
    }
    let Some(font) = font(piece) else { return };
    let left = piece.get("_left").to::<i64>();
    let label = font.get_string_size_ex("DOWNS").font_size(12).done().x;
    let text = if DOWNS.own(piece) & 4 != 0 {
        piece.call("text", &[]).stringify()
    } else {
        GString::from(&format!("{left} / {total}"))
    };
    let dots = if total <= 6 {
        total as f32 * 18.
    } else {
        font.get_string_size_ex(&text).font_size(13).done().x + 7.
    };
    let width = if DOWNS.own(piece) & 2 != 0 {
        piece.call("chip_width", &[]).to::<f64>() as f32
    } else {
        28. + label + dots
    };
    plate(piece, width);
    piece
        .draw_string_ex(&font, Vector2::new(12., 16.), "DOWNS")
        .font_size(12)
        .modulate(Color::from_rgba(0.78, 0.82, 0.86, 0.9))
        .done();
    let mut x = 24. + label;
    let on = if left <= 1 {
        Color::from_rgb(0.95, 0.4, 0.34)
    } else {
        Color::from_rgb(0.86, 0.9, 0.94)
    };
    if total > 6 {
        piece
            .draw_string_ex(&font, Vector2::new(x, 16.), &text)
            .font_size(13)
            .modulate(on)
            .done();
        return;
    }
    let fill = piece.get("_fill").to::<Array<f64>>();
    for i in 0..total {
        let at = Vector2::new(x + 5.5, 12.);
        let f = fill
            .get(i as usize)
            .unwrap_or(if i < left { 1. } else { 0. }) as f32;
        piece.draw_circle(at, 6.5, Color::from_rgba(0., 0., 0., 0.7));
        piece.draw_circle(at, 5.5, Color::from_rgba(0.62, 0.68, 0.76, 0.55));
        if f > 0.01 {
            piece.draw_circle(at, 5.5 * f, on);
        }
        x += 18.;
    }
}
