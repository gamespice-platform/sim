//! Taper the imported sleeve around the shoulder-elbow-wrist chain in bind space.
use super::GSSimRigHooks;
use godot::classes::{
    ArrayMesh, MeshInstance3D, Skeleton3D, Skin,
    mesh::{ArrayFormat, ArrayType},
};
use godot::prelude::*;
use std::{cell::RefCell, collections::HashMap};

type Mesh = Gd<ArrayMesh>;
thread_local! {
    static CACHE: RefCell<HashMap<(i64, i64), Mesh>> = RefCell::new(HashMap::new());
}

fn bone(skin: &Gd<Skin>, sk: &Gd<Skeleton3D>, name: &str) -> Vector3 {
    for i in 0..skin.get_bind_count() {
        let index = skin.get_bind_bone(i);
        if (index >= 0 && sk.get_bone_name(index) == name) || skin.get_bind_name(i) == name {
            return skin.get_bind_pose(i).affine_inverse().origin;
        }
    }
    Vector3::new(f32::NAN, f32::NAN, f32::NAN)
}

fn smooth(start: f32, t: f32) -> f32 {
    let x = ((t - start) / (1.0 - start)).clamp(0., 1.);
    x * x * (3.0 - 2.0 * x)
}

fn vertices(arrays: &mut VarArray, a: Vector3, b: Vector3, c: Vector3, scale: f32) {
    let vertex = ArrayType::VERTEX.ord() as usize;
    let normal = ArrayType::NORMAL.ord() as usize;
    let mut verts = arrays.at(vertex).to::<PackedVector3Array>();
    let mut normals = arrays
        .at(normal)
        .try_to::<PackedVector3Array>()
        .unwrap_or_default();
    let ab = b - a;
    let bc = c - b;
    if ab.length_squared() == 0.0 || bc.length_squared() == 0.0 || scale <= 0.0 {
        return;
    }
    let upper = ab.normalized_or_zero();
    let lower = bc.normalized_or_zero();
    for (i, v) in verts.as_mut_slice().iter_mut().enumerate() {
        let t1 = ((*v - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
        let t2 = ((*v - b).dot(bc) / bc.length_squared()).clamp(0.0, 1.0);
        let p1 = a + ab * t1;
        let p2 = b + bc * t2;
        let (centre, axis, factor) = if v.distance_squared_to(p2) < v.distance_squared_to(p1) {
            (p2, lower, (0.71 + 0.14 * smooth(0., t2)) / scale)
        } else {
            (p1, upper, 0.60 + 0.10 * smooth(0.3, t1))
        };
        *v = centre + (*v - centre) * factor;
        if let Some(n) = normals.as_mut_slice().get_mut(i) {
            let along = axis * n.dot(axis);
            *n = ((*n - along) / factor + along).normalized_or_zero();
        }
    }
    arrays.set(vertex, &verts.to_variant());
    if !normals.is_empty() {
        arrays.set(normal, &normals.to_variant());
    }
}

fn slim(mesh: Mesh, skin: &Gd<Skin>, sk: &Gd<Skeleton3D>, scale: f64) -> Mesh {
    let a = bone(skin, sk, "upper_arm");
    let b = bone(skin, sk, "forearm");
    let c = bone(skin, sk, "hand");
    if !a.is_finite() || !b.is_finite() || !c.is_finite() {
        return mesh;
    }
    let key = (mesh.instance_id().to_i64(), (scale * 1000.0).round() as i64);
    if let Some(copy) = CACHE.with_borrow(|table| table.get(&key).cloned()) {
        return copy;
    }
    let mut out = ArrayMesh::new_gd();
    out.set_name(&mesh.get_name());
    for surface in 0..mesh.get_surface_count() {
        let mut arrays = mesh.surface_get_arrays(surface);
        let material = mesh.surface_get_material(surface);
        if material
            .as_ref()
            .is_some_and(|material| material.get_name() == "Sleeve")
        {
            vertices(&mut arrays, a, b, c, scale as f32);
        }
        let flags =
            mesh.surface_get_format(surface).ord() & ArrayFormat::FLAG_USE_8_BONE_WEIGHTS.ord();
        out.add_surface_from_arrays_ex(mesh.surface_get_primitive_type(surface), &arrays)
            .flags(ArrayFormat::from_ord(flags))
            .done();
        out.surface_set_material(surface, material.as_ref());
        out.surface_set_name(surface, &mesh.surface_get_name(surface));
    }
    CACHE.with_borrow_mut(|table| table.insert(key, out.clone()));
    out
}

pub(super) fn apply(root: &Gd<Node>, sk: &Gd<Skeleton3D>, scale: f64) {
    for node in root
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut part) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        if let Some(skin) = part.get_skin()
            && let Some(mesh) = part
                .get_mesh()
                .and_then(|mesh| mesh.try_cast::<ArrayMesh>().ok())
        {
            part.set_mesh(&slim(mesh, &skin, sk, scale));
        }
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn arm_slim(root: Gd<Node>, sk: Gd<Skeleton3D>, scale: f64) {
        apply(&root, &sk, scale);
    }

    #[func]
    fn slim_mesh(mesh: Mesh, skin: Gd<Skin>, sk: Gd<Skeleton3D>, scale: f64) -> Mesh {
        slim(mesh, &skin, &sk, scale)
    }

    #[func]
    fn slim_verts(mut arrays: VarArray, a: Vector3, b: Vector3, c: Vector3, scale: f64) {
        vertices(&mut arrays, a, b, c, scale as f32);
    }

    #[func]
    fn slim_bone(skin: Gd<Skin>, sk: Gd<Skeleton3D>, name: GString) -> Vector3 {
        bone(&skin, &sk, &name.to_string())
    }
}
