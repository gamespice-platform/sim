//! Fatal Contact's live portrait, kill feed and medal drawing.
mod badges;
mod feed;
mod portraits;
pub(super) mod radar;
use super::*;
use crate::hud_piece::ink::theme;
pub(super) use badges::popup;
use godot::classes::IControl;
use godot::classes::{Font, FontVariation, StyleBoxFlat, Texture2D, ThemeDb};
use godot::global::HorizontalAlignment;
type Piece = Gd<Control>;

fn opacity(mut tint: Color, value: f32) -> Color {
    tint.a = value;
    tint
}

pub(super) fn font(key: usize) -> Gd<Font> {
    thread_local! {static FONTS:std::cell::RefCell<[Option<Gd<Font>>;5]>=const{std::cell::RefCell::new([None,None,None,None,None])};}
    FONTS.with(|fonts| {
        let mut fonts = fonts.borrow_mut();
        fonts[key]
            .get_or_insert_with(|| {
                let mut f = FontVariation::new_gd();
                if let Some(base) = ThemeDb::singleton().get_fallback_font() {
                    f.set_base_font(&base);
                }
                f.set_variation_embolden(match key {
                    0 => 0.85,
                    1 | 2 => 0.9,
                    _ => 0.55,
                });
                if key == 2 {
                    f.set(
                        "variation_transform",
                        &Transform2D::from_cols(
                            Vector2::RIGHT,
                            Vector2::new(-0.22, 1.),
                            Vector2::ZERO,
                        )
                        .to_variant(),
                    );
                }
                if key >= 3 {
                    f.set(
                        "spacing_glyph",
                        &(if key == 3 { 2i64 } else { 1i64 }).to_variant(),
                    );
                }
                f.upcast()
            })
            .clone()
    })
}

fn width(text: &GString, size: i32) -> f32 {
    font(0).get_string_size_ex(text).font_size(size).done().x
}

fn text(
    p: &mut Piece,
    style: usize,
    at: Vector2,
    words: &GString,
    size: i32,
    tint: Color,
    align: HorizontalAlignment,
    width: f32,
    outline: i32,
) {
    let f = font(style);
    if outline > 0 {
        let ink = theme(p, "ink");
        p.call(
            "draw_string_outline",
            vslice![
                f,
                at,
                *words,
                align,
                width,
                size,
                outline,
                opacity(ink, ink.a * tint.a)
            ],
        );
    }
    p.draw_string_ex(&f, at, words)
        .alignment(align)
        .width(width)
        .font_size(size)
        .modulate(tint)
        .done();
}

fn plate(p: &mut Piece, rect: Rect2, fill: Color, radius: i32, edge: Color, border: i32) {
    let mut style = StyleBoxFlat::new_gd();
    style.set_bg_color(fill);
    style.set_corner_radius_all(radius);
    style.set_anti_aliased(true);
    if edge.a > 0. && border > 0 {
        style.set_border_color(edge);
        style.set_border_width_all(border);
    }
    p.draw_style_box(&style, rect);
    if radius >= 6 && rect.size.y >= 40. && fill.a > 0.3 {
        let strip = theme(p, "strip");
        if strip.a > 0. {
            let r = radius as f32;
            p.draw_rect(
                Rect2::new(
                    rect.position + Vector2::new(r, 0.),
                    Vector2::new(36f32.min(rect.size.x - 2. * r), 2.),
                ),
                strip,
            );
        }
    }
}

pub(super) fn texture(p: &Piece, path: &str) -> Option<Gd<Texture2D>> {
    let art = obj(&p.clone().upcast(), "_native_ink")?;
    let mut cache = art.get("_textures").to::<VarDictionary>();
    if let Some(v) = cache.get(path) {
        return v.try_to().ok();
    }
    let src = art
        .clone()
        .try_cast::<godot::classes::Script>()
        .ok()?
        .get_path()
        .to_string();
    let dir = src
        .strip_suffix("game/fc_hud_glance.gd")
        .unwrap_or("res://");
    let file = if path.starts_with(dir) {
        path.to_owned()
    } else {
        format!("{}{}", dir, path.trim_start_matches("res://"))
    };
    let tex = try_load::<Texture2D>(&file).ok();
    let pending = godot::classes::ProjectSettings::singleton()
        .get_setting("gs_cloud/late_groups/pending")
        .booleanize();
    if tex.is_some() || !pending {
        cache.set(path, &tex.to_variant());
    }
    tex
}

fn icon(
    p: &mut Piece,
    tex: &Gd<Texture2D>,
    at: Vector2,
    height: f32,
    tint: Color,
    max: f32,
) -> f32 {
    let size = tex.get_size();
    let w = (size.x * height / size.y.max(1.)).min(max);
    let h = w * size.y / size.x.max(1.);
    p.draw_texture_rect_ex(
        tex,
        Rect2::new(at - Vector2::new(0., h * 0.5), Vector2::new(w, h)),
        false,
    )
    .modulate(tint)
    .done();
    w
}

fn accent(piece: &Piece) -> Color {
    let tint = theme(piece, "accent");
    if tint.luminance() < 0.5 {
        tint.lightened(0.3)
    } else {
        tint
    }
}

fn bright(piece: &Piece) -> bool {
    piece.has_theme_constant_ex("team_fill")
        .theme_type("GSHudPiece")
        .done()
        && piece.get_theme_constant_ex("team_fill")
        .theme_type("GSHudPiece")
        .done() >= 69
}
