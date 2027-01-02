//! Projected edit handles and labels.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, camera, field, flag};
use crate::stock::Stock;
use godot::classes::{Camera3D, Control, Font, IControl, camera_3d::ProjectionType};
use godot::prelude::*;
static GIZMO: Stock = Stock::new(
    "gs_game_map_edit_gizmo.gd",
    &["ready_camera", "ray_at", "handle_at", "handles", "_screen"],
);
static LOOK: Stock = Stock::new("gs_game_map_edit_look.gd", &["colour", "mono", "text_size"]);
const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (0, 2),
    (1, 3),
    (2, 3),
    (4, 5),
    (4, 6),
    (5, 7),
    (6, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];
fn unit(host: &Obj) -> f32 {
    field(host, "look").map_or(1., |look| crate::game_frame::num(&look, "unit") as f32)
}
fn value(row: &VarDictionary, key: &str) -> bool {
    row.get(key).is_some_and(|v| v.booleanize())
}
fn turned(row: &VarDictionary) -> Basis {
    let yaw = row
        .get("yaw")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default();
    Basis::from_axis_angle(Vector3::UP, (yaw as f32).to_radians())
}
fn primary(host: &Obj) -> VarDictionary {
    host.get("shapes")
        .to::<Array<VarDictionary>>()
        .iter_shared()
        .find(|row| value(row, "primary"))
        .unwrap_or_default()
}
pub(super) fn ready(host: &Obj) -> bool {
    if GIZMO.own(host) & 1 != 0 {
        return host.clone().call("ready_camera", &[]).booleanize();
    }
    camera(host).is_some_and(|cam| cam.is_instance_valid() && cam.is_inside_tree())
}
fn view(cam: &Gd<Camera3D>) -> Vector2 {
    cam.get_viewport()
        .map_or(Vector2::ZERO, |viewport| viewport.get_visible_rect().size)
}
fn screen(host: &Obj, cam: &Gd<Camera3D>, at: Vector3) -> Vector2 {
    let size = view(cam);
    let scale = if size.x > 0. && size.y > 0. {
        host.get("size").to::<Vector2>() / size
    } else {
        Vector2::ONE
    };
    cam.unproject_position(at) * scale
}
pub(super) fn ray(host: &Obj, at: Vector2) -> Array<Vector3> {
    if GIZMO.own(host) & 2 != 0 {
        return host.clone().call("ray_at", vslice![at]).to();
    }
    let Some(cam) = camera(host) else {
        return Array::new();
    };
    let size = host.get("size").to::<Vector2>();
    let spot = if size.x > 0. && size.y > 0. {
        at * (view(&cam) / size)
    } else {
        at
    };
    [cam.project_ray_origin(spot), cam.project_ray_normal(spot)]
        .into_iter()
        .collect()
}
fn length(host: &Obj, at: Vector3) -> f32 {
    let Some(cam) = camera(host).filter(|cam| cam.is_inside_tree()) else {
        return 1.;
    };
    let part = 90. * unit(host) / view(&cam).y.max(1.);
    if cam.get_projection() == ProjectionType::ORTHOGONAL {
        return cam.get_size() * part;
    }
    let depth = (at - cam.get_global_position())
        .dot(-cam.get_global_transform().basis.col_c())
        .max(cam.get_near() * 2.);
    2. * depth * (cam.get_fov().to_radians() * 0.5).tan() * part
}
type Handles = Dictionary<GString, Vector3>;
fn knobs(host: &Obj) -> Handles {
    let mut out = Handles::new();
    let row = primary(host);
    if row.is_empty() {
        return out;
    }
    let at = row.at("pos").to::<Vector3>();
    let reach = length(host, at);
    let flat = flag(host, "flat");
    let turn = turned(&row);
    out.set("move_x", at + Vector3::RIGHT * reach);
    out.set("move_y", at + Vector3::UP * reach);
    if !flat {
        out.set("move_z", at + Vector3::BACK * reach);
        if value(&row, "turns") {
            out.set("turn", at + turn * (Vector3::FORWARD * reach * 1.35));
        }
    }
    if value(&row, "resizes") {
        let size = row.at("size").to::<Vector3>();
        out.set(
            "size_x",
            at + turn * Vector3::new(size.x * 0.5, size.y * 0.5, 0.),
        );
        out.set("size_y", at + Vector3::UP * size.y);
        if !flat {
            out.set(
                "size_z",
                at + turn * Vector3::new(0., size.y * 0.5, size.z * 0.5),
            );
        }
    }
    out.set("move_ground", at);
    out
}
fn handles(host: &Obj) -> Handles {
    if GIZMO.own(host) & 8 != 0 {
        host.clone().call("handles", &[]).to()
    } else {
        knobs(host)
    }
}
fn hit(host: &Obj, at: Vector2) -> GString {
    let Some(cam) = camera(host).filter(|cam| cam.is_inside_tree()) else {
        return GString::new();
    };
    let Some(pos) = primary(host)
        .get("pos")
        .and_then(|v| v.try_to::<Vector3>().ok())
    else {
        return GString::new();
    };
    if cam.is_position_behind(pos) {
        return GString::new();
    }
    let reach = 9. * unit(host);
    let handles = handles(host);
    for name in ["size_x", "size_y", "size_z", "turn", "move_ground"] {
        if let Some(p) = handles.get(name)
            && !cam.is_position_behind(p)
            && screen(host, &cam, p).distance_to(at) <= reach
        {
            return GString::from(name);
        }
    }
    let centre = screen(host, &cam, pos);
    for name in ["move_x", "move_y", "move_z"] {
        let Some(p) = handles.get(name).filter(|p| !cam.is_position_behind(*p)) else {
            continue;
        };
        let axis = screen(host, &cam, p) - centre;
        let t = if axis.length_squared() > 0. {
            ((at - centre).dot(axis) / axis.length_squared()).clamp(0., 1.)
        } else {
            0.
        };
        if (centre + axis * t).distance_to(at) <= reach * 0.7 {
            return GString::from(name);
        }
    }
    GString::new()
}
pub(super) fn handle(host: &Obj, at: Vector2) -> GString {
    if GIZMO.own(host) & 4 != 0 {
        host.clone().call("handle_at", vslice![at]).to()
    } else {
        hit(host, at)
    }
}
struct Paint {
    host: Obj,
    canvas: Gd<Control>,
    cam: Gd<Camera3D>,
    look: Obj,
    tokens: Option<Obj>,
    scale: f32,
    hot: GString,
    font: Option<Gd<Font>>,
    text_size: i32,
}
impl Paint {
    fn new(host: Obj) -> Option<Self> {
        let cam = camera(&host).filter(|cam| cam.is_inside_tree())?;
        let look = field(&host, "look")?;
        let canvas = host.clone().cast::<Control>();
        let tokens = field(&look, "tokens");
        let scale = unit(&host);
        let hot = host.get("hot").to();
        let font = if LOOK.own(&look) & 2 != 0 {
            look.clone().call("mono", &[]).try_to::<Gd<Font>>().ok()
        } else {
            tokens
                .as_ref()
                .and_then(|t| t.clone().call("table_font", &[]).try_to::<Gd<Font>>().ok())
        }
        .or_else(|| canvas.get_theme_default_font());
        let px = tokens
            .as_ref()
            .map_or(15., |t| crate::game_frame::num(t, "font_size") as f32);
        let text_size = if LOOK.own(&look) & 4 != 0 {
            look.clone().call("text_size", vslice![3]).to::<i64>() as i32
        } else {
            ((px - 3.) * scale).round().max(1.) as i32
        };
        Some(Self {
            host,
            canvas,
            cam,
            look,
            tokens,
            scale,
            hot,
            font,
            text_size,
        })
    }
    fn tint(&self, name: &str, alpha: f32) -> Color {
        if LOOK.own(&self.look) & 1 != 0 {
            return self
                .look
                .clone()
                .call("colour", vslice![StringName::from(name), alpha])
                .to();
        }
        let mut tint = self
            .tokens
            .as_ref()
            .and_then(|t| t.get(name).try_to::<Color>().ok())
            .unwrap_or_else(|| self.canvas.get_theme_color("font_color"));
        tint.a *= alpha;
        tint
    }
    fn handle_tint(&self, key: &str, name: &str) -> Color {
        self.tint(if self.hot == key { "highlight" } else { name }, 1.)
    }
    fn at(&self, p: Vector3) -> Vector2 {
        screen(&self.host, &self.cam, p)
    }
    fn line(&mut self, a: Vector3, b: Vector3, tint: Color, width: f32) {
        if self.cam.is_position_behind(a) || self.cam.is_position_behind(b) {
            return;
        }
        let (a, b) = (self.at(a), self.at(b));
        self.canvas
            .draw_line_ex(a, b, tint)
            .width(width * self.scale)
            .antialiased(true)
            .done();
    }
    fn box_(&mut self, row: &VarDictionary, tint: Color, width: f32) {
        let b = row.at("box").to::<Aabb>();
        let turn = turned(row);
        let at = row.at("pos").to::<Vector3>();
        let corners: [Vector3; 8] = std::array::from_fn(|i| {
            let axes = Vector3::new(((i >> 2) & 1) as f32, ((i >> 1) & 1) as f32, (i & 1) as f32);
            at + turn * (b.position + b.size * axes)
        });
        for (a, b) in EDGES {
            self.line(corners[a], corners[b], tint, width);
        }
    }
    fn tag(&mut self, p: Vector3, text: GString) {
        let Some(font) = self.font.as_ref() else {
            return;
        };
        let extent = font
            .get_string_size_ex(&text)
            .font_size(self.text_size)
            .done();
        let box_ = Rect2::new(
            self.at(p) + Vector2::new(12., 8.) * self.scale,
            extent + Vector2::new(10., 4.) * self.scale,
        );
        let ink = self.tint("text", 1.);
        let plate = self.tint("background", 1.);
        let at = box_.position
            + Vector2::new(
                5. * self.scale,
                2. * self.scale + font.get_ascent_ex().font_size(self.text_size).done(),
            );
        self.canvas.draw_rect(box_, plate);
        self.canvas
            .draw_string_ex(font, at, &text)
            .font_size(self.text_size)
            .modulate(ink)
            .done();
    }

    fn handles(&mut self) {
        let Some(at) = primary(&self.host)
            .get("pos")
            .and_then(|v| v.try_to::<Vector3>().ok())
        else {
            return;
        };
        if self.cam.is_position_behind(at) {
            return;
        }
        let points = handles(&self.host);
        for (name, colour) in [
            ("move_x", "danger"),
            ("move_y", "good"),
            ("move_z", "accent"),
        ] {
            if let Some(p) = points.get(name) {
                let tint = self.handle_tint(name, colour);
                self.line(at, p, tint, 3.);
                if !self.cam.is_position_behind(p) {
                    let draw_circle_value = self.at(p);
                    self.canvas
                        .draw_circle(draw_circle_value, 5. * self.scale, tint);
                }
            }
        }
        if let Some(p) = points.get("turn") {
            let tint = self.handle_tint("turn", "tag_warn");
            let radius = at.distance_to(p);
            let mut last = at + Vector3::FORWARD * radius;
            for i in 1..=40 {
                let next = at
                    + Vector3::FORWARD.rotated(Vector3::UP, std::f32::consts::TAU * i as f32 / 40.)
                        * radius;
                self.line(last, next, tint, 1.5);
                last = next;
            }
            if !self.cam.is_position_behind(p) {
                let draw_circle_now = self.at(p);
                self.canvas
                    .draw_circle(draw_circle_now, 6. * self.scale, tint);
            }
        }
        for name in ["size_x", "size_y", "size_z", "move_ground"] {
            if let Some(p) = points.get(name)
                && !self.cam.is_position_behind(p)
            {
                let half = Vector2::ONE * 5. * self.scale;
                let rect = Rect2::new(self.at(p) - half, half * 2.);
                let text_now = self.handle_tint(name, "text");
                self.canvas.draw_rect(rect, text_now);
            }
        }
    }
    fn draw(&mut self) {
        let hover = self.host.get("hover_shape").to::<VarDictionary>();
        if !hover.is_empty() {
            self.box_(&hover, self.tint("text", 0.6), 1.);
            let p = hover.at("pos").to();
            if !self.cam.is_position_behind(p) {
                self.tag(p, self.host.get("hover_text").to());
            }
        }
        let radius = crate::game_frame::num(&self.host, "tag_distance") as f32;
        for tag in self
            .host
            .get("tags")
            .to::<Array<VarDictionary>>()
            .iter_shared()
        {
            let p = tag.at("pos").to();
            if !self.cam.is_position_behind(p)
                && (radius <= 0. || self.cam.get_global_position().distance_to(p) <= radius)
            {
                self.tag(p, tag.at("text").stringify());
            }
        }
        for shape in self
            .host
            .get("shapes")
            .to::<Array<VarDictionary>>()
            .iter_shared()
        {
            let primary = value(&shape, "primary");
            self.box_(
                &shape,
                self.tint(if primary { "highlight" } else { "accent" }, 1.),
                if primary { 2. } else { 1.5 },
            );
        }
        self.handles();
        if flag(&self.host, "crosshair") {
            let mid = self.canvas.get_size() * 0.5;
            let tint = self.tint("highlight", 1.);
            for way in [Vector2::LEFT, Vector2::RIGHT, Vector2::UP, Vector2::DOWN] {
                self.canvas
                    .draw_line_ex(
                        mid + way * 4. * self.scale,
                        mid + way * 11. * self.scale,
                        tint,
                    )
                    .width(2. * self.scale)
                    .antialiased(true)
                    .done();
            }
        }
        let area = self.host.get("marquee").to::<Rect2>();
        if area.size.x > 0. && area.size.y > 0. {
            let accent_now = self.tint("accent", 0.12);
            self.canvas.draw_rect(area, accent_now);
            let accent = self.tint("accent", 0.8);
            self.canvas
                .draw_rect_ex(area, accent)
                .filled(false)
                .width(1.)
                .done();
        }
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimMapEditGizmo {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimMapEditGizmo {
    fn process(&mut self, _delta: f64) {
        let mut host = self.to_gd().upcast::<Control>();
        let Some(cam) = host
            .get("camera")
            .try_to::<Gd<Camera3D>>()
            .ok()
            .filter(|cam| cam.is_inside_tree())
        else {
            return;
        };
        let at = cam.get_global_transform();
        let extent = if cam.get_projection() == ProjectionType::ORTHOGONAL {
            cam.get_size()
        } else {
            cam.get_fov()
        };
        if host.get("_seen").to::<Transform3D>() != at
            || host.get("_seen_size").to::<f64>() != f64::from(extent)
        {
            host.set("_seen", &at.to_variant());
            host.set("_seen_size", &extent.to_variant());
            host.queue_redraw();
        }
    }
    fn draw(&mut self) {
        if let Some(mut paint) = Paint::new(self.to_gd().upcast()) {
            paint.draw();
        }
    }
}
#[godot_api]
impl GSSimMapEditGizmo {
    #[func(gd_self)]
    fn ready_camera(this: Gd<Self>) -> bool {
        camera(&this.upcast()).is_some_and(|cam| cam.is_inside_tree())
    }
    #[func(gd_self)]
    fn primary_shape(this: Gd<Self>) -> VarDictionary {
        primary(&this.upcast())
    }
    #[func(gd_self)]
    fn handle_length(this: Gd<Self>, at: Vector3) -> f64 {
        f64::from(length(&this.upcast(), at))
    }
    #[func(gd_self)]
    fn _unit(this: Gd<Self>) -> f64 {
        f64::from(unit(&this.upcast()))
    }
    #[func(gd_self)]
    fn handles(this: Gd<Self>) -> Handles {
        knobs(&this.upcast())
    }
    #[func]
    fn _turned(shape: VarDictionary) -> Basis {
        turned(&shape)
    }
    #[func(gd_self)]
    fn handle_at(this: Gd<Self>, at: Vector2) -> GString {
        hit(&this.upcast(), at)
    }
    #[func(gd_self)]
    fn _screen(this: Gd<Self>, at: Vector3) -> Vector2 {
        let host = this.upcast::<Object>();
        camera(&host).map_or(Vector2::ZERO, |cam| screen(&host, &cam, at))
    }
    #[func(gd_self)]
    fn ray_at(this: Gd<Self>, at: Vector2) -> Array<Vector3> {
        let host = this.upcast::<Object>();
        let Some(cam) = camera(&host) else {
            return Array::new();
        };
        let size = host.get("size").to::<Vector2>();
        let spot = if size.x > 0. && size.y > 0. {
            at * (view(&cam) / size)
        } else {
            at
        };
        [cam.project_ray_origin(spot), cam.project_ray_normal(spot)]
            .into_iter()
            .collect()
    }
    #[func(gd_self)]
    fn inside(this: Gd<Self>, at: Vector3, area: Rect2) -> bool {
        let host = this.upcast::<Object>();
        camera(&host).is_some_and(|cam| {
            cam.is_inside_tree()
                && !cam.is_position_behind(at)
                && area.contains_point(screen(&host, &cam, at))
        })
    }
}
