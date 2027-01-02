//! Four ticks at the kill view's recorded, normalized aim position.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::{
    classes::{Control, IControl},
    prelude::*,
};

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimReplayCrosshair {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimReplayCrosshair {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let centre = view.get_size() * view.get("at").to::<Vector2>();
        let colour = Color::from_rgb(1., 0.25, 0.2);
        for direction in [Vector2::LEFT, Vector2::RIGHT, Vector2::UP, Vector2::DOWN] {
            view.draw_line_ex(centre + direction * 4., centre + direction * 11., colour)
                .width(2.)
                .done();
        }
    }
}
