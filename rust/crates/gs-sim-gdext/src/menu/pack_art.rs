//! Workshop cards. The seeded contours are local to a plate and remain
//! stable when a late thumbnail covers it or the menu is rebuilt.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::{
    Control, IControl, InputEvent, InputEventMouseButton, RandomNumberGenerator, StyleBoxFlat,
};
use godot::global::MouseButton;
use godot::prelude::*;
use std::f32::consts::{PI, TAU};

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimStartWorkshopNode {
    base: Base<Control>,
}

#[godot_api]
impl GSSimStartWorkshopNode {
    #[func(gd_self)]
    fn _card_input(this: Gd<Self>, event: Gd<InputEvent>, id: i64, mut card: Gd<Control>) {
        let Ok(click) = event.try_cast::<InputEventMouseButton>() else {
            return;
        };
        if click.get_button_index() != MouseButton::LEFT {
            return;
        }
        let here = click.get_global_position();
        if click.is_pressed() {
            card.set_meta("pressed_at", &here.to_variant());
        } else if card.has_meta("pressed_at") {
            let at = card.get_meta("pressed_at").to::<Vector2>();
            card.remove_meta("pressed_at");
            if at.distance_to(here) <= 8. {
                this.upcast::<Control>().call("_open_item", vslice![id]);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimStartPackNode {
    base: Base<Control>,
    accent: Color,
    surface: Color,
}

#[godot_api]
impl GSSimStartPackNode {
    #[func]
    fn set_palette(&mut self, palette: Gd<Object>) {
        self.accent = palette.get("accent").to();
        self.surface = palette.get("surface").to();
    }
}

fn tint(mut colour: Color, alpha: f32) -> Color {
    colour.a = alpha;
    colour
}
fn unit(a: f32) -> Vector2 {
    Vector2::new(a.cos(), a.sin())
}
fn line(plate: &mut Gd<Control>, points: &PackedVector2Array, colour: Color, width: f32) {
    plate
        .draw_polyline_ex(points, colour)
        .width(width)
        .antialiased(true)
        .done();
}
fn circle(plate: &mut Gd<Control>, at: Vector2, r: f32, colour: Color) {
    plate.draw_circle_ex(at, r, colour).antialiased(true).done();
}

fn contours(
    plate: &mut Gd<Control>,
    rng: &mut Gd<RandomNumberGenerator>,
    colour: Color,
    size: Vector2,
    scale: f32,
) {
    let origin = Vector2::new(
        size.x * rng.randf_range(0.15, 0.85),
        size.y * rng.randf_range(0.1, 0.9),
    );
    let waves = rng.randi_range(3, 5) as f32;
    let turn = rng.randf_range(0., TAU);
    for ring in 1..15 {
        let radius = scale * 0.16 * ring as f32;
        let mut points = PackedVector2Array::new();
        for i in 0..=72 {
            let angle = TAU * i as f32 / 72.;
            let bend = 1.
                + 0.10 * (angle * waves + turn).sin()
                + 0.06 * (angle * (waves + 2.) - turn + ring as f32 * 0.25).sin();
            points.push(origin + unit(angle) * radius * bend);
        }
        line(
            plate,
            &points,
            tint(colour, if ring % 4 == 0 { 0.20 } else { 0.09 }),
            1.,
        );
    }
}

fn map(plate: &mut Gd<Control>, at: Vector2, r: f32, colour: Color, surface: Color) {
    let fold = r * 0.28;
    for i in 0..3 {
        let left = at.x - r + r * 2. * i as f32 / 3.;
        let right = left + r * 2. / 3.;
        let (a, b) = if i % 2 == 1 { (fold, 0.) } else { (0., fold) };
        let mut panel = PackedVector2Array::from(
            &[
                Vector2::new(left, at.y - r * 0.55 + a),
                Vector2::new(right, at.y - r * 0.55 + b),
                Vector2::new(right, at.y + r * 0.75 + b),
                Vector2::new(left, at.y + r * 0.75 + a),
            ][..],
        );
        plate.draw_colored_polygon(&panel, tint(colour, if i % 2 == 1 { 0.30 } else { 0.16 }));
        panel.push(panel.as_slice()[0]);
        line(plate, &panel, tint(colour, 0.9), 2.);
    }
    let pin = at + Vector2::new(r * 0.25, -r * 0.35);
    let tip = PackedVector2Array::from(
        &[
            pin + Vector2::new(-r * 0.24, r * 0.12),
            pin + Vector2::new(r * 0.24, r * 0.12),
            pin + Vector2::new(0., r * 0.62),
        ][..],
    );
    plate.draw_colored_polygon(&tip, colour);
    circle(plate, pin, r * 0.28, colour);
    circle(plate, pin, r * 0.11, surface);
}

fn symbol(plate: &mut Gd<Control>, at: Vector2, r: f32, colour: Color, surface: Color) {
    match plate.get("kind").to_string().as_str() {
        "map" => map(plate, at, r, colour, surface),
        "weapon" => {
            plate
                .draw_arc_ex(at, r * 0.72, 0., TAU, 48, colour)
                .width(2.)
                .antialiased(true)
                .done();
            for i in 0..4 {
                let ray = unit(TAU * i as f32 / 4.);
                plate
                    .draw_line_ex(at + ray * r * 0.4, at + ray * r * 1.05, colour)
                    .width(2.5)
                    .antialiased(true)
                    .done();
            }
            circle(plate, at, 2.5, colour);
        }
        "npc" | "avatar" | "wearable" => {
            circle(plate, at + Vector2::new(0., -r * 0.42), r * 0.4, colour);
            let mut body = PackedVector2Array::new();
            for i in 0..25 {
                let angle = PI + PI * i as f32 / 24.;
                body.push(
                    at + Vector2::new(angle.cos() * r * 0.85, r * 0.9 + angle.sin() * r * 0.8),
                );
            }
            plate.draw_colored_polygon(&body, tint(colour, 0.55));
            line(plate, &body, colour, 2.);
        }
        _ => {
            let mut rim = PackedVector2Array::new();
            for i in 0..7 {
                rim.push(at + unit(TAU * i as f32 / 6. - PI * 0.5) * r);
            }
            let points = rim.as_slice();
            let top = PackedVector2Array::from(&[points[5], points[0], points[1], at][..]);
            plate.draw_colored_polygon(&top, tint(colour, 0.3));
            line(plate, &rim, colour, 2.);
            for i in [1, 3, 5] {
                plate
                    .draw_line_ex(at, points[i], colour)
                    .width(2.)
                    .antialiased(true)
                    .done();
            }
        }
    }
}

#[godot_api]
impl IControl for GSSimStartPackNode {
    fn draw(&mut self) {
        let mut plate = self.to_gd().upcast::<Control>();
        let size = plate.get_size();
        let scale = size.x.min(size.y);
        let middle = size * 0.5;
        let seed = plate
            .get("seed_id")
            .to::<i64>()
            .wrapping_mul(7919)
            .wrapping_add(17);
        let mut rng = RandomNumberGenerator::new_gd();
        rng.set_seed(seed as u64);
        let hsv = self.accent.to_hsv();
        let hue = (f64::from(hsv.h) + f64::from(rng.randf_range(-0.09, 0.09))).rem_euclid(1.);
        let colour = Color::from_hsv(hue, f64::from(hsv.s), f64::from(hsv.v));
        let base = tint(self.surface.lerp(colour, 0.1), 1.);
        let mut box_ = StyleBoxFlat::new_gd();
        box_.set_bg_color(base);
        box_.set_corner_radius_all(8);
        box_.set_border_color(tint(colour, 0.22));
        box_.set_border_width_all(1);
        plate.draw_style_box(&box_, Rect2::new(Vector2::ZERO, size));
        contours(&mut plate, &mut rng, colour, size, scale);
        circle(&mut plate, middle, scale * 0.34, tint(base, 0.88));
        plate
            .draw_arc_ex(middle, scale * 0.34, 0., TAU, 64, tint(colour, 0.35))
            .width(1.5)
            .antialiased(true)
            .done();
        symbol(&mut plate, middle, scale * 0.2, colour, self.surface);
    }
}
