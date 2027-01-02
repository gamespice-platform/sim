//! Weld the palm to the finger roots and add a forearm-aligned cuff once per glove mesh.
use super::GSSimFcArms;
use godot::classes::{
    ArrayMesh, MeshInstance3D, Skeleton3D, Skin,
    mesh::{ArrayFormat, ArrayType, PrimitiveType},
};
use godot::prelude::*;
type Hand = Gd<MeshInstance3D>;
type Bones = Gd<Skeleton3D>;

fn smooth(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn repair(arrays: &mut VarArray, sk: &Bones) {
    let verts = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .to::<PackedVector3Array>();
    let mut bones = arrays
        .at(ArrayType::BONES.ord() as usize)
        .to::<PackedInt32Array>();
    let mut weights = arrays
        .at(ArrayType::WEIGHTS.ord() as usize)
        .to::<PackedFloat32Array>();
    let indices = arrays
        .at(ArrayType::INDEX.ord() as usize)
        .to::<PackedInt32Array>();
    if weights.len() != verts.len() * 4 || bones.len() != weights.len() {
        return;
    }
    let mut fingers = vec![None; sk.get_bone_count() as usize];
    let mut joints = [[0; 3]; 5];
    for (f, name) in ["thumb", "index", "middle", "ring", "pinky"]
        .iter()
        .enumerate()
    {
        for (j, joint) in joints[f].iter_mut().enumerate() {
            let bone = sk.find_bone(&format!("{name}{}", j + 1));
            if bone < 0 {
                return;
            }
            fingers[bone as usize] = Some(f);
            *joint = bone;
        }
    }
    let mut dominant = vec![None; verts.len()];
    let mut shares = vec![[0.0f32; 5]; verts.len()];
    let mut eased = Vec::new();
    for (v, point) in verts.as_slice().iter().enumerate() {
        let mut past = false;
        let mut best = 0.;
        for slot in v * 4..v * 4 + 4 {
            let Some(f) = fingers.get(bones[slot] as usize).copied().flatten() else {
                continue;
            };
            if weights[slot] <= 0.0 {
                continue;
            }
            past |= bones[slot] != joints[f][0];
            if weights[slot] > best {
                best = weights[slot];
                dominant[v] = Some(f);
            }
            shares[v][f] += weights[slot];
        }
        if !past && point.y >= 0.02 {
            eased.push(v);
        }
    }
    let mut kept = PackedInt32Array::new();
    let mut near = vec![Vec::new(); verts.len()];
    for tri in indices.as_slice().as_chunks::<3>().0 {
        let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        if a >= verts.len() || b >= verts.len() || c >= verts.len() {
            return;
        }
        if verts[a].y.min(verts[b].y).min(verts[c].y) > 0.107 {
            let mut used = [a, b, c].into_iter().filter_map(|v| dominant[v]);
            if let Some(first) = used.next()
                && used.any(|f| f != first)
            {
                continue;
            }
        }
        for &i in tri {
            kept.push(i);
        }
        near[a].push(b);
        near[b].push(c);
        near[c].push(a);
    }
    let mut next = vec![[0.0f32; 5]; eased.len()];
    for _ in 0..8 {
        for (i, &v) in eased.iter().enumerate() {
            next[i] = shares[v];
            if near[v].is_empty() {
                continue;
            }
            for f in 0..5 {
                let sum = near[v].iter().map(|&n| shares[n][f]).sum::<f32>();
                next[i][f] = 0.5 * (shares[v][f] + sum / near[v].len() as f32);
            }
        }
        for (i, &v) in eased.iter().enumerate() {
            shares[v] = next[i];
        }
    }
    for v in eased {
        let mut share = shares[v];
        let palm = (1.0 - share.iter().sum::<f32>()).max(0.0);
        let mut total = palm;
        let first = v * 4;
        bones[first] = 0;
        weights[first] = palm;
        for slot in first + 1..first + 4 {
            let mut best = 0;
            for f in 1..5 {
                if share[f] > share[best] {
                    best = f;
                }
            }
            bones[slot] = joints[best][0];
            weights[slot] = share[best];
            total += share[best];
            share[best] = 0.0;
        }
        if total > 0.0 {
            for slot in first..first + 4 {
                weights[slot] /= total;
            }
        }
    }
    for (f, [root, second, last]) in joints.into_iter().enumerate() {
        let mid = sk.get_bone_global_rest(second).affine_inverse();
        let tip = sk.get_bone_global_rest(last).affine_inverse();
        for (v, &point) in verts.as_slice().iter().enumerate() {
            if dominant[v] != Some(f) {
                continue;
            }
            let past = (mid * point).y;
            if past <= -0.007 {
                continue;
            }
            let two = smooth(-0.007, 0.007, past);
            let three = smooth(-0.0055, 0.0055, (tip * point).y);
            let slot = v * 4;
            bones.as_mut_slice()[slot..slot + 4].copy_from_slice(&[root, second, last, 0]);
            weights.as_mut_slice()[slot..slot + 4].copy_from_slice(&[
                1. - two,
                (two - three).max(0.),
                two.min(three),
                0.,
            ]);
        }
    }
    arrays.set(ArrayType::BONES.ord() as usize, &bones.to_variant());
    arrays.set(ArrayType::WEIGHTS.ord() as usize, &weights.to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &kept.to_variant());
}

fn weighted(mut arrays: VarArray, sk: &Bones, cuff: i32) -> Option<Gd<ArrayMesh>> {
    repair(&mut arrays, sk);
    let verts = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .to::<PackedVector3Array>();
    let mut bones = arrays
        .at(ArrayType::BONES.ord() as usize)
        .to::<PackedInt32Array>();
    let mut weights = arrays
        .at(ArrayType::WEIGHTS.ord() as usize)
        .to::<PackedFloat32Array>();
    if weights.len() != verts.len() * 4 || bones.len() != weights.len() {
        return None;
    }
    for (v, point) in verts.as_slice().iter().enumerate() {
        let share = smooth(0.018, -0.03, point.y);
        if share <= 0.0 {
            continue;
        }
        let mut palm = None;
        let mut free = None;
        for slot in v * 4..v * 4 + 4 {
            if weights[slot] <= 0.0 {
                free = Some(slot);
            } else if bones[slot] == 0 {
                palm = Some(slot);
            }
        }
        if let (Some(palm), Some(free)) = (palm, free) {
            bones[free] = cuff;
            weights[free] = weights[palm] * share;
            weights[palm] *= 1.0 - share;
        }
    }
    arrays.set(ArrayType::BONES.ord() as usize, &bones.to_variant());
    arrays.set(ArrayType::WEIGHTS.ord() as usize, &weights.to_variant());
    let mut out = ArrayMesh::new_gd();
    // GSViewArmsMaterial.REST_FORMAT stores the rest coordinates in float RGBA.
    let format = ArrayFormat::from_ord(7u64 << ArrayFormat::CUSTOM0_SHIFT.ord());
    out.add_surface_from_arrays_ex(PrimitiveType::TRIANGLES, &arrays)
        .flags(format)
        .done();
    Some(out)
}

pub(super) fn fit(script: &Gd<Object>, mesh: &Hand, sk: &mut Bones) -> Option<i32> {
    let mut drawn = mesh.clone();
    let source = drawn.get_mesh()?;
    let mut skin = drawn
        .get_skin()?
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<Skin>()
        .ok()?;
    if source.get_surface_count() != 1 {
        return None;
    }
    let index = sk.get_bone_count();
    let mut cache = script.get("_meshes").to::<VarDictionary>();
    let weighted = if let Some(found) = cache.get(&source) {
        found.to::<Gd<ArrayMesh>>()
    } else {
        let made = weighted(source.surface_get_arrays(0), sk, index)?;
        cache.set(&source, &made);
        made
    };
    let girth = script.get("girth").to::<f32>();
    sk.add_bone("Cuff");
    sk.set_bone_parent(index, 0);
    sk.set_bone_pose_scale(index, Vector3::new(girth, script.get("length").to(), girth));
    skin.call(
        "add_named_bind",
        vslice![StringName::from("Cuff"), Transform3D::IDENTITY],
    );
    drawn.set_skin(&skin);
    drawn.set_mesh(&weighted);
    Some(index)
}

#[godot_api(secondary)]
impl GSSimFcArms {
    #[func]
    fn fit_cuff(script: Gd<Object>, mesh: Hand, mut bones: Bones) -> i64 {
        i64::from(fit(&script, &mesh, &mut bones).unwrap_or(-1))
    }
    #[func]
    fn repair_skin(mut arrays: VarArray, sk: Bones) {
        repair(&mut arrays, &sk);
    }
}
