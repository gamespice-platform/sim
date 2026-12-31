//! Stage and cache the two view meshes, sharing only a source mesh and an identical fit.
use super::{GSSimViewArms, Obj, Rig};
use godot::classes::{
    ArrayMesh, Mesh, MeshInstance3D, Script, Skeleton3D, Skin,
    mesh::{ArrayFormat, ArrayType},
};
use godot::prelude::*;
mod mirror;
mod reshape;
pub(super) type Skel = Gd<Skeleton3D>;
type SkinRef = Gd<Skin>;
pub(super) type Instance = Gd<MeshInstance3D>;
const HIDDEN: &[&str] = &["Head", "Neck", "UpperLeg.L", "UpperLeg.R"];
const LEFT: &[&str] = &["Shoulder.L"];
pub(super) const BASE: &str = "res://addons/gs_player_char/nodes/gs_player_view_arms_mesh.gd";

fn cache() -> Option<VarDictionary> {
    try_load::<Script>(BASE)
        .ok()?
        .get("_strip_cache")
        .try_to()
        .ok()
}

pub(super) fn bind(sk: &Skel, skin: &SkinRef, at: i32) -> i32 {
    let name = skin.get_bind_name(at);
    if name.is_empty() {
        skin.get_bind_bone(at)
    } else {
        sk.find_bone(&name.to_string())
    }
}

pub(super) fn at(sk: &Skel, skin: &SkinRef, name: &str) -> Option<Vector3> {
    let bone = sk.find_bone(name);
    if bone < 0 {
        return None;
    }
    let index = (0..skin.get_bind_count()).find(|&i| bind(sk, skin, i) == bone)?;
    Some(skin.get_bind_pose(index).affine_inverse().origin)
}

fn cut(rig: &mut Rig, sk: &Skel, skin: Option<SkinRef>) -> Vector2 {
    let mut cut = Vector2::new(0.30, 0.78);
    let mut from = 0.185;
    if let Some(skin) = skin
        && let Some(shoulder) = at(sk, &skin, "UpperArm.R")
        && let Some(elbow) = at(sk, &skin, "LowerArm.R")
    {
        from = shoulder.x.abs();
        let length = (elbow.x - shoulder.x).abs();
        let scale = length / 0.233;
        if length >= 0.05 && ((scale - 1.0).abs() >= 0.02 || (from - 0.185).abs() >= 0.005) {
            cut = Vector2::new(from + 0.115 * scale, shoulder.y - 0.103 * scale);
        }
    }
    rig.set("_cut_past_shoulder", &(cut.x - from).max(0.0).to_variant());
    cut
}

fn key(rig: &Rig, mesh: &Gd<Mesh>) -> VarArray {
    let hide = rig.get("hide_vertex_fn").to::<Callable>();
    let hash = if hide.method_name().is_some_and(|s| s == "not_arm")
        && hide
            .object()
            .is_some_and(|n| n.instance_id() == rig.instance_id())
    {
        varray![
            StringName::from("not_arm"),
            rig.get_script().map(|s| s.instance_id().to_i64())
        ]
        .to_variant()
        .hash_u32()
    } else {
        hide.to_variant().hash_u32()
    };
    varray![
        mesh.instance_id().to_i64(),
        rig.get("mirror_support_forearm"),
        rig.get("sleeve_smooth_levels"),
        rig.get("forearm_taper"),
        rig.get("arm_girth"),
        rig.get("sleeve_fit").booleanize() && rig.get("real_hands").booleanize(),
        i64::from(hash)
    ]
}

fn seat(
    rig: &mut Rig,
    mesh: &mut Instance,
    two: &Gd<ArrayMesh>,
    one: &Gd<ArrayMesh>,
    cut: Vector2,
) {
    mesh.set_instance_shader_parameter("cut_region", &cut.to_variant());
    mesh.set_mesh(two);
    rig.set("_two_arm_mesh", &two.to_variant());
    rig.set("_one_arm_mesh", &one.to_variant());
}

pub(super) fn begin(rig: &mut Rig) {
    rig.set("_strip_phase_at", &0i64.to_variant());
    let Ok(figure) = rig.get("_arms").try_to::<Obj>() else {
        return;
    };
    let Ok(mut mesh) = figure.get("_mesh").try_to::<Instance>() else {
        return;
    };
    let Ok(sk) = figure.get("_skeleton").try_to::<Skel>() else {
        return;
    };
    let Some(source) = mesh.get_mesh() else {
        return;
    };
    let key = key(rig, &source);
    if let Some(row) = cache()
        .and_then(|v| v.get(&key))
        .and_then(|v| v.try_to::<VarArray>().ok())
        && row.len() == 5
        && row.at(0) == source.to_variant()
    {
        seat(
            rig,
            &mut mesh,
            &row.at(1).to(),
            &row.at(2).to(),
            row.at(3).to(),
        );
        rig.set("_cut_past_shoulder", &row.at(4));
        return;
    }
    let cut = cut(rig, &sk, mesh.get_skin());
    rig.set("_strip_old", &source.to_variant());
    rig.set("_strip_key", &key.to_variant());
    rig.set("_strip_instance", &mesh.to_variant());
    rig.set("_strip_skeleton", &sk.to_variant());
    rig.set("_strip_out", &ArrayMesh::new_gd().to_variant());
    rig.set("_strip_one", &ArrayMesh::new_gd().to_variant());
    rig.set("_strip_cut", &cut.to_variant());
    rig.set("_strip_surface", &0i64.to_variant());
    rig.set(
        "_strip_phase_at",
        &(if source.get_surface_count() > 0 {
            1i64
        } else {
            4
        })
        .to_variant(),
    );
}

fn under(sk: &Skel, mut bone: i32, roots: &[&str]) -> bool {
    while bone >= 0 && bone < sk.get_bone_count() {
        if roots.contains(&sk.get_bone_name(bone).to_string().as_str()) {
            return true;
        }
        bone = sk.get_bone_parent(bone);
    }
    false
}

fn indices(array: &VarArray) -> PackedInt32Array {
    array
        .at(ArrayType::INDEX.ord() as usize)
        .try_to()
        .unwrap_or_default()
}

fn discard(index: &PackedInt32Array, hidden: &[bool]) -> PackedInt32Array {
    let mut kept = PackedInt32Array::new();
    for tri in index.as_slice().chunks_exact(3) {
        if tri.iter().all(|&i| hidden.get(i as usize) == Some(&false)) {
            for &i in tri {
                kept.push(i);
            }
        }
    }
    kept
}

fn keep(array: &VarArray, sk: &Skel, skin: Option<SkinRef>, roots: &[&str]) -> PackedInt32Array {
    let n = array
        .at(ArrayType::VERTEX.ord() as usize)
        .to::<PackedVector3Array>()
        .len();
    let bones = array
        .at(ArrayType::BONES.ord() as usize)
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    let weights = array
        .at(ArrayType::WEIGHTS.ord() as usize)
        .try_to::<PackedFloat32Array>()
        .unwrap_or_default();
    let per = bones.len() / n.max(1);
    let index = indices(array);
    if per == 0 || weights.len() < n * per {
        return index;
    }
    let mut hidden = vec![false; n];
    let mut known = std::collections::HashMap::new();
    for (v, hide) in hidden.iter_mut().enumerate() {
        for i in v * per..v * per + per {
            if weights[i] <= 0.01 {
                continue;
            }
            if *known.entry(bones[i]).or_insert_with(|| {
                let b = bones[i];
                if let Some(s) = &skin {
                    b >= 0 && b < s.get_bind_count() && under(sk, bind(sk, s, b), roots)
                } else {
                    under(sk, b, roots)
                }
            }) {
                *hide = true;
                break;
            }
        }
    }
    let kept = discard(&index, &hidden);
    if kept.is_empty() && n > 0 {
        PackedInt32Array::from(&[0, 0, 0][..])
    } else {
        kept
    }
}

fn reduce(rig: &mut Rig, mesh: &Instance, sk: &Skel, source: &Gd<Mesh>, index: i32) {
    let mut arrays = source.surface_get_arrays(index);
    let mut verts = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .to::<PackedVector3Array>();
    let bones = arrays
        .at(ArrayType::BONES.ord() as usize)
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    let weights = arrays
        .at(ArrayType::WEIGHTS.ord() as usize)
        .try_to::<PackedFloat32Array>()
        .unwrap_or_default();
    let n = verts.len();
    let per = bones.len() / n.max(1);
    let hide = rig.get("hide_vertex_fn").to::<Callable>();
    let only_arms = hide.method_name().is_some_and(|name| name == "not_arm");
    let mut hidden = vec![false; n];
    let mut dominant = vec![-1; n];
    if per > 0 && weights.len() >= n * per {
        let names = (0..sk.get_bone_count())
            .map(|i| sk.get_bone_name(i))
            .collect::<Vec<_>>();
        for v in 0..n {
            let start = v * per;
            let mut best = start;
            for i in start + 1..start + per {
                if weights[i] > weights[best] {
                    best = i;
                }
            }
            dominant[v] = bones[best];
            let Some(name) = names.get(bones[best] as usize) else {
                continue;
            };
            hidden[v] = if only_arms {
                let name = name.to_string();
                ![
                    "Shoulder.",
                    "UpperArm.",
                    "LowerArm.",
                    "Hand",
                    "Thumb",
                    "Index",
                    "Middle",
                    "Ring",
                    "Pinky",
                ]
                .iter()
                .any(|s| name.starts_with(s))
            } else if hide.is_valid() {
                hide.callv(&varray![name, verts[v]]).booleanize()
            } else {
                matches!(name.to_string().as_str(), "Torso" | "Abdomen" | "Hips")
            };
        }
    }
    let mut index = indices(&arrays);
    if index.is_empty() {
        for i in 0..n {
            index.push(i as i32);
        }
    }
    arrays.set(
        ArrayType::INDEX.ord() as usize,
        &discard(&index, &hidden).to_variant(),
    );
    if let Some(skin) = mesh.get_skin() {
        reshape::arms(rig, &mut arrays, &mut verts, sk, &skin, &dominant);
    }
    let mut rest = PackedFloat32Array::new();
    for v in verts.as_slice() {
        for p in [v.x, v.y, v.z, 1.] {
            rest.push(p);
        }
    }
    arrays.set(ArrayType::VERTEX.ord() as usize, &verts.to_variant());
    arrays.set(ArrayType::CUSTOM0.ord() as usize, &rest.to_variant());
    if rig.get("mirror_support_forearm").booleanize()
        && let Some(skin) = mesh.get_skin()
    {
        mirror::mirror(&mut arrays, sk, &skin);
    }
    let index = keep(&arrays, sk, mesh.get_skin(), HIDDEN);
    arrays.set(ArrayType::INDEX.ord() as usize, &index.to_variant());
    rig.set("_strip_arrays", &arrays.to_variant());
}

fn cap(rig: &mut Rig, mesh: &Instance, sk: &Skel, source: &Gd<Mesh>, surface: i32) {
    let Ok(mut class) = try_load::<Script>("res://addons/gs_player_char/nodes/gs_view_arms_cap.gd")
    else {
        return;
    };
    let arrays = class
        .call(
            "cut_and_cap",
            &vslice![rig.get("_strip_arrays"), rig.get("_strip_cut")],
        )
        .to::<VarArray>();
    let mut one = arrays.duplicate_shallow();
    let kept = keep(&arrays, sk, mesh.get_skin(), LEFT);
    one.set(ArrayType::INDEX.ord() as usize, &kept.to_variant());
    let format = ArrayFormat::from_ord(7u64 << ArrayFormat::CUSTOM0_SHIFT.ord());
    for (name, row) in [("_strip_out", arrays), ("_strip_one", one)] {
        let mut out = rig.get(name).to::<Gd<ArrayMesh>>();
        out.add_surface_from_arrays_ex(source.surface_get_primitive_type(surface), &row)
            .flags(format)
            .done();
        out.surface_set_material(surface, source.surface_get_material(surface).as_ref());
    }
    rig.set("_strip_arrays", &VarArray::new().to_variant());
}

pub(super) fn step(rig: &mut Rig) -> bool {
    let phase = rig.get("_strip_phase_at").to::<i64>();
    if !(1..=4).contains(&phase) {
        return true;
    }
    let source = rig.get("_strip_old").to::<Gd<Mesh>>();
    let sk = rig.get("_strip_skeleton").to::<Skel>();
    let mut mesh = rig.get("_strip_instance").to::<Instance>();
    let i = rig.get("_strip_surface").to::<i32>();
    let next = match phase {
        1 => {
            reduce(rig, &mesh, &sk, &source, i);
            2
        }
        2 => {
            if let Ok(mut class) =
                try_load::<Script>("res://addons/gs_player_char/nodes/gs_view_arms_smooth.gd")
            {
                let arrays = class.call(
                    "subdivide",
                    &vslice![rig.get("_strip_arrays"), rig.get("sleeve_smooth_levels")],
                );
                rig.set("_strip_arrays", &arrays);
            }
            3
        }
        3 => {
            cap(rig, &mesh, &sk, &source, i);
            rig.set("_strip_surface", &(i + 1).to_variant());
            if i + 1 < source.get_surface_count() {
                1
            } else {
                4
            }
        }
        _ => {
            let two = rig.get("_strip_out").to::<Gd<ArrayMesh>>();
            let one = rig.get("_strip_one").to::<Gd<ArrayMesh>>();
            let cut = rig.get("_strip_cut").to::<Vector2>();
            seat(rig, &mut mesh, &two, &one, cut);
            if let Some(mut cache) = cache() {
                cache.set(
                    rig.get("_strip_key"),
                    varray![source, two, one, cut, rig.get("_cut_past_shoulder")],
                );
            }
            for name in [
                "_strip_old",
                "_strip_instance",
                "_strip_skeleton",
                "_strip_out",
                "_strip_one",
            ] {
                rig.set(name, &Variant::nil());
            }
            0
        }
    };
    rig.set("_strip_phase_at", &next.to_variant());
    next == 0
}

#[godot_api(secondary)]
impl GSSimViewArms {
    #[func]
    fn strip_begin(mut arms: Rig) {
        begin(&mut arms);
    }
    #[func]
    fn strip_step(mut arms: Rig) -> bool {
        step(&mut arms)
    }
}
