//! Airdrift's six movement keys share a style box and a theme-dependent font.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::{
    classes::{Control, Font, FontVariation, IControl, StyleBoxFlat},
    prelude::*,
};

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimAirdriftKeys {
    base: Base<Control>,
}

fn fill(
    view: &mut Control,
    style: &mut Gd<StyleBoxFlat>,
    rect: Rect2,
    colour: Color,
    edge: Color,
    width: i32,
) {
    style.set_bg_color(colour);
    style.set_border_color(edge);
    style.set_border_width_all(width);
    style.set_corner_radius_all(6);
    view.draw_style_box(&*style, rect);
}

#[godot_api]
impl IControl for GSSimAirdriftKeys {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let font = view.get("_font").try_to::<Gd<Font>>().unwrap_or_else(|_| {
            let mut variation = FontVariation::new_gd();
            if let Some(base) = view.get_theme_default_font() {
                variation.set_base_font(&base);
            }
            variation.set_variation_embolden(0.6);
            view.set("_font", &variation.to_variant());
            variation.upcast()
        });
        let mut style = view.get("_box").to::<Gd<StyleBoxFlat>>();
        let pressed = view.get("pressed").to::<i64>();
        let active = view.get("_active").to::<Color>();
        let active_text = view.get("_active_text").to::<Color>();
        let idle = view.get("_cap").to::<Color>();
        let idle_edge = view.get("_cap_edge").to::<Color>();
        let idle_text = view.get("_cap_text").to::<Color>();
        let at = ((view.get_size() - Vector2::new(270., 67.)) * 0.5).floor();
        for (bit, label, x, y, width, px) in [
            (1, "W", 34., 0., 30., 14),
            (2, "A", 0., 34., 30., 14),
            (4, "S", 34., 34., 30., 14),
            (8, "D", 68., 34., 30., 14),
            (16, "JUMP", 112., 34., 96., 12),
            (32, "DUCK", 212., 34., 58., 12),
        ] {
            let down = pressed & bit != 0;
            let cap = if down { active } else { idle };
            let side = cap.darkened(0.45);
            let key = at + Vector2::new(x, y);
            let size = Vector2::new(width, 30.);
            fill(
                &mut view,
                &mut style,
                Rect2::new(key + Vector2::DOWN * 3., size),
                side,
                side,
                0,
            );
            let face = key + Vector2::DOWN * if down { 2. } else { 0. };
            fill(
                &mut view,
                &mut style,
                Rect2::new(face, size),
                cap,
                if down { active } else { idle_edge },
                1,
            );
            let label = GString::from(label);
            let w = font.get_string_size_ex(&label).font_size(px).done().x;
            let base = (size.y + font.get_ascent_ex().font_size(px).done()
                - font.get_descent_ex().font_size(px).done())
                * 0.5;
            view.draw_string_ex(
                &font,
                face + Vector2::new((width - w) * 0.5, base).round(),
                &label,
            )
            .font_size(px)
            .modulate(if down { active_text } else { idle_text })
            .done();
        }
    }
}
