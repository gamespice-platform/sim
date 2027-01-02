//! Instruments and crew list drawn from the last vehicle snapshot.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::{
    builtin::AnyArray,
    classes::{Control, Font, IControl},
    prelude::*,
};
use std::f32::consts::{PI, TAU};

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimVehicleHud {
    base: Base<Control>,
}

struct Hud<'a> {
    canvas: &'a mut Control,
    font: Option<Gd<Font>>,
    state: VarDictionary,
    ink: Color,
    warn: Color,
    shade: Color,
    k: f32,
    size: Vector2,
    c: Vector2,
}
fn text(row: &VarDictionary, key: &str) -> String {
    row.get(key)
        .map_or_else(String::new, |v| v.stringify().to_string())
}
fn alpha(mut colour: Color, a: f32) -> Color {
    colour.a = a;
    colour
}
impl Hud<'_> {
    fn n(&self, key: &str) -> f32 {
        self.state.get(key).map_or(0., |v| {
            v.try_to::<f32>()
                .unwrap_or_else(|_| v.try_to::<i64>().map_or(0., |n| n as f32))
        })
    }
    fn flag(&self, key: &str) -> bool {
        self.state.get(key).is_some_and(|v| v.booleanize())
    }
    fn label(&mut self, at: Vector2, value: &str, px: f32, colour: Color) {
        if let Some(font) = self.font.as_ref() {
            self.canvas
                .draw_string_ex(font, at, &GString::from(value))
                .font_size((px * self.k) as i32)
                .modulate(colour)
                .done();
        }
    }
    fn line(&mut self, from: Vector2, to: Vector2, width: f32) {
        self.canvas
            .draw_line_ex(from, to, self.ink)
            .width(width * self.k)
            .done();
    }
    fn optic(&mut self) {
        let half = Vector2::new(
            (self.size.x * 0.4).min(self.size.y * 0.68),
            self.size.y * 0.36,
        );
        let p = self.c - half;
        let end = self.c + half;
        let metal = Color::from_rgb(0.015, 0.018, 0.015);
        for rect in [
            Rect2::new(Vector2::ZERO, Vector2::new(self.size.x, p.y)),
            Rect2::new(
                Vector2::new(0., end.y),
                Vector2::new(self.size.x, self.size.y - end.y),
            ),
            Rect2::new(Vector2::new(0., p.y), Vector2::new(p.x, half.y * 2.)),
            Rect2::new(
                Vector2::new(end.x, p.y),
                Vector2::new(self.size.x - end.x, half.y * 2.),
            ),
        ] {
            self.canvas.draw_rect(rect, metal);
        }
        let cut = half.y * 0.22;
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let corner = self.c + half * Vector2::new(x, y);
                let points = [
                    corner,
                    corner - Vector2::RIGHT * x * cut,
                    corner - Vector2::DOWN * y * cut,
                ];
                self.canvas
                    .draw_colored_polygon(&PackedVector2Array::from(&points[..]), metal);
            }
        }
        self.canvas
            .draw_rect_ex(Rect2::new(p, half * 2.), alpha(self.ink, 0.25))
            .filled(false)
            .width(2.)
            .done();
    }
    fn crosshair(&mut self, kind: &str) {
        let k = self.k;
        let c = self.c;
        let (gap, reach) = if kind == "cannon" {
            (10., 26.)
        } else {
            (6., 16.)
        };
        for direction in [Vector2::UP, Vector2::DOWN, Vector2::LEFT, Vector2::RIGHT] {
            self.line(c + direction * gap * k, c + direction * reach * k, 1.5);
        }
        if kind == "cannon" {
            for i in 1..4 {
                let y = reach + i as f32 * 12.;
                self.line(
                    c + Vector2::new(-6., y) * k,
                    c + Vector2::new(6., y) * k,
                    1.,
                );
            }
        } else if kind == "missile" {
            self.canvas
                .draw_arc_ex(c, 40. * k, 0., TAU, 32, self.ink)
                .width(k)
                .done();
        }
        self.canvas.draw_circle(c, 1.5 * k, self.ink);
        if let Some(mark) = self
            .state
            .get("gun_mark")
            .and_then(|v| v.try_to::<Vector2>().ok())
        {
            self.canvas
                .draw_arc_ex(mark, 7. * k, 0., TAU, 24, self.ink)
                .width(1.5 * k)
                .done();
        }
    }
    fn panel(&mut self) {
        let k = self.k;
        let at = Vector2::new(self.c.x + 90. * k, self.size.y - 120. * k);
        self.canvas.draw_rect(
            Rect2::new(
                at - Vector2::new(10., 24.) * k,
                Vector2::new(240., 100.) * k,
            ),
            self.shade,
        );
        self.label(at, &text(&self.state, "name"), 18., self.ink);
        let health = if self.state.contains_key("health") {
            self.n("health").clamp(0., 1.)
        } else {
            1.
        };
        let bar = Rect2::new(at + Vector2::DOWN * 12. * k, Vector2::new(220., 10.) * k);
        self.canvas.draw_rect(bar, self.shade);
        self.canvas.draw_rect(
            Rect2::new(bar.position, Vector2::new(bar.size.x * health, bar.size.y)),
            if health < 0.3 { self.warn } else { self.ink },
        );
        if self.state.contains_key("ammo") {
            let reload = self.n("reload");
            let line = if reload > 0. {
                format!("RELOADING {reload:.1}")
            } else {
                format!("{} / {}", self.n("ammo") as i64, self.n("magazine") as i64)
            };
            self.label(
                at + Vector2::DOWN * 52. * k,
                &line,
                24.,
                if reload > 0. { self.warn } else { self.ink },
            );
        }
        let Some(seats) = self
            .state
            .get("seats")
            .and_then(|v| v.try_to::<AnyArray>().ok())
        else {
            return;
        };
        for (i, item) in seats.iter_shared().enumerate() {
            let Ok(seat) = item.try_to::<VarDictionary>() else {
                continue;
            };
            let rider = text(&seat, "rider");
            let mut line = format!("{}  {}", i + 1, text(&seat, "name"));
            if !rider.is_empty() {
                line.push_str("  ");
                line.push_str(&rider);
            }
            let mine = seat.get("mine").is_some_and(|v| v.booleanize());
            self.label(
                Vector2::new(24. * k, self.size.y * 0.62 + i as f32 * 22. * k),
                &line,
                16.,
                if mine {
                    self.ink
                } else {
                    alpha(self.ink, 0.55)
                },
            );
        }
    }
    fn indicator(&mut self) {
        let k = self.k;
        let at = Vector2::new(self.c.x, self.size.y - 90. * k);
        let view = self.n("view_yaw");
        let hull = view - self.n("hull_yaw");
        let turret = view - self.n("turret_yaw");
        self.canvas.draw_circle(at, 46. * k, self.shade);
        let points = [
            (-14., -24.),
            (14., -24.),
            (14., 24.),
            (-14., 24.),
            (-14., -24.),
        ]
        .map(|(x, y)| at + (Vector2::new(x, y) * k).rotated(hull));
        self.canvas
            .draw_polyline_ex(&PackedVector2Array::from(&points[..]), self.ink)
            .width(1.5 * k)
            .done();
        self.line(at, at + Vector2::UP.rotated(turret) * 40. * k, 3.);
        self.canvas.draw_circle(at, 8. * k, self.ink);
    }
    fn compass(&mut self, heading: f32) {
        let k = self.k;
        let at = Vector2::new(self.c.x, 88. * k);
        let start = ((heading - 45.) / 15.).ceil() as i32;
        for n in start..start + 6 {
            let degrees = (n * 15).rem_euclid(360);
            let x = (n as f32 * 15. - heading) * 3.5 * k;
            self.line(at + Vector2::new(x, 0.), at + Vector2::new(x, 8. * k), 1.);
            let label = if degrees % 90 == 0 {
                ["N", "E", "S", "W"][(degrees / 90) as usize].to_owned()
            } else {
                degrees.to_string()
            };
            self.label(
                at + Vector2::new(x - 8. * k, -4. * k),
                &label,
                14.,
                self.ink,
            );
        }
        self.line(
            at + Vector2::DOWN * 10. * k,
            at + Vector2::DOWN * 20. * k,
            2.,
        );
    }
    fn flight(&mut self) {
        let k = self.k;
        let c = self.c;
        let speed = (self.n("speed") * 3.6) as i64;
        let altitude = self.n("altitude") as i64;
        self.label(
            c + Vector2::new(-230., 6.) * k,
            &format!("{speed} km/h"),
            22.,
            self.ink,
        );
        self.label(
            c + Vector2::new(160., 6.) * k,
            &format!("ALT {altitude}"),
            22.,
            self.ink,
        );
        if self.state.contains_key("collective") {
            let rect = Rect2::new(c + Vector2::new(-230., 20.) * k, Vector2::new(70., 24.) * k);
            self.canvas
                .draw_rect_ex(rect, self.ink)
                .filled(false)
                .width(k)
                .done();
            let percent = (self.n("collective") * 100.) as i64;
            self.label(
                rect.position + Vector2::new(6., 18.) * k,
                &format!("{percent}%"),
                18.,
                self.ink,
            );
        }
        if self.state.contains_key("heading") {
            self.compass(self.n("heading"));
        }
        let pitch = self.n("pitch");
        let roll = self.n("roll");
        self.canvas
            .draw_arc_ex(
                c,
                190. * k,
                -PI * 0.5 - PI / 3.,
                -PI * 0.5 + PI / 3.,
                32,
                alpha(self.ink, 0.4),
            )
            .width(k)
            .done();
        for tick in -2..=2 {
            let way = Vector2::UP.rotated((tick as f32 * 30.).to_radians());
            self.line(c + way * 190. * k, c + way * 198. * k, 1.);
        }
        let bank = Vector2::UP.rotated(roll);
        self.line(c + bank * 176. * k, c + bank * 188. * k, 3.);
        for rung in -6..=6 {
            let y = (pitch - (rung as f32 * 10.).to_radians()) * 320. * k;
            if y.abs() > 170. * k {
                continue;
            }
            let half = if rung == 0 { 90. } else { 45. };
            for side in [-1., 1.] {
                let from = Vector2::new(side * 30. * k, y).rotated(roll);
                let to = Vector2::new(side * (30. + half) * k, y).rotated(roll);
                self.line(c + from, c + to, 1.);
            }
        }
    }
}

#[godot_api]
impl IControl for GSSimVehicleHud {
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let state = view.get("_state").to::<VarDictionary>();
        if state.is_empty() {
            return;
        }
        let size = view.get_size();
        let mut hud = Hud {
            font: view.get_theme_default_font(),
            ink: view.get("ink").to(),
            warn: view.get("warn").to(),
            shade: view.get("shade").to(),
            canvas: &mut view,
            state,
            size,
            c: size * 0.5,
            k: (size.x / 1280.).min(size.y / 720.).clamp(0.5, 3.),
        };
        if hud.flag("optic") {
            hud.optic();
        }
        let kind = text(&hud.state, "kind");
        if !kind.is_empty() {
            hud.crosshair(&kind);
        }
        hud.panel();
        if hud.state.contains_key("turret_yaw") {
            hud.indicator();
        }
        if hud.flag("flies") {
            hud.flight();
        }
        let warning = text(&hud.state, "warning");
        if !warning.is_empty() {
            hud.label(
                Vector2::new(hud.c.x - 200. * hud.k, size.y * 0.24),
                &warning,
                26.,
                hud.warn,
            );
        }
    }
}
