//! Edges for both glow layers are built once per outline change.
use crate::game_frame::{num, obj};
use godot::{
    builtin::AnyArray,
    classes::{MultiMesh, MultiMeshInstance3D, Node3D},
    prelude::*,
};
type Obj = Gd<Object>;

fn colour(zone: &Obj) -> Color {
    let kind = zone.get("kind").to::<i64>();
    let bonus = zone.get("track").to::<i64>() != 0;
    match kind {
        0 if bonus => Color::from_rgb(0.2, 0.9, 1.),
        1 if bonus => Color::from_rgb(1., 0.3, 0.85),
        0 => Color::from_rgb(0.25, 1., 0.45),
        1 => Color::from_rgb(1., 0.28, 0.28),
        12 => Color::from_rgb(1., 0.72, 0.18),
        17 => Color::from_rgb(1., 0.9, 0.3),
        7 => Color::from_rgb(0.35, 0.55, 1.),
        2 => Color::from_rgb(0.75, 0.25, 0.95),
        3 => Color::from_rgb(1., 0.5, 0.15),
        4 => Color::from_rgb(0.8, 0., 0.1),
        6 => Color::from_rgb(0.5, 0.85, 1.),
        8 => Color::from_rgb(0.6, 1., 0.8),
        14 => Color::from_rgb(1., 0.55, 0.75),
        13 => Color::from_rgb(0.6, 0.55, 1.),
        19 => Color::from_rgb(0.55, 0.9, 0.55),
        20 => Color::from_rgb(0.9, 0.55, 0.4),
        _ => Color::from_rgb(0.75, 0.8, 0.85),
    }
}

struct Edges {
    unit: f32,
    all: bool,
    lines: Vec<(Vector3, Vector3, Color)>,
}
impl Edges {
    fn box_edges(&mut self, start: Vector3, size: Vector3, ink: Color) {
        for i in 0..8 {
            let at = start
                + Vector3::new(
                    if i & 1 != 0 { size.x } else { 0. },
                    if i & 2 != 0 { size.y } else { 0. },
                    if i & 4 != 0 { size.z } else { 0. },
                );
            for (mask, axis) in [(1, Vector3::RIGHT), (2, Vector3::UP), (4, Vector3::BACK)] {
                if i & mask == 0 {
                    self.lines.push((at, at + axis * size, ink));
                }
            }
        }
    }
    fn heading(&mut self, at: Vector3, yaw: f32, ink: Color) {
        let above = at + Vector3::UP * 16. * self.unit;
        let yaw = yaw.to_radians();
        self.lines.push((
            above,
            above + Vector3::new(-yaw.sin(), 0., -yaw.cos()) * 40. * self.unit,
            ink,
        ));
    }
    fn add(&mut self, zone: &Obj, selected: bool) {
        let ink = if selected { Color::WHITE } else { colour(zone) };
        let door = zone.get("destination").to::<Vector3>();
        let yaw = num(zone, "destination_yaw") as f32;
        if zone.get("kind").to::<i64>() == 8 {
            let half = 16. * self.unit;
            self.box_edges(
                door - Vector3::new(half, 0., half),
                Vector3::new(2., 4.5, 2.) * half,
                ink,
            );
            self.heading(door, yaw, ink);
            return;
        }
        let from = zone.get("from").to::<Vector3>();
        if zone.get("shape").to::<i64>() == 1 {
            let radius = num(zone, "number") as f32;
            for axis in 0..3 {
                let mut previous = Vector3::ZERO;
                for i in 0..=24 {
                    let angle = std::f32::consts::TAU * i as f32 / 24.;
                    let x = radius * angle.cos();
                    let y = radius * angle.sin();
                    let point = match axis {
                        0 => Vector3::new(x, y, 0.),
                        1 => Vector3::new(x, 0., y),
                        _ => Vector3::new(0., y, x),
                    };
                    if i != 0 {
                        self.lines.push((from + previous, from + point, ink));
                    }
                    previous = point;
                }
            }
        } else {
            let to = zone.get("to").to::<Vector3>();
            let size = (to - from).abs();
            if size != Vector3::ZERO {
                self.box_edges(from.coord_min(to), size, ink);
            }
        }
        if self.all && door != Vector3::ZERO {
            self.lines
                .push((door, door + Vector3::UP * 32. * self.unit, ink));
            self.heading(door, yaw, ink);
        }
    }
    fn fill(&self, mut mesh: Gd<MultiMesh>, thick: f32, alpha: f32) {
        mesh.set_instance_count(self.lines.len() as i32);
        for (i, &(a, b, mut ink)) in self.lines.iter().enumerate() {
            let along = b - a;
            let length = along.length();
            let basis = if length > 0. {
                Basis::from_quaternion(Quaternion::from_rotation_arc(
                    Vector3::RIGHT,
                    along / length,
                ))
            } else {
                Basis::IDENTITY
            };
            let transform = Transform3D::new(
                basis * Basis::from_scale(Vector3::new(length + thick, thick, thick)),
                (a + b) * 0.5,
            );
            ink.a = alpha;
            mesh.set_instance_transform(i as i32, transform);
            mesh.set_instance_color(i as i32, ink);
        }
    }
}
pub(super) fn redraw(outlines: &Obj) {
    let all = outlines.get("show_all").booleanize();
    let mut edges = Edges {
        unit: num(outlines, "unit_metres") as f32,
        all,
        lines: Vec::new(),
    };
    let preview = obj(outlines, "preview");
    let preview_id = preview.as_ref().map(|p| p.get("id").to::<i64>());
    let selected = outlines.get("selected_id").to::<i64>();
    let drawn = outlines.get("drawn_kinds").to::<Array<i64>>();
    if let Some(zones) = obj(outlines, "_zones") {
        for value in zones.get("zones").to::<AnyArray>().iter_shared() {
            let Ok(zone) = value.try_to::<Obj>() else {
                continue;
            };
            let kind = zone.get("kind").to::<i64>();
            let id = zone.get("id").to::<i64>();
            if (!all && (kind == 8 || !drawn.iter_shared().any(|v| v == kind)))
                || preview_id == Some(id)
            {
                continue;
            }
            edges.add(&zone, id == selected);
        }
    }
    if let Some(preview) = preview {
        edges.add(&preview, preview_id.is_some_and(|id| id > 0));
    }
    let marker = outlines.get("marker").to::<Aabb>();
    if marker.size != Vector3::ZERO {
        edges.box_edges(marker.position, marker.size, Color::WHITE);
    }
    for (key, width, alpha) in [("_core", "core_units", 1.), ("_halo", "halo_units", 0.28)] {
        if let Ok(layer) = outlines.get(key).try_to::<Gd<MultiMeshInstance3D>>()
            && let Some(mesh) = layer.get_multimesh()
        {
            edges.fill(mesh, num(outlines, width) as f32 * edges.unit, alpha);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimTimerZoneOutlines {}
#[godot_api]
impl GSSimTimerZoneOutlines {
    #[func(gd_self)]
    fn redraw(this: Gd<Self>) {
        redraw(&this.upcast());
    }
}
