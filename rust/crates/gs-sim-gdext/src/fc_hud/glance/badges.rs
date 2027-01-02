// scripts read these properties by their underscore names
#![allow(non_snake_case)]
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::game_frame::float;
use godot::classes::{HBoxContainer, IHBoxContainer};
use godot::global::HorizontalAlignment;

const CENTER: HorizontalAlignment = HorizontalAlignment::CENTER;

fn tag(p: &mut Piece) {
    let reveal = num(&p.clone().upcast(), "_reveal") as f32;
    if flag(&p.clone().upcast(), "_bright") || reveal <= 0. {
        return;
    }
    let Some(points) = child(&p.clone().upcast(), "_points") else {
        return;
    };
    let name = child(&p.clone().upcast(), "_name");
    let last = name.as_ref().unwrap_or(&points);
    let width = (last.get_position().x + last.get_size().x + 24.) * (1. - (1. - reveal).powi(3));
    let tint = accent(p);
    let bg = theme(p, "plate");
    let x = -12.;
    let y = (p.get_size().y - 28.) * 0.5;
    let right = x + width;
    let bottom = y + 28.;
    let cut = width.min(8.);
    let a = Vector2::new(x, bottom);
    let b = Vector2::new(right - cut, bottom);
    let c = Vector2::new(right, bottom - cut);
    if width > cut {
        let shape = PackedVector2Array::from([Vector2::new(x, y), Vector2::new(right, y), c, b, a]);
        let solid = opacity(bg, bg.a * 0.85);
        let thin = opacity(bg, bg.a * 0.35);
        let colors = PackedColorArray::from([solid, thin, thin, thin, solid]);
        p.draw_polygon(&shape, &colors);
    }
    p.draw_rect(Rect2::new(Vector2::new(x, y), Vector2::new(2., 28.)), tint);
    p.call(
        "draw_polyline_colors",
        vslice![
            PackedVector2Array::from([a, b]),
            PackedColorArray::from([opacity(tint, 0.6), opacity(tint, 0.05)]),
            1.0
        ],
    );
    p.draw_line_ex(b, c, opacity(tint, 0.7))
        .width(1.)
        .antialiased(true)
        .done();

    if let Some(name) = name
        && reveal >= 1.
    {
        let x = name.get_position().x - 11.;
        p.draw_line_ex(
            Vector2::new(x - 3., bottom - 8.),
            Vector2::new(x + 3., y + 8.),
            opacity(tint, 0.45),
        )
        .width(1.)
        .antialiased(true)
        .done();
    }
    if reveal < 1. {
        p.draw_rect(
            Rect2::new(Vector2::new(right - 2., y), Vector2::new(2., 28. - cut)),
            opacity(tint.lightened(0.5), 0.9),
        );
    }
}

#[derive(GodotClass)]
#[class(base=HBoxContainer,init)]
pub struct GSSimFcKillTag {
    base: Base<HBoxContainer>,
    #[var]
    _points: Option<Gd<godot::classes::Label>>,
    #[var]
    _name: Option<Gd<godot::classes::Label>>,
    #[var]
    _bright: bool,
    #[var]
    _reveal: f64,
}
#[godot_api]
impl IHBoxContainer for GSSimFcKillTag {
    fn ready(&mut self) {
        let mut p = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        dress(&mut p);
    }
    fn draw(&mut self) {
        let mut p = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        tag(&mut p);
    }
}

fn hex(at: Vector2, r: f32, n: usize) -> PackedVector2Array {
    let mut points = PackedVector2Array::new();
    for i in 0..n {
        let theta = std::f32::consts::TAU * (i % 6) as f32 / 6. - std::f32::consts::FRAC_PI_2;
        points.push(at + Vector2::new(theta.cos(), theta.sin()) * r);
    }
    points
}

fn emblem(p: &mut Piece, raw: &Variant, at: Vector2, side: f32, tint: Color) {
    if let Ok(tex) = raw.try_to::<Gd<Texture2D>>() {
        let extent = Vector2::new(side, side);
        p.draw_texture_rect_ex(&tex, Rect2::new(at - extent * 0.5, extent), false)
            .modulate(tint)
            .done();
    }
}

fn medal(p: &mut Piece, m: VarDictionary, at: Vector2, age: f32, arcade: bool) {
    let fade = ((3.12 - age) / 0.5).clamp(0., 1.);
    let t = (age / 0.22).min(1.);
    let color = m.at("colour").to::<Color>();
    let label = m.at("label").stringify();
    let tally = match m.at("medal").to::<i64>() {
        2 => "2",
        3 => "3",
        4 => "4+",
        _ => "",
    };
    let white = opacity(Color::WHITE, fade);
    if arcade {
        let grow = if t < 0.6 {
            0.2 + 1.1 * t / 0.6
        } else {
            1.3 - 0.3 * (t - 0.6) / 0.4
        };
        let r = 30. * grow;
        p.draw_circle(
            at + Vector2::new(0., 3.),
            r + 4.,
            opacity(Color::BLACK, 0.35 * fade),
        );
        p.draw_circle(at, r + 3.5, opacity(Color::WHITE, 0.92 * fade));
        p.draw_circle(at, r, opacity(color.darkened(0.25), fade));
        p.draw_circle(
            at - Vector2::new(0., r * 0.12),
            r * 0.86,
            opacity(color, fade),
        );
        emblem(p, &m.at("icon"), at, r * 1.4, white);
        if !tally.is_empty() {
            let badge = at + Vector2::new(r * 0.72, r * 0.62);
            p.draw_circle(badge, 12. * grow, white);
            p.draw_circle(badge, 10. * grow, opacity(color.darkened(0.35), fade));
            text(
                p,
                1,
                badge + Vector2::new(-20., 5. * grow),
                &tally.into(),
                (14. * grow) as i32,
                white,
                CENTER,
                40.,
                0,
            );
        }
        text(
            p,
            2,
            at + Vector2::new(-90., r + 26.),
            &GString::from(&format!("{label}!")),
            (20. * grow.min(1.15)) as i32,
            white,
            CENTER,
            180.,
            6,
        );
        return;
    }

    let eased = 1. - (1. - t).powi(3);
    let alpha = eased * fade;
    let r = 30. * (1.35 - 0.35 * eased);
    let edge = accent(p);
    let tint = color.lightened(0.25).lerp(edge, 0.8);
    let fill = theme(p, "plate");
    p.draw_colored_polygon(&hex(at, r, 6), opacity(fill, fill.a * alpha));
    for (radius, intensity, width) in [(r, 0.9, 1.5), (r - 4., 0.22, 1.)] {
        p.call(
            "draw_polyline",
            vslice![
                hex(at, radius, 7),
                opacity(tint, intensity * alpha),
                width,
                true
            ],
        );
    }
    let ring = age / 0.55;
    if ring < 1. {
        p.call(
            "draw_polyline",
            vslice![
                hex(at, 30. + 14. * ring, 7),
                opacity(edge, 0.5 * (1. - ring) * fade),
                1.,
                true
            ],
        );
    }
    emblem(
        p,
        &m.at("icon"),
        at,
        r * 1.1,
        opacity(tint.lightened(0.4), alpha),
    );
    let ink = opacity(theme(p, "text"), alpha);
    if !tally.is_empty() {
        let chip = Rect2::new(at + Vector2::new(r * 0.55, r * 0.4), Vector2::new(24., 16.));
        p.draw_rect(chip, opacity(fill, alpha));
        p.draw_rect_ex(chip, opacity(tint, 0.9 * alpha))
            .filled(false)
            .width(1.)
            .done();
        text(
            p,
            3,
            chip.position + Vector2::new(0., 12.5),
            &GString::from(&format!("x{tally}")),
            12,
            ink,
            CENTER,
            24.,
            0,
        );
    }
    text(
        p,
        3,
        at + Vector2::new(-90., 52.),
        &GString::from(&label.to_string().to_uppercase()),
        13,
        ink,
        CENTER,
        180.,
        5,
    );
    let half = 14. * eased;
    p.draw_line(
        at + Vector2::new(-half, 59.),
        at + Vector2::new(half, 59.),
        opacity(edge, 0.8 * alpha),
    );
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFcMedalRow {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFcMedalRow {
    fn draw(&mut self) {
        let mut p = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let size = p.get_size();
        let y = num(&p.clone().upcast(), "centre_y") as f32;
        let centre = Vector2::new(size.x * 0.5, if y < 0. { size.y * 0.27 } else { y });
        let arcade = bright(&p);
        for raw in p.get("shown").to::<AnyArray>().iter_shared() {
            let m = raw.to::<VarDictionary>();
            let age = float(&m.at("age")) as f32;
            let x = float(&m.at("x")) as f32;
            if age >= 0. && !x.is_nan() {
                medal(&mut p, m, centre + Vector2::new(x, 0.), age, arcade);
            }
        }
    }
}
#[godot_api]
impl GSSimFcKillTag {
    #[func(gd_self)]
    fn setup(this: Gd<Self>, points: GString, victim: GString) {
        let mut row = this.upcast::<HBoxContainer>();
        row.set("mouse_filter", &2i64.to_variant());
        row.add_theme_constant_override("separation", 22);
        for (key, words) in [("_points", points), ("_name", victim)] {
            if words.is_empty() && key == "_name" {
                continue;
            }
            let mut label = godot::classes::Label::new_alloc();
            label.set_text(&words);
            label.set("mouse_filter", &2i64.to_variant());
            label.set("vertical_alignment", &1i64.to_variant());
            if key == "_name" {
                label.set("visible_characters_behavior", &1i64.to_variant());
            }
            row.add_child(&label);
            row.set(key, &label.to_variant());
        }
    }
}
fn dress(row: &mut Piece) {
    let arcade = bright(row);
    row.set("_bright", &arcade.to_variant());
    let tint = if arcade {
        theme(row, "highlight")
    } else {
        accent(row)
    };
    for (key, color, size) in [("_points", tint, 20), ("_name", theme(row, "text"), 17)] {
        if let Some(mut label) = child(&row.clone().upcast(), key) {
            label.add_theme_font_override("font", &font(if arcade { 2 } else { 4 }));
            label.add_theme_font_size_override("font_size", if arcade { 22 } else { size });
            label.add_theme_color_override("font_color", color);
            label.add_theme_color_override("font_outline_color", theme(row, "ink"));
            label.add_theme_constant_override("outline_size", if arcade { 7 } else { 3 });
            if key == "_name" && !arcade {
                label.set("visible_ratio", &0f64.to_variant());
            }
        }
    }
    if arcade {
        row.set("_reveal", &1f64.to_variant());
    }
}
pub(in crate::fc_hud) fn popup(hud: &mut Obj, points: GString, tail: GString, life: f64) {
    let Ok(mut host) = hud.clone().try_cast::<Control>() else {
        return;
    };
    let mut row = GSSimFcKillTag::new_alloc();
    GSSimFcKillTag::setup(row.clone(), points, tail);
    row.call("set_anchors_and_offsets_preset", vslice![8i64]);
    let size = host.get_size();
    let left = if flag(hud, "_scoped") {
        size.x.min(size.y) * 0.32 + 12.
    } else {
        64.
    };
    let mut rows = hud.get("_popups").to::<VarArray>();
    let top = -16. - 34. * rows.len() as f32;
    for (key, value) in [
        ("offset_left", left),
        ("offset_right", left + 464.),
        ("offset_top", top),
        ("offset_bottom", top + 32.),
    ] {
        row.set(key, &value.to_variant());
    }
    host.add_child(&row);
    rows.push(&varray![&row, 0f64, life].to_variant());
}
