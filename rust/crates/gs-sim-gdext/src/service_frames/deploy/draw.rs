//! Draw the menu gradients and the 2D avatar pieces on their owning canvas.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::classes::{Control, IControl, INode2D, Node2D, Texture2D};
use std::f32::consts::TAU;
#[derive(GodotClass)]
#[class(init,tool,base=Node2D)]
pub struct GSSimTmcAvatarPart {
    base: Base<Node2D>,
}
fn eyes(canvas: &mut Gd<Node2D>, unit: f32, ink: Color) {
    for side in [-1., 1.] {
        canvas.draw_circle(Vector2::new(side * 0.2, -0.12) * unit, unit * 0.15, ink);
    }
}
fn brim(canvas: &mut Gd<Node2D>, unit: f32, ink: Color) {
    canvas.draw_rect(
        Rect2::new(
            Vector2::new(-0.62, -0.62) * unit,
            Vector2::new(1.24, 0.12) * unit,
        ),
        ink,
    );
}
#[godot_api]
impl INode2D for GSSimTmcAvatarPart {
    fn draw(&mut self) {
        let mut canvas = self.to_gd().upcast::<Node2D>();
        let _free = self.base_mut();
        let unit = num(&canvas.clone().upcast(), "unit") as f32;
        let tint = canvas.get("tint_a").to::<Color>();
        let ink = canvas.get("tint_b").to::<Color>();
        let shape = canvas.get("shape").stringify().to_string();
        match shape.as_str() {
            "spike" => {
                let mut points = PackedVector2Array::new();
                for i in 0..10 {
                    let reach = if i % 2 == 0 { 0.72 } else { 0.36 };
                    points.push(Vector2::from_angle(TAU * i as f32 / 10.) * (unit * reach));
                }
                canvas.draw_colored_polygon(&points, tint);
                eyes(&mut canvas, unit, ink);
            }
            "cap" => {
                brim(&mut canvas, unit, ink);
                canvas.draw_rect(
                    Rect2::new(
                        Vector2::new(-0.37, -0.95) * unit,
                        Vector2::new(0.74, 0.36) * unit,
                    ),
                    tint,
                );
            }
            "crown" => {
                brim(&mut canvas, unit, ink);
                let points = [
                    (-0.62, -0.62),
                    (-0.31, -1.05),
                    (0., -0.72),
                    (0.31, -1.05),
                    (0.62, -0.62),
                ]
                .map(|(x, y)| Vector2::new(x, y) * unit);
                canvas.draw_colored_polygon(&PackedVector2Array::from(&points[..]), tint);
            }
            "dust" | "ember" => {
                let alpha = if shape == "ember" { 0.42 } else { 0.30 };
                for i in 0..3 {
                    let mut color = tint;
                    color.a = alpha - 0.08 * i as f32;
                    canvas.draw_circle(
                        Vector2::new(-unit * (0.7 + 0.45 * i as f32), 0.),
                        unit * (0.34 - 0.08 * i as f32),
                        color,
                    );
                }
            }
            _ => {
                let radius = if shape == "blob" { 0.62 } else { 0.52 };
                canvas.draw_circle(Vector2::ZERO, unit * radius, tint);
                eyes(&mut canvas, unit, ink);
            }
        }
    }
}
#[godot_api]
impl GSSimTmcAvatarPart {
    #[func(gd_self)]
    fn hungry_dress(this: Gd<Self>, colours: AnyArray, size: f64) {
        let mut canvas = this.upcast::<Node2D>();
        for (i, key) in ["tint_a", "tint_b"].iter().enumerate() {
            if let Some(value) = colours.get(i).filter(|v| v.try_to::<Color>().is_ok()) {
                canvas.set(*key, &value);
            }
        }
        canvas.set("unit", &size.max(2.).to_variant());
        canvas.queue_redraw();
    }
}
#[derive(GodotClass)]
#[class(init,tool,base=Control)]
pub struct GSSimTmcMenuBackdrop {
    base: Base<Control>,
}
fn seed(index: i64) -> f64 {
    let h = (index * 374761393 + 668265263) & 0x7fffffff;
    let h = ((h ^ (h >> 13)) * 1274126177) & 0x7fffffff;
    (h % 10007) as f64 / 10007.
}
fn embers(canvas: &mut Gd<Control>, size: Vector2, t: f64) {
    let speed = num(&canvas.clone().upcast(), "ember_speed");
    let travel = size.y as f64 + 40.;
    let hot = Color::from_rgb(1., 0.784, 0.239);
    let accent = Color::from_rgb(0.949, 0.329, 0.176);
    for i in 0..whole(&canvas.clone().upcast(), "embers") {
        let a = seed(i * 3 + 1);
        let b = seed(i * 3 + 2);
        let c = seed(i * 3 + 3);
        let risen = (t * speed * (0.55 + b) + c * travel).rem_euclid(travel);
        let life = risen / travel;
        let x = a * size.x as f64 + (t * (0.4 + b) + c * std::f64::consts::TAU).sin() * 18.;
        let at = Vector2::new(x as f32, (size.y as f64 + 20. - risen) as f32);
        let fade = ((life * 6.).min(1.) * (1. - life).powi(2)) as f32;
        let mut colour = hot.lerp(accent, b);
        for (scale, alpha) in [(4., 0.08), (1., 0.85)] {
            let side = Vector2::ONE * ((1.5 + 2. * c as f32) * scale);
            colour.a = alpha * fade;
            canvas.draw_rect(Rect2::new(at - side * 0.5, side), colour);
        }
    }
}
fn gradient(canvas: &mut Gd<Control>, name: &str, rect: Rect2, colour: &str) {
    let Ok(texture) = canvas.get(name).try_to::<Gd<Texture2D>>() else {
        return;
    };
    let tint = canvas.get(colour).to::<Color>();
    canvas
        .draw_texture_rect_ex(&texture, rect, false)
        .modulate(tint)
        .done();
}
#[godot_api]
impl IControl for GSSimTmcMenuBackdrop {
    fn process(&mut self, delta: f64) {
        let mut canvas = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if !canvas.is_visible_in_tree() {
            return;
        }
        let at = num(&canvas.clone().upcast(), "_time") + delta;
        canvas.set("_time", &at.to_variant());
        canvas.queue_redraw();
    }
    fn draw(&mut self) {
        let mut canvas = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let size = canvas.get_size();
        if size.x <= 0. || size.y <= 0. {
            return;
        }
        let rect = Rect2::new(Vector2::ZERO, size);
        let t = num(&canvas.clone().upcast(), "_time");
        let space = canvas.get("space").to::<Color>();
        canvas.draw_rect(rect, space);
        canvas
            .draw_set_transform_ex(Vector2::new(0., size.y))
            .scale(Vector2::new(1., -1.))
            .done();
        gradient(
            &mut canvas,
            "_wash",
            Rect2::new(Vector2::ZERO, Vector2::new(size.x, size.y * 0.6)),
            "wash_top",
        );
        canvas.draw_set_transform(Vector2::ZERO);
        let centre = size
            * Vector2::new(
                0.24 + 0.05 * (t * 0.11).sin() as f32,
                0.22 + 0.04 * (t * 0.13).cos() as f32,
            );
        let hot = Vector2::ONE * (size.x.max(size.y) * 0.75);
        gradient(
            &mut canvas,
            "_radial",
            Rect2::new(centre - hot * 0.5, hot),
            "glow_hot",
        );
        let halo = size * Vector2::new(0.9, 1.15) * (1. + 0.04 * (t * 0.5).sin() as f32);
        gradient(
            &mut canvas,
            "_radial",
            Rect2::new((size - halo) * 0.5, halo),
            "glow",
        );
        embers(&mut canvas, size, t);
        gradient(&mut canvas, "_vignette", rect, "vignette");
    }
}
