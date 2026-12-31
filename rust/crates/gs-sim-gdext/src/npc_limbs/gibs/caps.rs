//! Each variant's layers share the same seeded outer ring. The two local
//! generators leave the world's random stream to the cut's variant and roll.
use super::GSSimNpcLimbs;
use godot::classes::{
    ArrayMesh, MeshInstance3D, RandomNumberGenerator, Script, StandardMaterial3D,
    base_material_3d::{CullMode, Feature},
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;

const SEGMENTS: i32 = 16;

pub(super) fn material(part: &str) -> Gd<StandardMaterial3D> {
    let mut mat = StandardMaterial3D::new_gd();
    let (colour, roughness) = match part {
        "bone" => (Color::from_rgb(0.86, 0.82, 0.7), 0.6),
        "muscle" => (Color::from_rgb(0.72, 0.2, 0.2), 0.35),
        "marrow" => (Color::from_rgb(0.3, 0.02, 0.03), 0.3),
        _ => (Color::from_rgb(0.42, 0.03, 0.05), 0.22),
    };
    mat.set_albedo(colour);
    mat.set_roughness(roughness);
    if part != "bone" && part != "marrow" {
        mat.set_cull_mode(CullMode::DISABLED)
    }
    if part == "face" || part == "collar" || part == "flesh" {
        mat.set_feature(Feature::EMISSION, true);
        mat.set_emission(Color::from_rgb(0.25, 0., 0.02));
    }
    mat
}

fn ring(variant: i64, part: &str, random: &mut Gd<RandomNumberGenerator>) -> Vec<Vector3> {
    let mut outer = RandomNumberGenerator::new_gd();
    outer.set_seed((104729 * (variant + 1)) as u64);
    let mut points = Vec::with_capacity(SEGMENTS as usize);
    for i in 0..SEGMENTS {
        let angle = std::f64::consts::TAU * f64::from(i) / f64::from(SEGMENTS);
        let outside = 1. + outer.randf_range(-0.16, 0.16);
        let radius = match part {
            "muscle" => 0.8 * outside * (1. + random.randf_range(-0.12, 0.12) * 0.5),
            "bone" => 0.32 * (1. + random.randf_range(-0.1, 0.1)),
            "marrow" => 0.13 * (1. + random.randf_range(0., 0.)),
            _ => outside,
        };
        points.push(Vector3::new(
            angle.cos() as f32 * radius,
            0.,
            angle.sin() as f32 * radius,
        ));
    }
    points
}

fn mesh(variant: i64, part: &str) -> Gd<ArrayMesh> {
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed((7919 * (variant + 1)) as u64);
    let points = ring(variant, part, &mut rng);
    let mut verts = PackedVector3Array::new();
    let mut normals = PackedVector3Array::new();
    let mut indices = Vec::new();
    if part == "collar" {
        for p in points {
            let normal = p.normalized_or_zero();
            verts.push(p);
            normals.push(normal);
            verts.push(Vector3::new(p.x * 0.85, -1.5, p.z * 0.85));
            normals.push(normal);
        }
        for i in 0..SEGMENTS {
            let left = i * 2;
            let right = (i + 1) % SEGMENTS * 2;
            indices.extend_from_slice(&[left, right, left + 1, right, right + 1, left + 1]);
        }
        let center = verts.len() as i32;
        verts.push(Vector3::DOWN * 1.5);
        normals.push(Vector3::DOWN);
        for i in 0..SEGMENTS {
            indices.extend_from_slice(&[center, i * 2 + 1, (i + 1) % SEGMENTS * 2 + 1]);
        }
    } else {
        let wobble = if part == "face" { 0.04 } else { 0. };
        verts.push(Vector3::UP * wobble);
        normals.push(Vector3::UP);
        for mut p in points {
            if part == "face" {
                p.y = rng.randf_range(-wobble, wobble);
            }
            verts.push(p);
            normals.push(Vector3::UP);
        }
        for i in 0..SEGMENTS {
            indices.extend_from_slice(&[0, 1 + (i + 1) % SEGMENTS, 1 + i]);
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &verts.to_variant());
    arrays.set(ArrayType::NORMAL.ord() as usize, &normals.to_variant());
    arrays.set(
        ArrayType::INDEX.ord() as usize,
        &PackedInt32Array::from(indices).to_variant(),
    );
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}

pub(super) fn piece(
    script: &mut Gd<Script>,
    variant: i64,
    part: &str,
    position: Vector3,
) -> Gd<MeshInstance3D> {
    let mut cache = script.get("_cap_meshes").to::<VarDictionary>();
    let key = GString::from(format!("{variant}/{part}").as_str());
    let mesh = cache
        .get(&key)
        .and_then(|v| v.try_to::<Gd<ArrayMesh>>().ok())
        .unwrap_or_else(|| {
            let built = mesh(variant, part);
            cache.set(&key, &built);
            built
        });
    let mut instance = MeshInstance3D::new_alloc();
    instance.set_mesh(&mesh);
    instance.set_material_override(&material(part));
    instance.set_position(position);
    instance
}

#[godot_api(secondary)]
impl GSSimNpcLimbs {
    #[func]
    fn cap_material(part: GString) -> Gd<StandardMaterial3D> {
        material(&part.to_string())
    }
    #[func]
    fn cap_mesh(variant: i64, part: GString) -> Gd<ArrayMesh> {
        mesh(variant, &part.to_string())
    }
}
