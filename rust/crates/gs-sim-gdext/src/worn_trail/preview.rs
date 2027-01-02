// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::classes::{Control, IControl, RenderingServer, Texture2D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::worn::{Look, Rules, Worn};

const SAMPLES: usize = 48;
static PREVIEW: Stock = Stock::new("gs_trail_preview.gd", &["path_at", "geometry"]);

fn path(size: Vector2, at: f64) -> Vector2 {
    size * 0.5
        + Vector2::new(
            (at * 1.7).sin() as f32 * size.x * 0.36,
            (at * 2.9 + 0.6).sin() as f32 * size.y * 0.28,
        )
}

fn geometry(view: &mut Gd<Control>) -> VarDictionary {
    let size = view.get_size();
    let span = view.get("lifetime").to::<f64>().max(0.2);
    let t = view.get("t").to::<f64>();
    let custom = PREVIEW.own(view) & 1 != 0;
    let rules = Rules {
        lifetime: span,
        ..Rules::default()
    };
    let mut worn = Worn::default();
    let mut clock = 0.0;
    for i in 0..SAMPLES {
        let progress = span * i as f64 / (SAMPLES - 1) as f64;
        let at = t - (span - progress);
        let p = if custom {
            view.call("path_at", &[at.to_variant()]).to()
        } else {
            path(size, at)
        };
        worn.age(progress - clock, span);
        clock = progress;
        worn.record(Vec3::new(p.x, p.y, 0.), &rules, false);
    }
    let look = Look {
        width: view.get("width_m").to::<f64>().clamp(0.05, 2.0) * 46.,
        fade: span,
        color: [1.; 4],
        lift: 0.,
    };
    let mut strip = Vec::with_capacity(SAMPLES * 2);
    worn.strip(
        &look,
        Some(Vec3::new(size.x * 0.5, size.y * 0.5, 100000.)),
        &mut strip,
    );
    let vertices: PackedVector2Array = strip.iter().map(|v| Vector2::new(v.at.x, v.at.y)).collect();
    let uvs: PackedVector2Array = strip
        .iter()
        .map(|v| Vector2::new(v.uv[0], v.uv[1]))
        .collect();
    let alphas: PackedFloat32Array = strip.iter().map(|v| v.color[3]).collect();
    vdict! {"vertices" => &vertices,"uvs" => &uvs,"alphas" => &alphas}
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimTrailPreviewNode {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimTrailPreviewNode {
    fn process(&mut self, delta: f64) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if view.get("playing").booleanize() && view.is_visible_in_tree() {
            let now = view.get("t").to::<f64>() + delta;
            view.set("t", &now.to_variant());
            view.queue_redraw();
        }
    }
    fn draw(&mut self) {
        let mut view = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let data = if PREVIEW.own(&view) & 2 != 0 {
            view.call("geometry", &[]).to()
        } else {
            geometry(&mut view)
        };
        let points = data.at("vertices").to::<PackedVector2Array>();
        let uvs = data.at("uvs").to::<PackedVector2Array>();
        let alphas = data.at("alphas").to::<PackedFloat32Array>();
        let dim = view.get("dim").booleanize();
        let mut tint = view.get("color").to::<Color>();
        if dim {
            tint *= Color::from_rgba(0.55, 0.55, 0.6, 0.7);
        }
        let colors: PackedColorArray = alphas
            .as_slice()
            .iter()
            .map(|a| Color::from_rgba(tint.r, tint.g, tint.b, tint.a * a))
            .collect();
        let indices: PackedInt32Array = (0..points.len() as i32 - 2)
            .step_by(2)
            .flat_map(|i| [i, i + 1, i + 3, i, i + 3, i + 2])
            .collect();
        if !indices.is_empty() {
            let texture = view
                .get("texture")
                .try_to::<Gd<Texture2D>>()
                .map_or(Rid::Invalid, |t| t.get_rid());
            RenderingServer::singleton()
                .canvas_item_add_triangle_array_ex(
                    view.get_canvas_item(),
                    &indices,
                    &points,
                    &colors,
                )
                .uvs(&uvs)
                .texture(texture)
                .done();
        }
        if points.len() >= 2 {
            let head = (points[points.len() - 1] + points[points.len() - 2]) * 0.5;
            view.draw_circle(
                head,
                4.,
                Color::from_rgba(1., 1., 1., if dim { 0.4 } else { 0.9 }),
            );
        }
    }
}
#[godot_api]
impl GSSimTrailPreviewNode {
    #[func(gd_self)]
    fn path_at(this: Gd<Self>, at: f64) -> Vector2 {
        path(this.get_size(), at)
    }
    #[func(gd_self)]
    fn geometry(this: Gd<Self>) -> VarDictionary {
        geometry(&mut this.upcast())
    }
}
