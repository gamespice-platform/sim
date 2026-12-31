//! Wound the same way on both sheets, with a small gap between the shell
//! and the lining. Each generated surface is shared by later spawns.
use super::{GSSimZombieView, Obj};
use godot::classes::{
    ArrayMesh, BoneAttachment3D, MeshInstance3D, Skeleton3D, StandardMaterial3D, SurfaceTool,
    base_material_3d::Flags, mesh::PrimitiveType,
};
use godot::prelude::*;

const COLUMNS: [f32; 9] = [-0.325, -0.295, -0.21, -0.105, 0., 0.105, 0.21, 0.295, 0.325];
const ROWS: [f32; 12] = [
    -0.55, -0.52, -0.38, -0.24, -0.1, 0.03, 0.1, 0.2, 0.3, 0.4, 0.52, 0.55,
];

fn colour(hex: &str) -> Color {
    Color::from_html(hex).unwrap_or(Color::BLACK)
}

fn quad(tool: &mut Gd<SurfaceTool>, a: Vector3, b: Vector3, c: Vector3, d: Vector3, tint: Color) {
    let outside = (c - a).cross(d - b).normalized_or_zero();
    let inset = outside * 0.012;
    tool.set_color(tint);
    tool.set_normal(outside);
    for corner in [a, c, b, a, d, c] {
        tool.add_vertex(corner)
    }
    tool.set_color(colour("14171d"));
    tool.set_normal(-outside);
    for corner in [a, b, c, a, c, d] {
        tool.add_vertex(corner - inset)
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn brim(angle: f32) -> f32 {
    -0.6 + 0.7 * smooth(-0.35, 0.65, angle.cos())
}

fn point(around: f32, up: f32, scale: f32) -> Vector3 {
    Vector3::new(
        around.sin() * up.cos() * 0.46,
        up.sin() * 0.57,
        around.cos() * up.cos() * 0.49,
    ) * scale
}

fn dome(u: f32, v: f32) -> Vector3 {
    let around = u * std::f32::consts::TAU;
    let bottom = brim(around);
    let top = std::f32::consts::FRAC_PI_2;
    point(around, bottom + (top - bottom) * v, 1.)
}

fn visor(u: f32, v: f32) -> Vector3 {
    let around = -1.1 + 2.2 * u;
    let band = brim(around) + (std::f32::consts::FRAC_PI_2 - brim(around)) / 7.;
    let bottom = (band - 0.04).min(0.28) - 0.12 * smooth(0.6, 1.1, around.abs());
    point(around, bottom + (0.75 - bottom) * v, 1.06)
}

fn sheet(
    tool: &mut Gd<SurfaceTool>,
    across: i32,
    tall: i32,
    point: fn(f32, f32) -> Vector3,
    tint: fn(f32) -> Color,
) {
    for i in 0..across {
        for j in 0..tall {
            let u = i as f32 / across as f32;
            let v = j as f32 / tall as f32;
            let right = (i + 1) as f32 / across as f32;
            let top = (j + 1) as f32 / tall as f32;
            quad(
                tool,
                point(u, v),
                point(right, v),
                point(right, top),
                point(u, top),
                tint((v + top) * 0.5),
            );
        }
    }
}

fn panel(col: usize, row: usize) -> Vector3 {
    let x = COLUMNS[col];
    let bend = x / 0.325;
    Vector3::new(x, ROWS[row], -0.09 * bend * bend)
}
fn panel_colour(row: usize, col: usize) -> Color {
    if row == 0 || row == ROWS.len() - 2 || col == 0 || col == COLUMNS.len() - 2 {
        return colour("596273");
    }
    if row == 5 {
        return colour("cfcfc4");
    }
    if (row == 7 || row == 8) && col > 1 && col < COLUMNS.len() - 3 {
        return colour("86a3b8");
    }
    colour("263044").lightened(0.02 * ((row * 5 + col * 3) % 4) as f64)
}

fn mesh(gear: &mut Obj, helmet: bool) -> Option<Gd<ArrayMesh>> {
    let key = if helmet {
        "_helmet_mesh"
    } else {
        "_shield_mesh"
    };
    if let Ok(mesh) = gear.get(key).try_to() {
        return Some(mesh);
    }
    let mut tool = SurfaceTool::new_gd();
    tool.begin(PrimitiveType::TRIANGLES);
    if helmet {
        sheet(&mut tool, 20, 7, dome, |v| {
            colour(if v < 0.14 { "596273" } else { "263044" })
        });
        sheet(&mut tool, 10, 5, visor, |v| {
            colour(if v < 0.2 || v > 0.8 {
                "596273"
            } else {
                "86a3b8"
            })
        });
    } else {
        for row in 0..ROWS.len() - 1 {
            for col in 0..COLUMNS.len() - 1 {
                quad(
                    &mut tool,
                    panel(col, row),
                    panel(col + 1, row),
                    panel(col + 1, row + 1),
                    panel(col, row + 1),
                    panel_colour(row, col),
                );
            }
        }
    }
    let mesh = tool.commit()?;
    gear.set(key, &mesh.to_variant());
    Some(mesh)
}

fn draw(gear: &mut Obj, helmet: bool) -> Option<Gd<MeshInstance3D>> {
    let primitive = mesh(gear, helmet)?;
    let material = gear
        .get("_material")
        .try_to::<Gd<StandardMaterial3D>>()
        .unwrap_or_else(|_| {
            let mut made = StandardMaterial3D::new_gd();
            made.set_flag(Flags::ALBEDO_FROM_VERTEX_COLOR, true);
            made.set_flag(Flags::SRGB_VERTEX_COLOR, true);
            made.set_roughness(0.45);
            gear.set("_material", &made.to_variant());
            made
        });
    let mut piece = MeshInstance3D::new_alloc();
    piece.set_mesh(&primitive);
    piece.set_material_override(&material);
    Some(piece)
}

pub(super) fn helmet(gear: &mut Obj) -> Option<Gd<MeshInstance3D>> {
    draw(gear, true)
}
pub(super) fn shield(gear: &mut Obj, skeleton: &Gd<Skeleton3D>) -> Option<Gd<BoneAttachment3D>> {
    if skeleton.find_bone("LowerArm.L") < 0 {
        return None;
    }
    let piece = draw(gear, false)?;
    let mut mount = BoneAttachment3D::new_alloc();
    mount.set_bone_name("LowerArm.L");
    skeleton.clone().add_child(&mount);
    mount.add_child(&piece);
    Some(mount)
}

#[godot_api(secondary)]
impl GSSimZombieView {
    #[func]
    fn riot_helmet(mut gear: Obj) -> Option<Gd<MeshInstance3D>> {
        helmet(&mut gear)
    }
    #[func]
    fn riot_shield(mut gear: Obj, skeleton: Gd<Skeleton3D>) -> Option<Gd<BoneAttachment3D>> {
        shield(&mut gear, &skeleton)
    }
}
