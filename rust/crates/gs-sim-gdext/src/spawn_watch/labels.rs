// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::num;
use crate::net_glue::flag;
use crate::stock::Stock;
use godot::builtin::math::ApproxEq;
use godot::classes::{Camera3D, INode3D, Label3D, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
type Marker = Gd<Label3D>;
static VIEW: Stock = Stock::new("gs_spawn_check_view.gd", &["spread_labels"]);
const PIN: &str = " →";

fn project(camera: &Gd<Camera3D>, area: Aabb) -> Rect2 {
    if area.size == Vector3::ZERO {
        return Rect2::default();
    }
    let mut result = Rect2::default();
    for i in 0..8 {
        let corner = area.position
            + Vector3::new(
                if i & 1 == 0 { 0. } else { area.size.x },
                if i & 2 == 0 { 0. } else { area.size.y },
                if i & 4 == 0 { 0. } else { area.size.z },
            );
        if camera.is_position_behind(corner) {
            return Rect2::default();
        }
        let p = camera.unproject_position(corner);
        result = if i == 0 {
            Rect2::new(p, Vector2::ZERO)
        } else {
            result.expand(p)
        };
    }
    result
}

struct Layout {
    placed: Vec<Rect2>,
    boxes: Vec<(Marker, Rect2)>,
    excluded: Vec<Rect2>,
    gap: f32,
    lift: f32,
}

impl Layout {
    fn excluded(&self, bounds: Rect2) -> bool {
        self.excluded
            .iter()
            .any(|r| r.intersects_exclude_borders(bounds))
    }

    fn slide(&self, bounds: Rect2, anchor: f32) -> f32 {
        let slide = self
            .excluded
            .iter()
            .filter(|r| r.intersects_exclude_borders(bounds) && r.position.x > anchor)
            .map(|r| bounds.end().x - r.position.x + self.gap)
            .fold(0., f32::max);
        if bounds.end().x - slide >= anchor - self.gap {
            slide
        } else {
            0.
        }
    }

    fn clear(&self, mut r: Rect2, label: &Marker, anchor: f32, pinned: bool) -> Rect2 {
        for _ in 0..16 {
            if let Some(other) = self.placed.iter().find(|p| p.intersects_exclude_borders(r)) {
                r.position.y = other.position.y - r.size.y - self.gap;
                continue;
            }
            let Some((_, g)) = self
                .boxes
                .iter()
                .find(|(l, g)| l != label && g.intersects_exclude_borders(r))
            else {
                break;
            };
            let mut side = r;
            side.position.x = if g.center().x >= anchor {
                g.position.x - self.gap - r.size.x
            } else {
                g.end().x + self.gap
            };
            if !pinned
                && side.end().x >= anchor - self.gap
                && side.position.x <= anchor + self.gap
                && !self.excluded(side)
            {
                r = side;
            } else {
                r.position.y = g.position.y - r.size.y - self.gap;
            }
        }
        r
    }

    fn place(&mut self, cam: &Gd<Camera3D>, mut label: Marker, k: f32) -> i64 {
        let px = label.get("pixel_size").to::<f32>() * k;
        let at = cam.unproject_position(label.get_global_position());
        let foot_w = label
            .get_meta_ex("gs_foot")
            .default(&label.get_global_position().to_variant())
            .done()
            .to::<Vector3>();
        let foot = if cam.is_position_behind(foot_w) {
            at
        } else {
            cam.unproject_position(foot_w)
        };
        let own = self
            .boxes
            .iter()
            .find(|(l, _)| l == &label)
            .map_or(Rect2::default(), |(_, r)| *r);
        let text = label.get_text().to_string();
        let widest = text
            .split('\n')
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0);
        let font = label.get("font_size").to::<i64>() as f32;
        let w = widest as f32 * font * 0.55 * px + 8.;
        let h = text.split('\n').count() as f32 * font * 1.2 * px + 4.;
        let start = Rect2::new(
            Vector2::new(at.x - w * 0.5, at.y - self.lift * px - h),
            Vector2::new(w, h),
        );
        let mut r = start;
        let mut anchor = at.x;
        let mut pinned = false;
        let pin = self
            .excluded
            .iter()
            .find(|e| {
                e.intersects_exclude_borders(r)
                    && anchor >= e.position.x
                    && anchor <= e.end().x
                    && e.position.x - self.gap - r.size.x * 1.5 >= 0.
            })
            .map(|e| e.position.x - self.gap);
        if let Some(pin) = pin {
            if !self.excluded.iter().any(|e| e.contains_point(foot)) {
                anchor = foot.x;
                r.position = Vector2::new(
                    foot.x - w * 0.5,
                    if own.has_area() { own.end().y } else { foot.y } + self.gap,
                );
                r.position.x -= self.slide(r, anchor);
            } else {
                let gs_label_text = label.get_text().to_variant();
                label.set_meta("gs_label_text", &gs_label_text);
                label.set_text(&GString::from(&format!("{text}{PIN}")));
                let extra = PIN.chars().count() as f32 * font * 0.55 * px;
                r = r.grow_individual(extra * 0.5, 0., extra * 0.5, 0.);
                r.position = Vector2::new(pin - r.size.x, foot.y - h * 0.5);
                pinned = true;
            }
        } else {
            r.position.x -= self.slide(r, anchor);
        }
        r = self.clear(r, &label, anchor, pinned);
        if self.excluded(r) {
            label.set_visible(false);
            return 0;
        }
        self.placed.push(r);
        if r != start || pinned {
            let offset = Vector2::new(r.center().x - at.x, at.y - r.end().y) / px.max(1e-6);
            label.set("offset", &offset.to_variant());
            return 1;
        }
        0
    }
}

fn spread(view: &Obj, cam: &Gd<Camera3D>) -> i64 {
    let Some(vp) = cam.get_viewport() else {
        return 0;
    };
    let Ok(root) = view.get("_labels_root").try_to::<Gd<Node3D>>() else {
        return 0;
    };
    let scale = if cam.get("projection").to::<i64>() == 0 {
        vp.get_visible_rect().size.y / (2. * (cam.get_fov().to_radians() * 0.5).tan())
    } else {
        1.
    };
    let mut layout = Layout {
        gap: num(view, "label_gap_px") as f32,
        lift: num(view, "label_lift_px") as f32,
        excluded: view
            .get("_exclude")
            .to::<Array<Rect2>>()
            .iter_shared()
            .collect(),
        boxes: Vec::new(),
        placed: Vec::new(),
    };
    let mut rows = Vec::new();
    for node in root.get_children().iter_shared() {
        let Ok(mut label) = node.try_cast::<Label3D>() else {
            continue;
        };
        if label.is_queued_for_deletion() {
            continue;
        }
        label.set("offset", &Vector2::new(0., layout.lift).to_variant());
        if label.has_meta("gs_label_text") {
            let text = label.get_meta("gs_label_text").stringify();
            label.set_text(&text);
        }
        label.set_visible(true);
        let area = label
            .get_meta_ex("gs_gizmo")
            .default(&Aabb::default().to_variant())
            .done()
            .to::<Aabb>();
        let bounds = project(cam, area);
        if bounds.has_area() {
            layout.boxes.push((label.clone(), bounds));
        }
        let at = label.get_global_position();
        if !cam.is_position_behind(at) {
            rows.push((cam.get_global_position().distance_squared_to(at), label));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter()
        .map(|(_, label)| layout.place(cam, label, scale))
        .sum()
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimSpawnCheckViewNode {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimSpawnCheckViewNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let mut view = node.clone().upcast::<Object>();
        let hz = num(&view, "spread_hz");
        if hz <= 0. || !flag(&view, "labels") {
            return;
        }
        let Ok(root) = view.get("_labels_root").try_to::<Gd<Node3D>>() else {
            return;
        };
        let count = root.get_child_count();
        if count == 0 || (count < 2 && view.get("_exclude").to::<Array<Rect2>>().is_empty()) {
            return;
        }
        let left = num(&view, "_spread_wait") - delta;
        view.set("_spread_wait", &left.to_variant());
        if left > 0. {
            return;
        }
        view.set("_spread_wait", &(1.0 / hz).to_variant());
        let Some(camera) = node.get_viewport().and_then(|vp| vp.get_camera_3d()) else {
            return;
        };
        let transform = camera.get_global_transform();
        if !flag(&view, "_spread_dirty")
            && transform.approx_eq(&view.get("_spread_cam").to::<Transform3D>())
        {
            return;
        }
        view.set("_spread_cam", &transform.to_variant());
        view.set("_spread_dirty", &false.to_variant());
        if VIEW.own(&view) != 0 {
            view.call("spread_labels", &[camera.to_variant()]);
        } else {
            spread(&view, &camera);
        }
    }
}
#[godot_api]
impl GSSimSpawnCheckViewNode {
    #[func(gd_self)]
    fn spread_labels(this: Gd<Self>, cam: Gd<Camera3D>) -> i64 {
        spread(&this.clone().upcast(), &cam)
    }
}
