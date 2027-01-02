//! Only the editor draws the 2D timer volume.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod editor;
mod outlines;
use godot::{
    classes::{Engine, INode2D, Node2D},
    prelude::*,
};

#[derive(GodotClass)]
#[class(base=Node2D,init,tool)]
pub struct GSSimTimerZone2D {
    base: Base<Node2D>,
}
#[godot_api]
impl INode2D for GSSimTimerZone2D {
    fn draw(&mut self) {
        if !Engine::singleton().is_editor_hint() {
            return;
        }
        let mut node = self.to_gd().upcast::<Node2D>();
        let _free = self.base_mut();
        let size = node.get("size").to::<Vector2>();
        let mut colour = match node.get("kind").to::<i64>() {
            0 => Color::from_rgba(0.2, 0.9, 0.3, 0.35),
            1 => Color::from_rgba(0.95, 0.25, 0.25, 0.35),
            12 => Color::from_rgba(0.95, 0.85, 0.2, 0.35),
            17 => Color::from_rgba(0.3, 0.6, 1., 0.35),
            2 | 7 => Color::from_rgba(0.7, 0.4, 1., 0.35),
            3 | 4 => Color::from_rgba(0.9, 0.4, 0.1, 0.35),
            _ => Color::from_rgba(0.6, 0.6, 0.6, 0.25),
        };
        let rect = Rect2::new(-size * 0.5, size);
        node.draw_rect(rect, colour);
        colour.a = 1.;
        node.draw_rect_ex(rect, colour)
            .filled(false)
            .width(2.)
            .done();
    }
}
