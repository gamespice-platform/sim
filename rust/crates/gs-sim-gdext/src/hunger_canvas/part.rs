//! One avatar part's `_draw`. The part ships in content packs, so its shape is a string and a stranger's shape is a
//! plain circle.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::Node2D;
use godot::prelude::*;
use std::f32::consts::TAU;

/// A face: a monster with one reads as somebody's monster.
fn eyes(view: &mut Gd<Node2D>, unit: f32, colour: Color) {
    for side in [-1., 1.] {
        view.draw_circle(
            Vector2::new(side * unit * 0.20, -unit * 0.12),
            unit * 0.15,
            colour,
        );
    }
}

fn brim(view: &mut Gd<Node2D>, unit: f32, colour: Color) {
    view.draw_rect(
        Rect2::new(
            Vector2::new(-unit * 0.62, -unit * 0.62),
            Vector2::new(unit * 1.24, unit * 0.12),
        ),
        colour,
    );
}

fn trail(view: &mut Gd<Node2D>, unit: f32, tint: Color, strength: f32) {
    for i in 0..3 {
        let i = i as f32;
        let mut colour = tint;
        colour.a = (strength - 0.08 * i).max(0.05);
        view.draw_circle(
            Vector2::new(-unit * (0.7 + 0.45 * i), 0.),
            unit * (0.34 - 0.08 * i),
            colour,
        );
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHungryPart {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHungryPart {
    /// Draws `shape` onto `view`, whose `_draw` is running.
    #[func]
    fn draw_part(mut view: Gd<Node2D>, shape: GString, unit: f64, tint_a: Color, tint_b: Color) {
        crate::calls::hit("GSSimHungryPart.draw_part");
        let unit = unit as f32;
        match shape.to_string().as_str() {
            "blob" => {
                view.draw_circle(Vector2::ZERO, unit * 0.62, tint_a);
                eyes(&mut view, unit, tint_b);
            }
            "spike" => {
                let points: PackedVector2Array = (0..10)
                    .map(|i| {
                        Vector2::from_angle(TAU * i as f32 / 10.)
                            * unit
                            * if i % 2 == 0 { 0.72 } else { 0.36 }
                    })
                    .collect();
                view.draw_colored_polygon(&points, tint_a);
                eyes(&mut view, unit, tint_b);
            }
            "cap" => {
                brim(&mut view, unit, tint_a);
                view.draw_rect(
                    Rect2::new(
                        Vector2::new(-unit * 0.37, -unit * 0.95),
                        Vector2::new(unit * 0.74, unit * 0.36),
                    ),
                    tint_a,
                );
            }
            "crown" => {
                brim(&mut view, unit, tint_a);
                let points: PackedVector2Array = [
                    (-0.62, -0.62),
                    (-0.31, -1.05),
                    (0., -0.72),
                    (0.31, -1.05),
                    (0.62, -0.62),
                ]
                .into_iter()
                .map(|(x, y)| Vector2::new(x, y) * unit)
                .collect();
                view.draw_colored_polygon(&points, tint_a);
            }
            // Only a hint: a trail that read clearly at this size would cover the monster it is riding.
            "dust" => trail(&mut view, unit, tint_a, 0.30),
            "ember" => trail(&mut view, unit, tint_a, 0.42),
            _ => {
                view.draw_circle(Vector2::ZERO, unit * 0.52, tint_a);
                eyes(&mut view, unit, tint_b);
            }
        }
    }
}
