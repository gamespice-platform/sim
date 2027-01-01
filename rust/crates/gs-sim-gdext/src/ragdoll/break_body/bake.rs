//! Bake selected triangles at the current pose and seal both sides of each cut.
use super::{GSSimRagdollBodies, Mesh, Skeleton3D};
use crate::skin_mesh::GSSimSkinMesh;
use godot::classes::{
    ArrayMesh, BoneAttachment3D, MeshInstance3D, ResourceLoader, StandardMaterial3D,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn bake_bones(
        mesh: Mesh,
        skeleton: Gd<Skeleton3D>,
        bones: PackedInt32Array,
        cap: Color,
    ) -> Option<Mesh> {
        bake(&mesh, &skeleton, &bones, cap)
    }
}

pub(super) fn bake(
    mesh: &Mesh,
    skeleton: &Gd<Skeleton3D>,
    bones: &PackedInt32Array,
    cap: Color,
) -> Option<Mesh> {
    let skin = mesh.get_skin()?;
    let source = mesh.get_mesh()?;
    let cache =
        ResourceLoader::singleton().load("res://addons/gs_player_char/core/gs_skin_surfaces.gd")?;
    GSSimSkinMesh::surfaces(Some(source.clone()), cache.clone().upcast());
    let native = cache
        .get("_natives")
        .to::<VarDictionary>()
        .get(source.instance_id().to_i64())?
        .try_to::<Gd<GSSimSkinMesh>>()
        .ok()?;
    let mut binds = PackedInt32Array::new();
    let mut wanted = PackedByteArray::new();
    for i in 0..skin.get_bind_count() {
        let mut bone = skin.get_bind_bone(i);
        if bone < 0 {
            bone = skeleton.find_bone(&skin.get_bind_name(i).to_string());
        }
        binds.push(bone);
        wanted.push(u8::from(bone >= 0 && bones.as_slice().contains(&bone)));
    }
    let world = skeleton.get_global_transform();
    let found = if cap.a > 0.0 {
        native
            .bind()
            .bake_capped(skeleton.clone(), skin, binds, wanted, world)
    } else {
        native
            .bind()
            .bake(skeleton.clone(), skin, binds, wanted, world)
    };
    if found.is_empty() {
        return None;
    }
    let mut baked = ArrayMesh::new_gd();
    let mut piece = MeshInstance3D::new_alloc();
    piece.set_position(found.at(0).to());
    let override_mat = mesh.get_material_override();
    let capped = found
        .iter_shared()
        .skip(1)
        .any(|p| p.to::<VarArray>().at(0).to::<i64>() < 0);
    if !capped {
        piece.set_material_override(override_mat.as_ref());
    }
    for part in found.iter_shared().skip(1) {
        let part = part.to::<VarArray>();
        let index = part.at(0).to::<i32>();
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &part.at(1));
        arrays.set(ArrayType::NORMAL.ord() as usize, &part.at(2));
        arrays.set(ArrayType::TEX_UV.ord() as usize, &part.at(3));
        if !part.at(4).to::<PackedColorArray>().is_empty() {
            arrays.set(ArrayType::COLOR.ord() as usize, &part.at(4));
        }
        baked.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        let last = baked.get_surface_count() - 1;
        if index < 0 {
            let mut mat = StandardMaterial3D::new_gd();
            mat.set_albedo(cap);
            mat.set_roughness(0.6);
            mat.set("cull_mode", &2i64.to_variant());
            baked.surface_set_name(last, "lid");
            baked.surface_set_material(last, &mat);
        } else if capped || override_mat.is_none() {
            if let Some(mat) = override_mat
                .clone()
                .or_else(|| mesh.get_active_material(index))
            {
                baked.surface_set_material(last, &mat);
            }
        }
    }
    piece.set_mesh(&baked);
    Some(piece)
}

pub(super) fn stump(skeleton: &mut Gd<Skeleton3D>, bones: &PackedInt32Array, baked: &Mesh) {
    let Some(from) = baked
        .get_mesh()
        .and_then(|mesh| mesh.try_cast::<ArrayMesh>().ok())
    else {
        return;
    };
    let mut mesh = ArrayMesh::new_gd();
    for i in 0..from.get_surface_count() {
        if from.surface_get_name(i) != "lid" {
            continue;
        }
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &from.surface_get_arrays(i));
        if let Some(mat) = from.surface_get_material(i) {
            let material = mesh.get_surface_count() - 1;
            mesh.surface_set_material(material, &mat);
        }
    }
    if mesh.get_surface_count() == 0 {
        return;
    }
    // Prefer the longest chain over stray foot targets hung off the root.
    let mut at = -1;
    let mut most = 0;
    for &bone in bones.as_slice() {
        let parent = skeleton.get_bone_parent(bone);
        if parent < 0 || bones.as_slice().contains(&parent) {
            continue;
        }
        let mut under = 0;
        for &other in bones.as_slice() {
            let mut p = other;
            while p >= 0 && p != bone {
                p = skeleton.get_bone_parent(p);
            }
            if p == bone {
                under += 1;
            }
        }
        if under > most {
            most = under;
            at = parent;
        }
    }
    if at < 0 {
        return;
    }
    let mut holder = BoneAttachment3D::new_alloc();
    holder.set_name("Stump");
    holder.set_meta("gs_stump", &true.to_variant());
    skeleton.add_child(&holder);
    holder.set("bone_name", &skeleton.get_bone_name(at).to_variant());
    let mut cut = MeshInstance3D::new_alloc();
    cut.set_name("Stump");
    cut.set_mesh(&mesh);
    let world = skeleton.get_global_transform() * skeleton.get_bone_global_pose(at);
    cut.set_transform(
        world.affine_inverse() * Transform3D::new(Basis::IDENTITY, baked.get_position()),
    );
    holder.add_child(&cut);
}
