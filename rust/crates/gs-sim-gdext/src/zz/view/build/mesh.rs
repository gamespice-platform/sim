//! Cached geometry cuts and per-clip rotations. Shared source resources are
//! only read. A named clip is copied before its keyframes are changed.
use super::{GSSimZombieView, Obj};
use godot::builtin::AnyArray;
use godot::classes::{
    Animation, AnimationLibrary, ArrayMesh, Skeleton3D, Skin,
    animation::TrackType,
    mesh::{ArrayFormat, ArrayType, PrimitiveType},
};
use godot::prelude::*;

pub(super) fn cut(
    script: &mut Obj,
    mesh: Gd<ArrayMesh>,
    skin: &Gd<Skin>,
    skeleton: &Gd<Skeleton3D>,
    bones: &AnyArray,
) -> Gd<ArrayMesh> {
    if bones.is_empty() {
        return mesh;
    }
    let mut cache = script.get("_cut_cache").to::<VarDictionary>();
    let key = GString::from(
        format!(
            "{} {}",
            mesh.instance_id().to_i64(),
            bones.to_variant().stringify()
        )
        .as_str(),
    );
    if let Some(hit) = cache.get(&key).and_then(|v| v.try_to().ok()) {
        return hit;
    }
    let gone: Vec<_> = (0..skin.get_bind_count())
        .map(|index| {
            let bone = skin.get_bind_bone(index);
            let name = if bone >= 0 {
                skeleton.get_bone_name(bone)
            } else {
                GString::from(&skin.get_bind_name(index))
            };
            bones
                .iter_shared()
                .any(|b| b.stringify() == name)
        })
        .collect();
    let mut dst = ArrayMesh::new_gd();
    for surface in 0..mesh.get_surface_count() {
        let mut arrays = mesh.surface_get_arrays(surface);
        let vertices = arrays
            .at(ArrayType::VERTEX.ord() as usize)
            .to::<PackedVector3Array>();
        let Some(joints) = arrays
            .at(ArrayType::BONES.ord() as usize)
            .try_to::<PackedInt32Array>()
            .ok()
        else {
            return mesh;
        };
        let Some(weights) = arrays
            .at(ArrayType::WEIGHTS.ord() as usize)
            .try_to::<PackedFloat32Array>()
            .ok()
        else {
            return mesh;
        };
        let Some(indices) = arrays
            .at(ArrayType::INDEX.ord() as usize)
            .try_to::<PackedInt32Array>()
            .ok()
        else {
            return mesh;
        };
        if vertices.is_empty() || weights.len() != joints.len() {
            return mesh;
        }
        let per = joints.len() / vertices.len();
        let mut kept = Vec::with_capacity(indices.len());
        for face in indices.as_slice().chunks_exact(3) {
            let hide = face.iter().any(|&i| {
                let first = i as usize * per;
                (first..first + per).any(|slot| {
                    weights.as_slice()[slot] > 0.02
                        && gone
                            .get(joints.as_slice()[slot] as usize)
                            .copied()
                            .unwrap_or(false)
                })
            });
            if !hide {
                kept.extend_from_slice(face)
            }
        }
        if kept.is_empty() {
            continue;
        }
        arrays.set(
            ArrayType::INDEX.ord() as usize,
            &PackedInt32Array::from(kept).to_variant(),
        );
        let flags = ArrayFormat::from_ord(
            mesh.surface_get_format(surface).ord() & ArrayFormat::FLAG_USE_8_BONE_WEIGHTS.ord(),
        );
        dst.add_surface_from_arrays_ex(PrimitiveType::TRIANGLES, &arrays)
            .flags(flags)
            .done();
        if let Some(mat) = mesh.surface_get_material(surface) {
            let index = dst.get_surface_count() - 1;
            dst.surface_set_material(index, &mat)
        }
    }
    cache.set(&key, &dst);
    dst
}

fn turn(animation: &mut Gd<Animation>, bones: &VarDictionary) {
    for track in 0..animation.get_track_count() {
        if animation.track_get_type(track) != TrackType::ROTATION_3D {
            continue;
        }
        let path = animation.track_get_path(track);
        if path.get_subname_count() != 1 {
            continue;
        }
        let bone = path.get_subname(0).to_string();
        let name = bone
            .rsplit_once('.')
            .map_or(bone.as_str(), |(name, _)| name);
        let Some(mut degrees) = bones.get(name).and_then(|v| v.try_to::<Vector3>().ok()) else {
            continue;
        };
        if bone.ends_with(".R") {
            degrees.y = -degrees.y;
            degrees.z = -degrees.z
        }
        let rotation = Quaternion::from_euler(degrees * (std::f32::consts::PI / 180.));
        for key in 0..animation.track_get_key_count(track) {
            let pose = animation.track_get_key_value(track, key).to::<Quaternion>();
            animation.track_set_key_value(track, key, &(rotation * pose).to_variant());
        }
    }
}

pub(super) fn baked(
    script: &mut Obj,
    key: &StringName,
    library: Gd<AnimationLibrary>,
    turns: VarDictionary,
) -> Gd<AnimationLibrary> {
    if turns.is_empty() {
        return library;
    }
    let mut cache = script.get("_baked").to::<VarDictionary>();
    if let Some(known) = cache.get(key).and_then(|v| v.try_to::<VarArray>().ok())
        && known.len() >= 3
        && known.at(0) == library.to_variant()
        && known.at(1) == turns.to_variant()
    {
        return known.at(2).to();
    }
    let mut out = AnimationLibrary::new_gd();
    for clip in library.get_animation_list().iter_shared() {
        let Some(mut animation) = library.get_animation(&clip) else {
            continue;
        };
        if let Some(bones) = turns
            .get(&clip)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            && let Some(mut copy) = animation
                .duplicate_resource_ex()
                .deep_internal()
                .done_or_null()
                .and_then(|v| v.try_cast::<Animation>().ok())
        {
            turn(&mut copy, &bones);
            animation = copy;
        }
        let _ = out.add_animation(&clip, &animation);
    }
    cache.set(key, &varray![&library, &turns, &out]);
    out
}

#[godot_api(secondary)]
impl GSSimZombieView {
    #[func]
    fn without_bones(
        mut script: Obj,
        mesh: Gd<ArrayMesh>,
        skin: Gd<Skin>,
        skeleton: Gd<Skeleton3D>,
        bones: AnyArray,
    ) -> Gd<ArrayMesh> {
        cut(&mut script, mesh, &skin, &skeleton, &bones)
    }
    #[func]
    fn baked_turns(
        mut script: Obj,
        key: StringName,
        library: Option<Gd<AnimationLibrary>>,
        turns: VarDictionary,
    ) -> Option<Gd<AnimationLibrary>> {
        library.map(|library| baked(&mut script, &key, library, turns))
    }
}
