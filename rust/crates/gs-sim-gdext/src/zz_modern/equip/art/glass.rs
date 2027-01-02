//! A lens can be painted onto the same material as an opaque housing.
//! Split only the faces on the optical axis and put the dot just behind them.
use super::View;
use godot::classes::{
    ArrayMesh, Image, ImageTexture, MeshInstance3D, QuadMesh, StandardMaterial3D,
    image::Format,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;

type Part = Gd<MeshInstance3D>;

fn lens() -> Gd<StandardMaterial3D> {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_name("glass");
    mat.set("transparency", &1i64.to_variant());
    mat.set_albedo(Color::from_rgba(0.30, 0.42, 0.40, 0.015));
    mat.set_metallic(0.);
    mat.set_roughness(1.);
    mat.set("metallic_specular", &0.0f64.to_variant());
    mat.set("cull_mode", &2i64.to_variant());
    mat
}

fn reticle() -> Option<Part> {
    let mut image = Image::create_empty(16, 16, false, Format::RGBA8)?;
    for y in 0..16 {
        for x in 0..16 {
            let point = Vector2::new(x as f32 - 7.5, y as f32 - 7.5);
            let alpha = if point.length() <= 6.0 { 1. } else { 0. };
            image.set_pixel(x, y, Color::from_rgba(1., 1., 1., alpha));
        }
    }
    let texture = ImageTexture::create_from_image(&image)?;
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("shading_mode", &0i64.to_variant());
    mat.set("billboard_mode", &1i64.to_variant());
    mat.set("transparency", &2i64.to_variant());
    mat.set_albedo(Color::from_rgb(1., 0.12, 0.08));
    mat.set("albedo_texture", &texture.to_variant());
    let mut quad = QuadMesh::new_gd();
    quad.set_size(Vector2::new(0.005, 0.005));
    quad.set_material(&mat);
    let mut dot = MeshInstance3D::new_alloc();
    dot.set_name("Reticle");
    dot.set_mesh(&quad);
    dot.set("cast_shadow", &0i64.to_variant());
    Some(dot)
}

fn separate(
    arrays: &VarArray,
    xf: Transform3D,
    sight: Vector3,
) -> Option<(VarArray, VarArray, f32)> {
    let vertices = arrays
        .get(ArrayType::VERTEX.ord() as usize)?
        .try_to::<PackedVector3Array>()
        .ok()?;
    let indices = arrays
        .get(ArrayType::INDEX.ord() as usize)?
        .try_to::<PackedInt32Array>()
        .ok()?;
    let mut front = f32::INFINITY;
    let mut taken = PackedInt32Array::new();
    let mut rest = PackedInt32Array::new();
    for triangle in indices.as_slice().as_chunks::<3>().0 {
        let corners = [triangle[0], triangle[1], triangle[2]]
            .map(|n| vertices.get(n as usize).map(|v| xf * v));
        let [Some(a), Some(b), Some(c)] = corners else {
            return None;
        };
        let normal = (b - a).cross(c - a).normalized_or_zero();
        let mid = (a + b + c) / 3.;
        let on_axis = Vector2::new(mid.x - sight.x, mid.y - sight.y).length() < 0.018;
        let target = if on_axis && normal.z.abs() >= 0.7 {
            front = front.min(mid.z);
            &mut taken
        } else {
            &mut rest
        };
        for index in triangle {
            target.push(*index);
        }
    }
    if taken.is_empty() {
        return None;
    }
    let mut glass = arrays.duplicate_shallow();
    let mut keep = arrays.duplicate_shallow();
    let index = ArrayType::INDEX.ord() as usize;
    glass.set(index, &taken.to_variant());
    keep.set(index, &rest.to_variant());
    Some((keep, glass, front))
}

fn split(
    inst: &mut Part,
    xf: Transform3D,
    sight: Vector3,
    mat: &Gd<StandardMaterial3D>,
) -> Option<f32> {
    let source = inst.get_mesh()?.try_cast::<ArrayMesh>().ok()?;
    if source.get_blend_shape_count() > 0 {
        return None;
    }
    let mut out = ArrayMesh::new_gd();
    let mut glass = Vec::new();
    let mut front = f32::INFINITY;
    for index in 0..source.get_surface_count() {
        let mut arrays = source.surface_get_arrays(index);
        let material = source.surface_get_material(index);
        let name = material
            .as_ref()
            .map_or_else(String::new, |m| m.get_name().to_string());
        let label = format!("{} {name}", source.surface_get_name(index)).to_ascii_lowercase();
        let optic = ["scope", "lens", "glass", "optic", "sight"]
            .iter()
            .any(|word| label.contains(word));
        let kind = source.surface_get_primitive_type(index);
        if kind == PrimitiveType::TRIANGLES
            && optic
            && let Some((keep, cut, z)) = separate(&arrays, xf, sight)
        {
            arrays = keep;
            glass.push(cut);
            front = front.min(z);
        }
        if arrays
            .get(ArrayType::INDEX.ord() as usize)
            .and_then(|v| v.try_to::<PackedInt32Array>().ok())
            .is_some_and(|v| v.is_empty())
        {
            continue;
        }
        let end = out.get_surface_count();
        out.add_surface_from_arrays(kind, &arrays);
        if out.get_surface_count() == end {
            return None;
        }
        out.surface_set_material(end, material.as_ref());
    }
    if glass.is_empty() {
        return None;
    }
    for arrays in glass {
        let end = out.get_surface_count();
        out.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        if out.get_surface_count() == end {
            return None;
        }
        out.surface_set_name(end, "glass");
        out.surface_set_material(end, mat);
    }
    inst.set_mesh(&out);
    Some(front)
}

pub(in crate::zz_modern) fn dress(model: &View, sight: Vector3) -> Option<View> {
    if !sight.is_finite() {
        return None;
    }
    let mat = lens();
    let mut stack = vec![(model.clone().upcast::<Node>(), Transform3D::IDENTITY)];
    let mut front = f32::INFINITY;
    while let Some((node, xf)) = stack.pop() {
        for child in node.get_children().iter_shared() {
            let at = child
                .clone()
                .try_cast::<Node3D>()
                .map_or(xf, |part| xf * part.get_transform());
            stack.push((child, at));
        }
        if let Ok(mut mesh) = node.try_cast::<MeshInstance3D>()
            && let Some(z) = split(&mut mesh, xf, sight, &mat)
        {
            front = front.min(z);
        }
    }
    if !front.is_finite() {
        return None;
    }
    let mut dot = reticle()?;
    dot.set_position(Vector3::new(sight.x, sight.y, front + 0.002));
    model.clone().add_child(&dot);
    Some(dot.upcast())
}
