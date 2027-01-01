use super::{ArrayFormat, ArrayMesh, ArrayType, Cone, PrimitiveType, Resource, SOURCE};
use godot::prelude::*;
type Corner = ([usize; 3], Vector3);
pub(in crate::gs_weapon) const UNIT: [Vector3; 3] = [Vector3::RIGHT, Vector3::UP, Vector3::BACK];
pub(in crate::gs_weapon) fn at(points: [Vector3; 3], w: Vector3) -> Vector3 {
    points[0] * w.x + points[1] * w.y + points[2] * w.z
}
fn split(
    poly: &[Vector3],
    points: [Vector3; 3],
    normal: Vector3,
    d: f32,
) -> (Vec<Vector3>, Vec<Vector3>) {
    let mut outside = Vec::new();
    let mut inside = Vec::new();
    let distance = |w| normal.dot(at(points, w)) - d;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let fa = distance(a);
        let fb = distance(b);
        if fa > 0.0 {
            outside.push(a);
        } else {
            inside.push(a);
        }
        if (fa > 0.0) != (fb > 0.0) {
            let crossing = a.lerp(b, fa / (fa - fb));
            outside.push(crossing);
            inside.push(crossing);
        }
    }
    if outside.len() < 3 {
        outside.clear();
    }
    if inside.len() < 3 {
        inside.clear();
    }
    (outside, inside)
}
fn fan(out: &mut Vec<Corner>, ids: [usize; 3], poly: &[Vector3]) {
    for i in 1..poly.len().saturating_sub(1) {
        for w in [poly[0], poly[i], poly[i + 1]] {
            out.push((ids, w));
        }
    }
}
fn empty() -> VarArray {
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(
        ArrayType::VERTEX.ord() as usize,
        &PackedVector3Array::from(&[Vector3::ZERO; 3][..]).to_variant(),
    );
    arrays
}
pub(in crate::gs_weapon) fn blend(arrays: &VarArray, vertices: &[Corner]) -> VarArray {
    if vertices.is_empty() {
        return empty();
    }
    let mut out = VarArray::new();
    out.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    for field in [
        ArrayType::VERTEX,
        ArrayType::NORMAL,
        ArrayType::TEX_UV,
        ArrayType::TEX_UV2,
        ArrayType::COLOR,
        ArrayType::TANGENT,
    ] {
        let slot = field.ord() as usize;
        let data = arrays.at(slot);
        if data.is_nil() {
            continue;
        }
        let value = if let Ok(points) = data.try_to::<PackedVector3Array>() {
            let points = points.as_slice();
            vertices
                .iter()
                .map(|(ids, w)| {
                    let p = at(ids.map(|i| points[i]), *w);
                    if field == ArrayType::NORMAL {
                        p.normalized_or_zero()
                    } else {
                        p
                    }
                })
                .collect::<PackedVector3Array>()
                .to_variant()
        } else if let Ok(points) = data.try_to::<PackedVector2Array>() {
            vertices
                .iter()
                .map(|(ids, w)| points[ids[0]] * w.x + points[ids[1]] * w.y + points[ids[2]] * w.z)
                .collect::<PackedVector2Array>()
                .to_variant()
        } else if let Ok(colours) = data.try_to::<PackedColorArray>() {
            vertices
                .iter()
                .map(|(ids, w)| {
                    colours[ids[0]] * w.x + colours[ids[1]] * w.y + colours[ids[2]] * w.z
                })
                .collect::<PackedColorArray>()
                .to_variant()
        } else if let Ok(values) = data.try_to::<PackedFloat32Array>() {
            let mut tangents = PackedFloat32Array::new();
            for (ids, w) in vertices {
                for k in 0..4 {
                    tangents.push(
                        values[ids[0] * 4 + k] * w.x
                            + values[ids[1] * 4 + k] * w.y
                            + values[ids[2] * 4 + k] * w.z,
                    );
                }
            }
            tangents.to_variant()
        } else {
            continue;
        };
        out.set(slot, &value);
    }
    out
}
#[derive(Default)]
struct Clipped {
    rest: Vec<Corner>,
    hole: Vec<Corner>,
    count: i64,
    near: f32,
    far: f32,
}
fn surface(arrays: &VarArray, space: Transform3D, cone: &Cone) -> Option<Clipped> {
    let vertices = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .try_to::<PackedVector3Array>()
        .ok()?;
    let indices = arrays
        .at(ArrayType::INDEX.ord() as usize)
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    let count = if indices.is_empty() {
        vertices.len()
    } else {
        indices.len()
    };
    let points = vertices
        .as_slice()
        .iter()
        .map(|&v| space * v)
        .collect::<Vec<_>>();
    let beyond = points.iter().map(|&v| cone.outside(v)).collect::<Vec<_>>();
    let mut out = Clipped {
        near: f32::INFINITY,
        ..Default::default()
    };
    let id = |i: usize| {
        if indices.is_empty() {
            i
        } else {
            indices[i] as usize
        }
    };
    for i in (0..count / 3).map(|i| i * 3) {
        let ids = [id(i), id(i + 1), id(i + 2)];
        if ids.iter().any(|&i| i >= points.len()) {
            return None;
        }
        if beyond[ids[0]] & beyond[ids[1]] & beyond[ids[2]] != 0 {
            fan(&mut out.rest, ids, &UNIT);
            continue;
        }
        let triangle = ids.map(|i| points[i]);
        let mut poly = UNIT.to_vec();
        let mut kept = Vec::new();
        for &(normal, d) in &cone.planes {
            let (outside, inside) = split(&poly, triangle, normal, d);
            if !outside.is_empty() {
                kept.push(outside);
            }
            poly = inside;
            if poly.is_empty() {
                break;
            }
        }
        if poly.is_empty() {
            fan(&mut out.rest, ids, &UNIT);
            continue;
        }
        out.count += 1;
        for &point in &poly {
            let depth = cone.depth(at(triangle, point));
            out.near = out.near.min(depth);
            out.far = out.far.max(depth);
        }
        fan(&mut out.hole, ids, &poly);
        for piece in kept {
            fan(&mut out.rest, ids, &piece);
        }
    }
    (out.count > 0).then_some(out)
}
pub(super) fn cut(source: &Resource, space: Transform3D, cone: &Cone, zee: bool) -> VarDictionary {
    let mut rest = ArrayMesh::new_gd();
    let mut hole = ArrayMesh::new_gd();
    let array = source.clone().try_cast::<ArrayMesh>().ok();
    let mut count = 0i64;
    let mut near = f32::INFINITY;
    let mut far = 0.0f32;
    for i in 0..source.get_surface_count() {
        let mut arrays = source.surface_get_arrays(i);
        let primitive = array.as_ref().map_or(PrimitiveType::TRIANGLES, |m| {
            m.surface_get_primitive_type(i)
        });
        for custom in 6..10 {
            arrays.set(custom, &Variant::nil());
        }
        let plain = primitive != PrimitiveType::TRIANGLES
            || !arrays.at(ArrayType::BONES.ord() as usize).is_nil()
            || array
                .as_ref()
                .is_some_and(|m| m.get_blend_shape_count() > 0);
        let clipped = if plain {
            None
        } else {
            surface(&arrays, space, cone)
        };
        let flags = match &array {
            Some(mesh) if clipped.is_none() => {
                mesh.surface_get_format(i).ord() & ArrayFormat::FLAG_USE_8_BONE_WEIGHTS.ord()
            }
            _ => 0,
        };
        let (kept, removed) = if let Some(clipped) = clipped {
            count += clipped.count;
            near = near.min(clipped.near);
            far = far.max(clipped.far);
            (blend(&arrays, &clipped.rest), blend(&arrays, &clipped.hole))
        } else {
            (arrays, empty())
        };
        // A skinned surface with eight weights a vertex is refused without its flag.
        rest.add_surface_from_arrays_ex(primitive, &kept)
            .flags(ArrayFormat::from_ord(flags))
            .done();
        if !zee {
            hole.add_surface_from_arrays(PrimitiveType::TRIANGLES, &removed);
        }
        if let Some(mat) = source.surface_get_material(i) {
            if rest.get_surface_count() > i {
                rest.surface_set_material(i, &mat);
            }
            if !zee && hole.get_surface_count() > i {
                hole.surface_set_material(i, &mat);
            }
        }
    }
    if count == 0 {
        return vdict! {"mesh"=>source,"plug"=>&Variant::nil(),"removed"=>0i64,"near"=>0f64,"far"=>0f64};
    }
    if !zee {
        rest.set_meta(SOURCE, &source.to_variant());
    }
    vdict! {"mesh"=>&rest,"plug"=>&if zee{Variant::nil()}else{hole.to_variant()},"removed"=>count,"near"=>near,"far"=>far}
}
