//! A sidearm either carries a named magazine material or a built prop.
//! The underlying grip keeps all parts above its optional floorplate.
use super::{Shape, Surface};
use godot::classes::{BoxMesh, CylinderMesh, Mesh, StandardMaterial3D, SurfaceTool};
use godot::prelude::*;

fn number(spec: &VarDictionary, key: &str) -> f32 {
    spec.get(key)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default() as f32
}

pub(super) fn choose(surfaces: &mut [Surface], spec: &VarDictionary) {
    let name = spec
        .get("surface")
        .map_or_else(GString::new, |v| v.stringify());
    let plate = number(spec, "plate");
    let foot = spec.get("foot").map_or(Vector3::ZERO, |v| v.to());
    for surface in surfaces {
        if !name.is_empty() {
            let wanted = surface
                .material
                .as_ref()
                .is_some_and(|mat| mat.get_name() == name);
            surface.picks.fill(wanted);
        } else if plate > 0. {
            let boxes = surface.boxes();
            for (pick, bounds) in surface.picks.iter_mut().zip(boxes) {
                *pick = bounds.position.y + bounds.size.y < foot.y + plate;
            }
        }
    }
}

type Part = (Gd<Mesh>, Transform3D);

fn block(size: Vector3, pos: Vector3) -> Part {
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(size);
    (mesh.upcast(), Transform3D::new(Basis::IDENTITY, pos))
}

fn round(top: f32, bottom: f32, length: f32, pos: Vector3) -> Part {
    let mut mesh = CylinderMesh::new_gd();
    mesh.set_top_radius(top);
    mesh.set_bottom_radius(bottom);
    mesh.set_height(length);
    mesh.set_radial_segments(12);
    mesh.set_rings(0);
    let turn = Basis::from_axis_angle(Vector3::RIGHT, -std::f32::consts::FRAC_PI_2);
    (mesh.upcast(), Transform3D::new(turn, pos))
}

fn surface(
    mesh: &mut Shape,
    xf: Transform3D,
    parts: &[Part],
    name: &str,
    color: Color,
    metal: f32,
    rough: f32,
) {
    let mut tool = SurfaceTool::new_gd();
    for (part, at) in parts {
        tool.call("append_from", vslice![*part, 0i64, xf * *at]);
    }
    let index = mesh.get_surface_count();
    tool.call("commit", vslice![*mesh]);
    if mesh.get_surface_count() == index {
        return;
    }
    let mut material = StandardMaterial3D::new_gd();
    material.set_name(name);
    material.set_albedo(color);
    material.set_metallic(metal);
    material.set_roughness(rough);
    mesh.surface_set_material(index, &material);
}

pub(super) fn build(mesh: &mut Shape, to_mesh: Transform3D, spec: &VarDictionary) -> Option<()> {
    let size = spec.get("size")?.to::<Vector3>();
    let foot = spec.get("foot")?.to::<Vector3>();
    let plate = number(spec, "plate");
    let base = if plate > 0. { plate } else { 0.007 };
    let (w, d, tall) = (size.x, size.z, size.y - base);
    let lean = Basis::from_axis_angle(Vector3::RIGHT, -number(spec, "rake").to_radians());
    let at = to_mesh * Transform3D::new(lean, foot);
    let mut shell = vec![block(
        Vector3::new(w, tall, d),
        Vector3::new(0., base + tall * 0.5, 0.),
    )];
    for x in [-0.36, 0.36] {
        shell.push(block(
            Vector3::new(w * 0.22, 0.006, d * 0.7),
            Vector3::new(x * w, size.y + 0.003, d * 0.1),
        ));
    }
    surface(
        mesh,
        at,
        &shell,
        "magazine_steel",
        Color::from_rgb(0.085, 0.088, 0.095),
        0.85,
        0.38,
    );
    let mut holes = Vec::new();
    for i in 0..4 {
        holes.push(block(
            Vector3::new(w + 0.0004, 0.004, 0.004),
            Vector3::new(0., base + tall * (0.2 + 0.18 * i as f32), d * 0.22),
        ));
    }
    if plate <= 0. {
        holes.push(block(
            Vector3::new(w + 0.003, base, d + 0.004),
            Vector3::new(0., base * 0.5, 0.),
        ));
    }
    surface(
        mesh,
        at,
        &holes,
        "magazine_dark",
        Color::from_rgb(0.02, 0.02, 0.022),
        0.5,
        0.6,
    );
    let (radius, case) = (w * 0.25, d * 0.62);
    let centre = Vector3::new(0., size.y + radius * 0.6, d * 0.14);
    surface(
        mesh,
        at,
        &[round(radius, radius, case, centre)],
        "magazine_brass",
        Color::from_rgb(0.78, 0.6, 0.28),
        1.,
        0.32,
    );
    let tip = centre - Vector3::BACK * (case + d * 0.24) * 0.5;
    surface(
        mesh,
        at,
        &[round(radius * 0.45, radius * 0.95, d * 0.24, tip)],
        "magazine_copper",
        Color::from_rgb(0.66, 0.38, 0.24),
        1.,
        0.35,
    );
    Some(())
}
