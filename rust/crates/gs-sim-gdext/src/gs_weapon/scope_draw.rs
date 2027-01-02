//! Shared scope artwork. The lens and the thermal effect use the same projected
//! ocular, including the camera-to-canvas conversion on a stretched viewport.
use super::scope_lens::GSSimScopeLens;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::runtime_nodes::GSSimWeaponScopeNode;
use crate::stock::Stock;
use godot::classes::{
    Camera3D, Control, DisplayServer, Engine, RenderingServer, SubViewport, Texture2D,
};
use godot::prelude::*;
use std::f32::consts::{FRAC_PI_2, TAU};
type Overlay = Gd<Control>;
static DRAW: Stock = Stock::new(
    "gs_weapon_scope_overlay.gd",
    &[
        "_draw_lens",
        "_draw_rim",
        "_draw_reticle",
        "_draw_corners",
        "_draw_edge_shadow",
        "_shown",
    ],
);
static ARENA: Stock = Stock::new(
    "aw_scope_overlay.gd",
    &[
        "glass_circle",
        "lens_picture",
        "_body_lens",
        "_draw_shade",
        "_draw_lens_at",
        "_draw_reticle_pass",
        "_to_overlay",
    ],
);
static SHARED: Stock = Stock::new("gs_weapon_scope_overlay.gd", &["lens_active"]);
fn value(p: &Overlay, key: &str) -> f32 {
    num(&p.clone().upcast(), key) as f32
}
fn tint(p: &Overlay, key: &str, fade: f32) -> Color {
    let mut c = p.get(key).to::<Color>();
    c.a *= fade;
    c
}
fn polar(a: f32) -> Vector2 {
    Vector2::new(a.cos(), a.sin())
}
pub(super) fn active(p: &Overlay) -> bool {
    if SHARED.own(p) != 0 {
        return p.clone().call("lens_active", &[]).booleanize();
    }
    stock_active(p)
}
fn stock_active(p: &Overlay) -> bool {
    whole(&p.clone().upcast(), "mode") == 1
        && value(p, "fraction") > 0.
        && value(p, "clear") < 1.
        && p.get("_source")
            .try_to::<Gd<Camera3D>>()
            .is_ok_and(|c| c.is_instance_valid())
        && DisplayServer::singleton().get_name() != "headless"
}

pub(super) fn frame(p: &Overlay) -> i64 {
    let held =
        obj(&p.clone().upcast(), "_native_glass").map_or(-1, |glass| whole(&glass, "test_frame"));
    if held >= 0 {
        held
    } else {
        i64::from(Engine::singleton().get_frames_drawn())
    }
}

pub(crate) fn picture(p: &Overlay) -> Option<Gd<Texture2D>> {
    if ARENA.own(p) & 2 != 0 {
        return p.clone().call("lens_picture", &[]).try_to().ok();
    }
    stock_picture(p)
}
fn stock_picture(p: &Overlay) -> Option<Gd<Texture2D>> {
    let port = p.get("_port").try_to::<Gd<SubViewport>>().ok()?;
    if !active(p) {
        return None;
    }
    if ARENA.extends(p) {
        let armed = whole(&p.clone().upcast(), "_lens_armed");
        if armed < 0 || frame(p) <= armed {
            return None;
        }
    }
    port.get_texture().map(|tex| tex.upcast())
}

fn ocular(p: &Overlay) -> Option<(Vector2, f32)> {
    if ARENA.own(p) & 4 != 0 {
        let row = crate::any_dict::element(&p.clone().call("_body_lens", &[]));
        return Some((
            row.get("centre")?.to(),
            crate::game_frame::float(&row.get("radius")?) as f32,
        ));
    }
    let view = obj(&p.clone().upcast(), "_body_view")?;
    let camera = p.get("_source").try_to::<Gd<Camera3D>>().ok()?;
    if !camera.is_inside_tree() {
        return None;
    }
    let points = super::scope_lens::ocular_points(view)?;
    if camera.is_position_behind(points[0]) {
        return None;
    }
    let screen = camera.get_viewport()?.get_visible_rect().size;
    let size = p.get_size();
    let project = |v| {
        let xy = camera.unproject_position(v);
        if ARENA.own(p) & 64 != 0 {
            return p.clone().call("_to_overlay", vslice![xy]).to();
        }
        if screen.x <= 0. || screen.y <= 0. {
            xy
        } else {
            xy / screen * size
        }
    };
    let centre = project(points[0]);
    let r = centre
        .distance_to(project(points[1]))
        .max(size.y * value(p, "body_min_radius"));
    (r > 0.5).then_some((centre, r))
}

fn flat(p: &Overlay, lens: bool, arena: bool) -> (Vector2, f32) {
    let size = p.get_size();
    let radius = size.x.min(size.y)
        * 0.5
        * value(p, "lens_scale")
        * value(p, if lens { "lens_circle" } else { "circle" });
    let shift = if arena {
        p.get("motion").to::<Vector2>() * radius
    } else {
        Vector2::ZERO
    };
    (size * 0.5 + shift, radius)
}

pub(crate) fn circle(p: &Overlay) -> Vector3 {
    if ARENA.own(p) & 1 != 0 {
        return p.clone().call("glass_circle", &[]).to();
    }
    stock_circle(p)
}
fn stock_circle(p: &Overlay) -> Vector3 {
    if value(p, "fraction") <= 0. {
        return Vector3::ZERO;
    }
    let lens = whole(&p.clone().upcast(), "mode") == 1;
    let (centre, r) =
        if lens { ocular(p) } else { None }.unwrap_or_else(|| flat(p, lens, ARENA.extends(p)));
    Vector3::new(centre.x, centre.y, r)
}

fn shade(p: &mut Overlay, centre: Vector2, r: f32, reach: f32, opacity: f32) {
    if ARENA.own(p) & 8 != 0 {
        p.call("_draw_shade", vslice![centre, r, reach]);
        return;
    }
    let alpha = value(p, "shade") * opacity * (1. - value(p, "_shade_clear"));
    if alpha <= 0. || r <= 0.5 {
        return;
    }
    let middle = r * reach;
    let far = middle.max(p.get_size().length()) * 1.1;
    let mut points = PackedVector2Array::new();
    let mut colors = PackedColorArray::new();
    let mut indices = PackedInt32Array::new();
    points.resize(288);
    colors.resize(288);
    indices.resize(1152);
    let points_slice = points.as_mut_slice();
    let color_slice = colors.as_mut_slice();
    let index_slice = indices.as_mut_slice();
    for i in 0..96 {
        let dir = polar(TAU * i as f32 / 96.);
        let a = i * 3;
        let b = (i + 1) % 96 * 3;
        for (offset, distance) in [r, middle, far].into_iter().enumerate() {
            points_slice[a + offset] = centre + dir * distance;
            color_slice[a + offset] = Color::from_rgba(
                0.,
                0.,
                0.,
                if offset == 0 && reach > 1. { 0. } else { alpha },
            );
        }
        for j in 0..2 {
            let first = (a + j) as i32;
            let next = (b + j) as i32;
            let start = i * 12 + j * 6;
            index_slice[start..start + 6].copy_from_slice(&[
                first,
                first + 1,
                next + 1,
                first,
                next + 1,
                next,
            ]);
        }
    }
    RenderingServer::singleton().call(
        "canvas_item_add_triangle_array",
        vslice![p.get_canvas_item(), indices, points, colors],
    );
}

fn surround(p: &mut Overlay, centre: Vector2, r: f32, fade: f32) {
    let size = p.get_size();
    let color = tint(p, "surround_colour", fade);
    let x = centre.x - r;
    let y = centre.y - r;
    for rect in [
        Rect2::new(Vector2::ZERO, Vector2::new(x, size.y)),
        Rect2::new(
            Vector2::new(centre.x + r, 0.),
            Vector2::new(size.x - centre.x - r, size.y),
        ),
        Rect2::new(Vector2::new(x, 0.), Vector2::new(2. * r, y)),
        Rect2::new(
            Vector2::new(x, centre.y + r),
            Vector2::new(2. * r, size.y - centre.y - r),
        ),
    ] {
        p.draw_rect(rect, color);
    }
    if DRAW.own(p) & 8 != 0 {
        p.call("_draw_corners", vslice![centre, r, color]);
        return;
    }
    for corner in 0..4 {
        let start = corner as f32 * FRAC_PI_2;
        let mut points = PackedVector2Array::new();
        points.push(centre + polar(start + FRAC_PI_2 * 0.5) * r * std::f32::consts::SQRT_2);
        for i in 0..=24 {
            points.push(centre + polar(start + FRAC_PI_2 * i as f32 / 24.) * r);
        }
        p.draw_colored_polygon(&points, color);
    }
}

fn lens(p: &mut Overlay, centre: Vector2, r: f32, fade: f32, arena: bool) {
    let picture = picture(p);
    if arena && picture.is_none() && active(p) {
        return;
    }
    let mut points = PackedVector2Array::new();
    let mut uvs = PackedVector2Array::new();
    for i in 0..72 {
        let dir = polar(TAU * i as f32 / 72.);
        points.push(centre + dir * r);
        uvs.push(Vector2::new(0.5, 0.5) + dir * 0.5);
    }
    if let Some(texture) = picture {
        p.call(
            "draw_colored_polygon",
            vslice![points, Color::from_rgba(1., 1., 1., fade), uvs, texture],
        );
    } else {
        p.draw_colored_polygon(&points, Color::from_rgba(0.02, 0.03, 0.03, 0.55 * fade));
    }
}

fn rim(p: &mut Overlay, centre: Vector2, r: f32, unit: f32, fade: f32) {
    let thick = (r * value(p, "rim_width")).max(2.);
    if DRAW.own(p) & 2 != 0 {
        p.call("_draw_rim", vslice![centre, r, unit]);
        return;
    }
    let metal = tint(p, "rim_colour", fade);
    let shift = value(p, "fringe") * unit;
    let mut arc = |radius, color, width| {
        p.draw_arc_ex(centre, radius, 0., TAU, 128, color)
            .width(width)
            .antialiased(true)
            .done();
    };
    arc(r - thick * 0.5, metal, thick);
    arc(
        r - thick - 1.,
        Color::from_rgba(0.55, 0.6, 0.65, 0.18 * fade),
        unit.max(1.),
    );
    if shift > 0. {
        let width = (unit * 1.5).max(1.);
        arc(
            r - thick - shift,
            Color::from_rgba(1., 0.25, 0.2, 0.16 * fade),
            width,
        );
        arc(
            r - thick - 2. * shift,
            Color::from_rgba(0.2, 0.4, 1., 0.14 * fade),
            width,
        );
    }
}

fn duplex(p: &mut Overlay, c: Vector2, r: f32, unit: f32, line: Color) {
    let reach = r - (r * value(p, "rim_width")).max(2.);
    let thin = (value(p, "reticle_width") * unit).max(1.);
    let ticks = flag(&p.clone().upcast(), "mil_ticks");
    let mut mark = |a, b, w| {
        p.draw_line_ex(c + a, c + b, line)
            .width(w)
            .antialiased(true)
            .done();
    };
    for direction in [Vector2::LEFT, Vector2::RIGHT, Vector2::UP, Vector2::DOWN] {
        let stop = if direction == Vector2::UP {
            reach
        } else {
            reach * 0.38
        };
        mark(direction * 2. * unit, direction * stop, thin);
    }
    for d in [Vector2::LEFT, Vector2::RIGHT, Vector2::DOWN] {
        mark(d * reach * 0.38, d * reach, thin * 4.);
    }
    if ticks {
        for i in 1..8 {
            let half = reach * if i % 2 == 0 { 0.018 } else { 0.011 };
            let distance = reach * 0.045 * i as f32;
            for along in [-distance, distance] {
                mark(Vector2::new(along, -half), Vector2::new(along, half), thin);
                mark(Vector2::new(-half, along), Vector2::new(half, along), thin);
            }
        }
    }
    p.draw_circle_ex(c, (thin * 0.8).max(1.), line)
        .antialiased(true)
        .done();
}

fn reticle(p: &mut Overlay, centre: Vector2, r: f32, unit: f32, fade: f32, arena: bool) {
    if DRAW.own(p) & 4 != 0 {
        p.call("_draw_reticle", vslice![centre, r, unit]);
        return;
    }
    let dark = tint(p, "reticle_colour", fade);
    if !arena {
        duplex(p, centre, r, unit, dark);
        return;
    }
    let halo = tint(p, "reticle_halo", fade);
    let shift = (value(p, "reticle_halo_width") * unit).max(1.);
    let mut pass = |at: Vector2, color: Color| {
        if ARENA.own(p) & 32 != 0 {
            p.call("_draw_reticle_pass", vslice![at, r, unit, color]);
        } else {
            duplex(p, at, r, unit, color);
        }
    };
    for y in [-shift, shift] {
        for x in [-shift, shift] {
            pass(centre + Vector2::new(x, y), halo);
        }
    }
    pass(centre, dark);
}

pub(crate) fn draw(p: &mut Overlay) {
    let fraction = value(p, "fraction");
    if fraction <= 0. {
        return;
    }
    let arena = ARENA.extends(p);
    let lens_mode = whole(&p.clone().upcast(), "mode") == 1;
    let body = if arena && lens_mode { ocular(p) } else { None };
    let (centre, r) = body.unwrap_or_else(|| flat(p, lens_mode, arena));
    if arena && lens_mode {
        shade(p, centre, r, if body.is_some() { 2. } else { 1. }, fraction);
    }
    let clear = value(p, "clear");
    if clear >= 1. && body.is_none() {
        return;
    }
    let alpha = fraction * (1. - clear);
    let unit = p.get_size().y / 1080.;
    if lens_mode {
        if arena && ARENA.own(p) & 16 != 0 {
            p.call("_draw_lens_at", vslice![centre, r]);
            return;
        }
        if DRAW.own(p) & 1 != 0 {
            p.call("_draw_lens", &[]);
            return;
        }
        lens(p, centre, r, alpha, arena);
    } else {
        surround(p, centre, r, alpha);
    }
    let strength = if lens_mode { alpha } else { fraction };
    let glass = tint(p, "glass_tint", strength);
    if glass.a > 0. {
        p.draw_circle_ex(centre, r, glass).antialiased(true).done();
    }
    let vignette = value(p, "vignette");
    if vignette > 0. {
        if DRAW.own(p) & 16 != 0 {
            p.call("_draw_edge_shadow", vslice![centre, r, strength]);
        } else {
            let count = ((r * vignette * 0.5) as i32).clamp(16, 120);
            let band = r * vignette / count as f32;
            for i in 0..count {
                let t = i as f32 / count as f32;
                let radius = r * (1. - vignette) + band * (i as f32 + 0.5);
                let color = Color::from_rgba(0., 0., 0., 0.55 * t * t * strength);
                p.draw_arc_ex(centre, radius, 0., TAU, 128, color)
                    .width(band + 0.5)
                    .antialiased(true)
                    .done();
            }
        }
    }
    let fade = if DRAW.own(p) & 32 != 0 {
        p.call("_shown", &[]).to::<f64>() as f32
    } else {
        alpha
    };
    rim(p, centre, r, unit, fade);
    reticle(p, centre, r, unit, fade, arena);
}

#[godot_api(secondary)]
impl GSSimWeaponScopeNode {
    #[func(gd_self)]
    fn glass_circle(this: Gd<Self>) -> Vector3 {
        stock_circle(&this.upcast())
    }
    #[func(gd_self)]
    fn lens_picture(this: Gd<Self>) -> Option<Gd<Texture2D>> {
        stock_picture(&this.upcast())
    }
    #[func(gd_self)]
    fn lens_active(this: Gd<Self>) -> bool {
        stock_active(&this.upcast())
    }
    #[func(gd_self)]
    fn _shown(this: Gd<Self>) -> f64 {
        let p = this.upcast::<Control>();
        f64::from(value(&p, "fraction") * (1. - value(&p, "clear")))
    }
}

#[godot_api(secondary)]
impl GSSimScopeLens {
    /// The scope body's ocular on [param overlay], `{centre, radius}` in its canvas units; empty with no body to see.
    #[func]
    fn body_lens(overlay: Gd<Control>) -> VarDictionary {
        ocular(&overlay).map_or_else(VarDictionary::new, |(centre, radius)| {
            vdict! { "centre" => centre, "radius" => radius }
        })
    }

    /// The arena scope's reticle alone, on an overlay that is drawing.
    #[func]
    fn draw_reticle(mut overlay: Gd<Control>, centre: Vector2, radius: f32, unit: f32) {
        reticle(&mut overlay, centre, radius, unit, 1.0, true);
    }
}
