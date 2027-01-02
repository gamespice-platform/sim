//! Draw and measure both timer panels from the same layout.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use godot::{
    classes::{Control, Font, FontVariation, IControl, StyleBoxFlat},
    prelude::*,
};
mod clock;
mod progress;
mod splits;

fn number(view: &Control, key: &str) -> f32 {
    view.get(key).to()
}
fn integer(view: &Control, key: &str) -> i64 {
    view.get(key).to()
}
fn colour(view: &Control, key: &str) -> Color {
    view.get(key).to()
}
fn flag(view: &Control, key: &str) -> bool {
    view.get(key).booleanize()
}
fn theme(view: &Control, key: &str, default: Color) -> Color {
    if view.has_theme_color_ex(key).theme_type("GSHudPiece").done() {
        view.get_theme_color_ex(key).theme_type("GSHudPiece").done()
    } else {
        default
    }
}
fn font(view: &mut Control) -> Option<Gd<Font>> {
    if let Ok(font) = view.get("_font").try_to() {
        return Some(font);
    }
    let font = view.get_theme_default_font()?;
    view.set("_font", &font.to_variant());
    Some(font)
}
fn bold(view: &mut Control, font: &Gd<Font>) -> Gd<Font> {
    if let Ok(bold) = view.get("_bold").try_to() {
        return bold;
    }
    let mut bold = FontVariation::new_gd();
    bold.set_base_font(font);
    bold.set_variation_embolden(0.8);
    view.set("_bold", &bold.to_variant());
    bold.upcast()
}
fn width(font: &Gd<Font>, text: &GString, px: i32) -> f32 {
    font.get_string_size_ex(text).font_size(px).done().x
}
fn height(font: &Gd<Font>, px: i32) -> f32 {
    font.get_ascent_ex().font_size(px).done() + font.get_descent_ex().font_size(px).done()
}
fn box_at(
    view: &mut Control,
    key: &str,
    rect: Rect2,
    radius: f32,
    fill: Color,
    edge: Color,
    border: i32,
) {
    let mut style = view
        .get(key)
        .try_to::<Gd<StyleBoxFlat>>()
        .unwrap_or_else(|_| {
            let style = StyleBoxFlat::new_gd();
            view.set(key, &style.to_variant());
            style
        });
    if style.get_bg_color() != fill {
        style.set_bg_color(fill);
    }
    if style.get_border_color() != edge {
        style.set_border_color(edge);
    }
    if style.get_border_width(godot::builtin::Side::LEFT) != border {
        style.set_border_width_all(border);
    }
    let radius = radius.min(rect.size.x.min(rect.size.y) * 0.5).round() as i32;
    if style.get_corner_radius(godot::builtin::Corner::TOP_LEFT) != radius {
        style.set_corner_radius_all(radius);
    }
    view.draw_style_box(&style, rect);
}
fn time(seconds: f64, sign: bool) -> String {
    let prefix = if seconds < 0. {
        "-"
    } else if sign {
        "+"
    } else {
        ""
    };
    let total = seconds.abs();
    let hours = (total / 3600.) as i64;
    let minutes = (total % 3600. / 60.) as i64;
    let rest = total % 60.;
    if hours > 0 {
        format!("{prefix}{hours}:{minutes:02}:{rest:06.3}")
    } else {
        format!("{prefix}{minutes}:{rest:06.3}")
    }
}
#[derive(GodotClass)]
#[class(base=Control,init,tool)]
pub struct GSSimTimerHudNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimTimerHudNode {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        clock::layout(&mut view, true);
    }
}
#[godot_api]
impl GSSimTimerHudNode {
    #[func(gd_self)]
    fn block_size(this: Gd<Self>) -> Vector2 {
        clock::layout(&mut this.upcast(), false)
    }
    /// Where a block of `block_size` is drawn.
    #[func(gd_self)]
    fn plate_origin(this: Gd<Self>, block: Vector2) -> Vector2 {
        clock::plate_origin(&this.upcast::<Control>(), block)
    }
}
#[derive(GodotClass)]
#[class(base=Control,init,tool)]
pub struct GSSimTimerSplitsNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimTimerSplitsNode {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        splits::layout(&mut view, true);
    }
}
#[godot_api]
impl GSSimTimerSplitsNode {
    /// A split's difference as the panel writes it: signed, with no leading zero.
    #[func]
    fn delta_text(seconds: f64) -> GString {
        progress::delta(seconds)
    }

    #[func(gd_self)]
    fn _refresh(this: Gd<Self>, force: bool) {
        progress::refresh(&mut this.upcast(), force);
    }

    #[func(gd_self)]
    fn show_run(this: Gd<Self>, p_run: Option<Gd<Object>>) {
        let mut view = this.upcast::<Control>();
        view.set("run", &p_run.to_variant());
        progress::refresh(&mut view, false);
    }

    #[func(gd_self)]
    fn block_size(this: Gd<Self>) -> Vector2 {
        splits::layout(&mut this.upcast::<Control>(), false)
    }
}
