//! A sever keeps the source mesh intact. The flying limb uses the original
//! skin weights and the body's copy drops only triangles stretched by collapse.
use super::super::GSSimNpcLimbs;
use godot::builtin::AnyArray;
use godot::classes::{
    ArrayMesh, Mesh, MeshInstance3D, Node, Skeleton3D, Skin,
    mesh::{ArrayFormat, ArrayType, PrimitiveType},
};
use godot::prelude::*;
use std::collections::HashMap;

const PRISTINE: &str = "gs_npc_pristine_mesh";
const COLLAPSED: &str = "gs_npc_collapsed_bones";
const MAX_CUTS: usize = 256;

fn parts(model: &Gd<Node>) -> Vec<Gd<MeshInstance3D>> {
    model
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
        .filter_map(|node| node.try_cast().ok())
        .collect()
}

fn stream<T: godot::meta::FromGodot + Default>(arrays: &VarArray, kind: ArrayType) -> T {
    arrays
        .get(kind.ord() as usize)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn indices(arrays: &VarArray, count: usize) -> PackedInt32Array {
    let index: PackedInt32Array = stream(arrays, ArrayType::INDEX);
    if index.is_empty() {
        (0..count as i32).collect::<Vec<_>>().into()
    } else {
        index
    }
}

fn binding(sk: &Gd<Skeleton3D>, skin: &Gd<Skin>, bind: i32) -> i32 {
    let bone = skin.get_bind_bone(bind);
    if bone >= 0 {
        bone
    } else {
        sk.find_bone(&GString::from(&skin.get_bind_name(bind)))
    }
}

fn posed(sk: &Gd<Skeleton3D>, skin: &Gd<Skin>, arrays: &VarArray) -> PackedVector3Array {
    let mut verts: PackedVector3Array = stream(arrays, ArrayType::VERTEX);
    let bones: PackedInt32Array = stream(arrays, ArrayType::BONES);
    let weights: PackedFloat32Array = stream(arrays, ArrayType::WEIGHTS);
    if verts.is_empty() || weights.len() != bones.len() || bones.is_empty() {
        return verts;
    }
    let per = bones.len() / verts.len();
    let transforms: Vec<_> = (0..skin.get_bind_count())
        .map(|i| {
            let bone = binding(sk, skin, i);
            if bone >= 0 {
                sk.get_bone_global_pose(bone) * skin.get_bind_pose(i)
            } else {
                Transform3D::IDENTITY
            }
        })
        .collect();
    for (i, vert) in verts.as_mut_slice().iter_mut().enumerate() {
        let mut pos = Vector3::ZERO;
        let mut total = 0.;
        for j in i * per..(i + 1) * per {
            let weight = weights.as_slice()[j];
            if weight > 0.
                && let Some(transform) = transforms.get(bones.as_slice()[j] as usize)
            {
                pos += (*transform * *vert) * weight;
                total += weight;
            }
        }
        if total > 0. {
            *vert = pos / total;
        }
    }
    verts
}

fn longest(points: &[Vector3], tri: &[i32]) -> f32 {
    let a = points[tri[0] as usize];
    let b = points[tri[1] as usize];
    let c = points[tri[2] as usize];
    a.distance_to(b).max(b.distance_to(c)).max(c.distance_to(a))
}

fn trimmed(
    sk: &Gd<Skeleton3D>,
    skin: &Gd<Skin>,
    src: &Gd<ArrayMesh>,
    before: &[PackedVector3Array],
    grow: f32,
) -> Option<Gd<ArrayMesh>> {
    let mut dst = ArrayMesh::new_gd();
    let mut changed = false;
    let size = src.get_aabb().size;
    let floor = size.x.max(size.y).max(size.z) * 0.03;
    for (s, was) in before.iter().enumerate() {
        let mut arrays = src.surface_get_arrays(s as i32);
        let after = posed(sk, skin, &arrays);
        let tris = indices(&arrays, after.len());
        let mut kept = Vec::with_capacity(tris.len());
        for tri in tris.as_slice().as_chunks::<3>().0 {
            let e0 = longest(was.as_slice(), tri);
            let e1 = longest(after.as_slice(), tri);
            if e1 <= e0 * grow || e1 - e0 <= floor {
                kept.extend_from_slice(tri);
            }
        }
        changed |= kept.len() != tris.len();
        if kept.is_empty() {
            kept.extend_from_slice(&[0, 0, 0]);
        }
        arrays.set(
            ArrayType::INDEX.ord() as usize,
            &PackedInt32Array::from(kept).to_variant(),
        );
        let flags = ArrayFormat::from_ord(
            src.surface_get_format(s as i32).ord() & ArrayFormat::FLAG_USE_8_BONE_WEIGHTS.ord(),
        );
        dst.add_surface_from_arrays_ex(PrimitiveType::TRIANGLES, &arrays)
            .flags(flags)
            .done();
        if let Some(mat) = src.surface_get_material(s as i32) {
            dst.surface_set_material(s as i32, &mat);
        }
    }
    changed.then_some(dst)
}

pub(super) fn collapse(
    sk: &mut Gd<Skeleton3D>,
    model: &Gd<Node>,
    root: i32,
    grow: f32,
    cache: &mut VarDictionary,
) {
    let mut earlier = if sk.has_meta(COLLAPSED) {
        sk.get_meta(COLLAPSED)
            .try_to::<VarArray>()
            .unwrap_or_default()
    } else {
        VarArray::new()
    };
    let mut pending = Vec::new();
    let mut reused = Vec::new();
    for mut mi in parts(model) {
        let (Some(src), Some(skin)) = (
            mi.get_mesh().and_then(|m| m.try_cast::<ArrayMesh>().ok()),
            mi.get_skin(),
        ) else {
            continue;
        };
        let key = GString::from(&format!(
            "{}|{root}|{}",
            src.instance_id().to_i64(),
            earlier.to_variant().stringify()
        ));
        if !mi.has_meta(PRISTINE) {
            mi.set_meta(PRISTINE, &src.to_variant());
        }
        if let Some(cached) = cache.get(&key) {
            reused.push((mi, cached));
            continue;
        }
        let before: Vec<_> = (0..src.get_surface_count())
            .map(|s| posed(sk, &skin, &src.surface_get_arrays(s)))
            .collect();
        pending.push((mi, src, skin, key, before));
    }
    sk.set_bone_pose_scale(root, Vector3::ONE * 0.001);
    earlier.push(&root.to_variant());
    sk.set_meta(COLLAPSED, &earlier.to_variant());
    for (mut mi, cut) in reused {
        if let Ok(mesh) = cut.try_to::<Gd<Mesh>>() {
            mi.set_mesh(&mesh);
        }
    }
    for (mut mi, src, skin, key, before) in pending {
        let cut = trimmed(sk, &skin, &src, &before, grow);
        if let Some(mesh) = cut.as_ref() {
            mi.set_mesh(mesh);
        }
        if cache.len() >= MAX_CUTS {
            cache.clear();
        }
        cache.set(&key, &cut.to_variant());
    }
}

fn axis(sk: &Gd<Skeleton3D>, root: i32) -> Vector3 {
    let here = sk.get_bone_global_rest(root).origin;
    let parent = sk.get_bone_parent(root);
    if parent >= 0 {
        let direction = here - sk.get_bone_global_rest(parent).origin;
        if direction.length() > 0.001 {
            return direction.normalized();
        }
    }
    for i in 0..sk.get_bone_count() {
        if sk.get_bone_parent(i) == root {
            let direction = sk.get_bone_global_rest(i).origin - here;
            if direction.length() > 0.001 {
                return direction.normalized();
            }
        }
    }
    Vector3::DOWN
}

fn subtree(sk: &Gd<Skeleton3D>, root: i32) -> Vec<bool> {
    let mut inside = vec![false; sk.get_bone_count() as usize];
    inside[root as usize] = true;
    for i in 0..sk.get_bone_count() {
        let mut p = i;
        while p >= 0 && !inside[p as usize] {
            p = sk.get_bone_parent(p);
        }
        inside[i as usize] = p >= 0;
    }
    inside
}

fn flags(
    sk: &Gd<Skeleton3D>,
    skin: Option<&Gd<Skin>>,
    arrays: &VarArray,
    inside: &[bool],
    count: usize,
) -> Vec<bool> {
    let bones: PackedInt32Array = stream(arrays, ArrayType::BONES);
    let weights: PackedFloat32Array = stream(arrays, ArrayType::WEIGHTS);
    if count == 0 || bones.is_empty() || weights.len() != bones.len() {
        return Vec::new();
    }
    let per = bones.len() / count;
    let binds: Vec<_> = skin
        .map(|skin| {
            (0..skin.get_bind_count())
                .map(|i| binding(sk, skin, i))
                .collect()
        })
        .unwrap_or_default();
    (0..count)
        .map(|i| {
            let mut weight = 0.;
            for j in i * per..(i + 1) * per {
                let bind = bones.as_slice()[j];
                let bone = binds.get(bind as usize).copied().unwrap_or(bind);
                if inside.get(bone as usize).copied().unwrap_or(false) {
                    weight += weights.as_slice()[j];
                }
            }
            weight >= 0.5
        })
        .collect()
}

#[derive(Copy, Clone)]
struct Corner {
    pos: Vector3,
    normal: Vector3,
    uv: Vector2,
}
impl Corner {
    fn between(self, other: Self, t: f32) -> Self {
        Self {
            pos: self.pos.lerp(other.pos, t),
            normal: self.normal.lerp(other.normal, t).normalized(),
            uv: self.uv.lerp(other.uv, t),
        }
    }
}

#[derive(Default)]
struct Cut {
    vertices: PackedVector3Array,
    normals: PackedVector3Array,
    uv: PackedVector2Array,
    indices: PackedInt32Array,
}
impl Cut {
    fn push(&mut self, v: Corner) -> i32 {
        let index = self.vertices.len() as i32;
        self.vertices.push(v.pos);
        self.normals.push(v.normal);
        self.uv.push(v.uv);
        index
    }

    fn clipped(&mut self, tri: [Corner; 3], axis: Vector3) {
        let mut polygon = Vec::with_capacity(4);
        for i in 0..3 {
            let a = tri[i];
            let b = tri[(i + 1) % 3];
            let da = a.pos.dot(axis);
            let db = b.pos.dot(axis);
            if da >= 0. {
                polygon.push(a);
            }
            if (da >= 0.) != (db >= 0.) {
                polygon.push(a.between(b, da / (da - db)));
            }
        }
        for i in 1..polygon.len().saturating_sub(1) {
            for corner in [polygon[0], polygon[i], polygon[i + 1]] {
                let index = self.push(corner);
                self.indices.push(index);
            }
        }
    }

    fn arrays(self) -> VarArray {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(
            ArrayType::VERTEX.ord() as usize,
            &self.vertices.to_variant(),
        );
        arrays.set(ArrayType::NORMAL.ord() as usize, &self.normals.to_variant());
        arrays.set(ArrayType::TEX_UV.ord() as usize, &self.uv.to_variant());
        arrays.set(ArrayType::INDEX.ord() as usize, &self.indices.to_variant());
        arrays
    }
}

fn surface(
    sk: &Gd<Skeleton3D>,
    skin: Option<&Gd<Skin>>,
    arrays: &VarArray,
    inside: &[bool],
    centre: Vector3,
    axis: Vector3,
) -> Option<VarArray> {
    let verts: PackedVector3Array = stream(arrays, ArrayType::VERTEX);
    let flags = flags(sk, skin, arrays, inside, verts.len());
    if flags.is_empty() {
        return None;
    }
    let normals: PackedVector3Array = stream(arrays, ArrayType::NORMAL);
    let uvs: PackedVector2Array = stream(arrays, ArrayType::TEX_UV);
    let corner = |i: usize| Corner {
        pos: verts.as_slice()[i] - centre,
        normal: normals.as_slice().get(i).copied().unwrap_or(Vector3::UP),
        uv: uvs.as_slice().get(i).copied().unwrap_or(Vector2::ZERO),
    };
    let mut cut = Cut::default();
    let mut remap = HashMap::new();
    for tri in indices(arrays, verts.len()).as_slice().as_chunks::<3>().0 {
        let ids = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        match ids.iter().filter(|i| flags[**i]).count() {
            0 => continue,
            3 => {
                for i in ids {
                    let index = *remap.entry(i).or_insert_with(|| cut.push(corner(i)));
                    cut.indices.push(index);
                }
            }
            _ => cut.clipped(ids.map(corner), axis),
        }
    }
    (!cut.indices.is_empty()).then(|| cut.arrays())
}

pub(super) fn limb(
    sk: &Gd<Skeleton3D>,
    model: &Gd<Node>,
    root: i32,
    key: &GString,
    cache: &mut VarDictionary,
) -> Option<Gd<ArrayMesh>> {
    let sources: Vec<_> = parts(model)
        .into_iter()
        .filter_map(|mi| {
            let src = if mi.has_meta(PRISTINE) {
                mi.get_meta(PRISTINE).try_to::<Gd<Mesh>>().ok()
            } else {
                mi.get_mesh()
            }?;
            Some((mi, src))
        })
        .collect();
    let key = sources.first().map_or_else(
        || key.clone(),
        |(_, src)| GString::from(&format!("{key}#{}", src.instance_id().to_i64())),
    );
    if let Some(cached) = cache.get(&key) {
        return cached.try_to().ok();
    }
    let inside = subtree(sk, root);
    let centre = sk.get_bone_global_rest(root).origin;
    let axis = axis(sk, root);
    let mut mesh = ArrayMesh::new_gd();
    for (mi, src) in sources {
        let skin = mi.get_skin();
        for s in 0..src.get_surface_count() {
            let Some(arrays) = surface(
                sk,
                skin.as_ref(),
                &src.surface_get_arrays(s),
                &inside,
                centre,
                axis,
            ) else {
                continue;
            };
            mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
            if let Some(mat) = mi
                .get_surface_override_material(s)
                .or_else(|| src.surface_get_material(s))
                && godot::classes::DisplayServer::singleton().get_name() != "headless"
            {
                let last = mesh.get_surface_count() - 1;
                mesh.surface_set_material(last, &mat);
            }
        }
    }
    let result = (mesh.get_surface_count() > 0).then_some(mesh);
    cache.set(&key, &result.to_variant());
    result
}

pub(crate) fn restore(mut sk: Gd<Skeleton3D>, model: Option<Gd<Node>>) {
    if sk.has_meta(COLLAPSED) {
        let gone = sk.get_meta(COLLAPSED).to::<VarArray>();
        for bone in gone.iter_shared() {
            sk.set_bone_pose_scale(bone.to::<i64>() as i32, Vector3::ONE)
        }
        sk.remove_meta(COLLAPSED);
    }
    for mut child in sk.get_children().iter_shared() {
        if child.is_class("BoneAttachment3D") {
            let name = child.get_name().to_string();
            if name.starts_with("Stump_") || name.starts_with("Wound_") {
                sk.remove_child(&child);
                child.queue_free();
            }
        }
    }
    if let Some(root) = model.or_else(|| sk.get_owner()).or_else(|| sk.get_parent()) {
        for mut mesh in parts(&root) {
            if mesh.has_meta(PRISTINE) {
                let source = mesh.get_meta(PRISTINE);
                mesh.set("mesh", &source);
                mesh.remove_meta(PRISTINE);
            }
        }
    }
}

#[godot_api(secondary)]
impl GSSimNpcLimbs {
    #[func]
    fn restore_gibs(sk: Gd<Skeleton3D>, model: Option<Gd<Node>>) {
        restore(sk, model)
    }
    #[func]
    fn prebake_gibs(
        mut sk: Gd<Skeleton3D>,
        model: Gd<Node>,
        prefix: GString,
        defs: VarDictionary,
        mut cache: VarDictionary,
        mut collapse_cache: VarDictionary,
    ) -> i64 {
        if sk.has_meta(COLLAPSED) && !sk.get_meta(COLLAPSED).to::<VarArray>().is_empty() {
            return 0;
        }
        let mut count = 0;
        for (name, row) in defs.iter_shared() {
            let def = crate::any_dict::element(&row);
            let Some(bone) = def
                .get("bones")
                .and_then(|v| v.try_to::<AnyArray>().ok())
                .and_then(|v| v.get(0))
            else {
                continue;
            };
            let root = sk.find_bone(&bone.stringify());
            if root < 0 {
                continue;
            }
            let key = GString::from(format!("{prefix}/{name}").as_str());
            limb(&sk, &model, root, &key, &mut cache);
            collapse(&mut sk, &model, root, 2., &mut collapse_cache);
            restore(sk.clone(), Some(model.clone()));
            count += 1;
        }
        count
    }
    #[func]
    fn skinned(sk: Gd<Skeleton3D>, mi: Gd<MeshInstance3D>, arrays: VarArray) -> PackedVector3Array {
        mi.get_skin().map_or_else(
            || stream(&arrays, ArrayType::VERTEX),
            |skin| posed(&sk, &skin, &arrays),
        )
    }
    #[func]
    fn collapse_bone(
        mut sk: Gd<Skeleton3D>,
        model: Gd<Node>,
        root: i32,
        grow: f64,
        mut cache: VarDictionary,
    ) {
        collapse(&mut sk, &model, root, grow as f32, &mut cache)
    }
    #[func]
    fn limb_axis(sk: Gd<Skeleton3D>, root: i32) -> Vector3 {
        axis(&sk, root)
    }
    #[func]
    fn limb_mesh(
        sk: Gd<Skeleton3D>,
        model: Gd<Node>,
        root: i32,
        key: GString,
        mut cache: VarDictionary,
    ) -> Option<Gd<ArrayMesh>> {
        limb(&sk, &model, root, &key, &mut cache)
    }
}
