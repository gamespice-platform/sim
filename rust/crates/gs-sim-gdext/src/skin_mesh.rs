//! `GSSimSkinMesh`: one skinned mesh's surfaces as a dead body reads them (`GSSkinSurfaces`), and the
//! limbs baked out of them (`GSPlayerBodyBreak.bake_bones`).
//!
//! The kernel is `gs_sim_figure::skin`. This side keeps a copy of each surface's arrays, reads the
//! skeleton's poses and hands the finished arrays to the native body break path. Drawing only.

use godot::classes::{Mesh, Skeleton3D, Skin, mesh::ArrayType};
use godot::prelude::*;
use gs_sim_figure::skin::{Baked, Binds, SkinSurface};
use gs_sim_math::{Vec3, Xform};

struct Surface {
    number: i64,
    skin: SkinSurface,
    uvs: PackedVector2Array,
    /// Empty unless there is one per vertex.
    colors: PackedColorArray,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSkinMesh {
    surfaces: Vec<Surface>,
}

#[godot_api]
impl GSSimSkinMesh {
    #[constant]
    const API: i64 = 1;

    #[func]
    pub(crate) fn surfaces(mesh: Option<Gd<Mesh>>, cache: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimSkinMesh.surfaces");
        let Some(mesh) = mesh else {
            return VarArray::new();
        };
        let key = mesh.instance_id().to_i64();
        let mut kept = cache.get("_kept").to::<VarDictionary>();
        if let Some(found) = kept.get(key) {
            return found.to();
        }
        let mut natives = cache.get("_natives").to::<VarDictionary>();
        if kept.len() >= 64 {
            kept.clear();
            natives.clear();
        }
        let mut sorter = Self::new_gd();
        let mut out = VarArray::new();
        for number in 0..mesh.get_surface_count() {
            let arrays = mesh.surface_get_arrays(number);
            if arrays.len() <= ArrayType::WEIGHTS.ord() as usize {
                continue;
            }
            let read = |kind: ArrayType| arrays.get(kind.ord() as usize).unwrap_or_default();
            let verts = read(ArrayType::VERTEX)
                .try_to::<PackedVector3Array>()
                .unwrap_or_default();
            let bones = read(ArrayType::BONES)
                .try_to::<PackedInt32Array>()
                .unwrap_or_default();
            let weights = read(ArrayType::WEIGHTS)
                .try_to::<PackedFloat32Array>()
                .unwrap_or_default();
            if verts.is_empty() || bones.is_empty() || weights.is_empty() {
                continue;
            }
            let normals = read(ArrayType::NORMAL)
                .try_to::<PackedVector3Array>()
                .unwrap_or_default();
            let uvs = read(ArrayType::TEX_UV)
                .try_to::<PackedVector2Array>()
                .unwrap_or_default();
            let colors = read(ArrayType::COLOR)
                .try_to::<PackedColorArray>()
                .unwrap_or_default();
            let index = read(ArrayType::INDEX)
                .try_to::<PackedInt32Array>()
                .unwrap_or_else(|_| {
                    PackedInt32Array::from((0..verts.len() as i32).collect::<Vec<_>>().as_slice())
                });
            if !sorter.bind_mut().add(
                number as i64,
                verts.clone(),
                normals.clone(),
                uvs.clone(),
                colors.clone(),
                bones.clone(),
                weights.clone(),
                index.clone(),
            ) {
                continue;
            }
            let sorted = sorter.bind().sorted();
            let row = vdict! {
                "verts" => &verts, "normals" => &normals, "uvs" => &uvs, "colors" => &colors,
                "surface" => number, "index" => &index, "bones" => &bones, "weights" => &weights,
                "per" => (bones.len() / verts.len()) as i64,
                "strongest" => &sorted.at(0), "by_bind" => &sorted.at(1), "samples" => &sorted.at(2)
            };
            out.push(&row.to_variant());
        }
        kept.set(key, &out);
        natives.set(key, &sorter);
        out
    }

    /// Adds source surface [param number]. False when its arrays do not fit together.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add(
        &mut self,
        number: i64,
        verts: PackedVector3Array,
        normals: PackedVector3Array,
        uvs: PackedVector2Array,
        colors: PackedColorArray,
        bones: PackedInt32Array,
        weights: PackedFloat32Array,
        index: PackedInt32Array,
    ) -> bool {
        crate::calls::hit("GSSimSkinMesh.add");
        let vecs = |a: &PackedVector3Array| a.as_slice().iter().map(|v| vec3(*v)).collect();
        let Some(skin) = SkinSurface::new(
            vecs(&verts),
            vecs(&normals),
            bones.to_vec(),
            weights.to_vec(),
            index.to_vec(),
        ) else {
            return false;
        };
        let colors = if colors.len() == verts.len() {
            colors
        } else {
            PackedColorArray::new()
        };
        self.surfaces.push(Surface {
            number,
            skin,
            uvs,
            colors,
        });
        true
    }

    /// The last added surface's `[strongest, by_bind, samples]`, as `GSSkinSurfaces.of` lists them.
    #[func]
    pub(crate) fn sorted(&self) -> VarArray {
        crate::calls::hit("GSSimSkinMesh.sorted");
        let Some(surface) = self.surfaces.last() else {
            return VarArray::new();
        };
        let skin = &surface.skin;
        let by_bind: Array<PackedInt32Array> = skin
            .by_bind
            .iter()
            .map(|b| PackedInt32Array::from(b.as_slice()))
            .collect();
        let samples: Array<PackedVector3Array> =
            skin.samples.iter().map(|s| packed(s.iter())).collect();
        varray![
            &PackedInt32Array::from(skin.strongest.as_slice()),
            &by_bind,
            &samples
        ]
    }

    /// The triangles the binds with a 1 in [param wanted] move, where [param skeleton] poses them now:
    /// their middle, then per surface that has any `[number, verts, normals, uvs, colours]`, the
    /// vertices about that middle. Empty when there are none.
    #[func]
    pub(crate) fn bake(
        &self,
        skeleton: Gd<Skeleton3D>,
        skin: Gd<Skin>,
        bind_bone: PackedInt32Array,
        wanted: PackedByteArray,
        to_world: Transform3D,
    ) -> VarArray {
        crate::calls::hit("GSSimSkinMesh.bake");
        self.taken(skeleton, skin, bind_bone, wanted, to_world, false)
    }

    /// [method bake], then one more entry `[-1, verts, normals, uvs, colours]` lidding where the
    /// cut went through the mesh, when it did.
    #[func]
    pub(crate) fn bake_capped(
        &self,
        skeleton: Gd<Skeleton3D>,
        skin: Gd<Skin>,
        bind_bone: PackedInt32Array,
        wanted: PackedByteArray,
        to_world: Transform3D,
    ) -> VarArray {
        crate::calls::hit("GSSimSkinMesh.bake_capped");
        self.taken(skeleton, skin, bind_bone, wanted, to_world, true)
    }
}

impl GSSimSkinMesh {
    fn taken(
        &self,
        skeleton: Gd<Skeleton3D>,
        skin: Gd<Skin>,
        bind_bone: PackedInt32Array,
        wanted: PackedByteArray,
        to_world: Transform3D,
        capped: bool,
    ) -> VarArray {
        let bones = bind_bone.as_slice();
        let found: Vec<bool> = bones.iter().map(|b| *b >= 0).collect();
        let wanted: Vec<bool> = wanted.as_slice().iter().map(|w| *w != 0).collect();
        let binds = Binds {
            found: &found,
            wanted: &wanted,
            to_world: from_godot(&to_world),
        };
        let mut middle = Vec3::new(0.0, 0.0, 0.0);
        let baked: Vec<(&Surface, Baked)> = self
            .surfaces
            .iter()
            .map(|surface| {
                let taken = surface.skin.bake(&binds, &mut middle, |bind| {
                    let pose = skeleton.get_bone_global_pose(bones[bind]);
                    from_godot(&(pose * skin.get_bind_pose(bind as i32)))
                });
                (surface, taken)
            })
            .filter(|(_, taken)| !taken.source.is_empty())
            .collect();
        let count: usize = baked.iter().map(|(_, taken)| taken.source.len()).sum();
        if count == 0 {
            return VarArray::new();
        }
        let middle = middle.div_scalar(count as f64);
        let mut out = varray![Vector3::new(middle.x, middle.y, middle.z)];
        for (surface, taken) in &baked {
            out.push(&part(surface, taken, middle).to_variant());
        }
        if capped {
            let bakes: Vec<_> = baked.iter().map(|(s, taken)| (&s.skin, taken)).collect();
            let (at, facing) = gs_sim_figure::skin::caps(&bakes);
            if !at.is_empty() {
                out.push(&lid(&at, &facing, middle).to_variant());
            }
        }
        out
    }
}

fn part(surface: &Surface, taken: &Baked, middle: Vec3) -> VarArray {
    let centred: Vec<Vec3> = taken.at.iter().map(|at| *at - middle).collect();
    let uvs = surface.uvs.as_slice();
    let uv = |v: &usize| uvs.get(*v).copied().unwrap_or(Vector2::ZERO);
    let uvs: PackedVector2Array = taken.source.iter().map(uv).collect();
    let colors = surface.colors.as_slice();
    let colors: PackedColorArray = if colors.is_empty() {
        PackedColorArray::new()
    } else {
        taken.source.iter().map(|v| colors[*v]).collect()
    };
    varray![
        surface.number,
        &packed(centred.iter()),
        &packed(taken.facing.iter()),
        &uvs,
        &colors
    ]
}

fn lid(at: &[Vec3], facing: &[Vec3], middle: Vec3) -> VarArray {
    let centred: Vec<Vec3> = at.iter().map(|at| *at - middle).collect();
    let mut uvs = PackedVector2Array::new();
    uvs.resize(at.len());
    varray![
        -1_i64,
        &packed(centred.iter()),
        &packed(facing.iter()),
        &uvs,
        &PackedColorArray::new()
    ]
}

fn packed<'a>(from: impl Iterator<Item = &'a Vec3>) -> PackedVector3Array {
    from.map(|v| Vector3::new(v.x, v.y, v.z)).collect()
}

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn from_godot(t: &Transform3D) -> Xform {
    Xform {
        rows: t.basis.rows.map(vec3),
        origin: vec3(t.origin),
    }
}
