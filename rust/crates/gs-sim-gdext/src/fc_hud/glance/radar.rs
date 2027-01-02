// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::classes::Node2D;
use std::f32::consts::{FRAC_PI_2, TAU};

fn rim(p: &mut Piece, rings: &mut Piece) {
    let size = p.get_size();
    let half = size * 0.5;
    let reach = half.x.min(half.y) - 3.;
    let line = theme(p, "text");
    let accent = theme(p, "highlight");
    if flag(&p.clone().upcast(), "rotate_map") {
        let mut wedge = PackedVector2Array::new();
        let mut shades = PackedColorArray::new();
        wedge.push(half);
        shades.push(opacity(accent, 0.2));
        for i in 0..=8 {
            wedge.push(half + Vector2::new(0., -reach).rotated(-0.72 + 0.18 * i as f32));
            shades.push(opacity(accent, 0.));
        }
        rings.draw_polygon(&wedge, &shades);
    }
    rings
        .draw_arc_ex(half, reach * 0.5, 0., TAU, 64, opacity(line, 0.1))
        .width(1.)
        .antialiased(true)
        .done();
    rings.draw_line(
        Vector2::new(half.x, 8.),
        Vector2::new(half.x, size.y - 8.),
        opacity(line, 0.06),
    );
    rings.draw_line(
        Vector2::new(8., half.y),
        Vector2::new(size.x - 8., half.y),
        opacity(line, 0.06),
    );
    let mut edge = theme(p, "plate_edge");
    edge.a = edge.a.max(0.35);
    if p.get("shape").stringify() == "circle" {
        rings
            .draw_arc_ex(half, half.x - 1., 0., TAU, 96, edge)
            .width(2.)
            .antialiased(true)
            .done();
        rings
            .draw_arc_ex(
                half,
                half.x - 1.,
                -FRAC_PI_2 - 0.55,
                -FRAC_PI_2 + 0.55,
                24,
                accent,
            )
            .width(2.5)
            .antialiased(true)
            .done();
    } else {
        plate(
            rings,
            Rect2::new(Vector2::ZERO, size),
            opacity(Color::BLACK, 0.),
            14,
            edge,
            2,
        );
        rings
            .draw_line_ex(
                Vector2::new(half.x - 34., 1.),
                Vector2::new(half.x + 34., 1.),
                accent,
            )
            .width(2.5)
            .antialiased(true)
            .done();
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFcRadarNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFcRadarNode {
    fn draw(&mut self) {
        let mut p = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let size = p.get_size();
        let mut fill = theme(&p, "plate");
        fill.a = fill.a.max(0.62);
        if p.get("shape").stringify() == "circle" {
            p.draw_circle_ex(size * 0.5, size.x * 0.5, fill)
                .antialiased(true)
                .done();
        } else {
            plate(
                &mut p,
                Rect2::new(Vector2::ZERO, size),
                fill,
                14,
                opacity(Color::BLACK, 0.),
                0,
            );
        }
    }
}

#[godot_api]
impl GSSimFcRadarNode {
    #[func(gd_self)]
    fn _draw_rings(this: Gd<Self>) {
        let mut p = this.upcast::<Control>();
        if let Some(mut rings) = child(&p.clone().upcast(), "_rings") {
            rim(&mut p, &mut rings);
        }
    }
    #[func(gd_self)]
    fn _draw_north(this: Gd<Self>) {
        let p = this.upcast::<Control>();
        if let Ok(mut north) = p.get("_north").try_to::<Gd<Node2D>>() {
            north
                .draw_circle_ex(Vector2::ZERO, 8., theme(&p, "ink"))
                .antialiased(true)
                .done();
            north
                .draw_string_ex(&font(0), Vector2::new(-8., 4.), "N")
                .alignment(HorizontalAlignment::CENTER)
                .width(16.)
                .font_size(11)
                .modulate(theme(&p, "text"))
                .done();
        }
    }
    #[func(gd_self)]
    fn _draw_arrow(this: Gd<Self>) {
        let p = this.upcast::<Control>();
        if let Ok(mut arrow) = p.get("_arrow").try_to::<Gd<Node2D>>() {
            let mut points = PackedVector2Array::from([
                Vector2::new(0., -8.),
                Vector2::new(6., 6.),
                Vector2::new(0., 3.),
                Vector2::new(-6., 6.),
            ]);
            arrow.draw_colored_polygon(&points, theme(&p, "highlight"));
            points.push(Vector2::new(0., -8.));
            arrow.call(
                "draw_polyline",
                vslice![points, theme(&p, "ink"), 1.5, true],
            );
        }
    }
}
