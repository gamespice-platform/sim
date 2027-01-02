//! Mirror the firing forearm, including its skin influences and tangent handedness.
use super::{Skel, SkinRef, at, bind, indices};
use godot::classes::mesh::ArrayType;
use godot::prelude::*;
use std::collections::HashMap;

fn side(sk: &Skel, mut bone: i32) -> u8 {
    while bone >= 0 {
        match sk.get_bone_name(bone).to_string().as_str() {
            "LowerArm.L" => return 1,
            "LowerArm.R" => return 2,
            _ => bone = sk.get_bone_parent(bone),
        }
    }
    0
}

pub(super) fn mirror(arrays: &mut VarArray, sk: &Skel, skin: &SkinRef) {
    let (Some(left), Some(right)) = (at(sk, skin, "LowerArm.L"), at(sk, skin, "LowerArm.R")) else {
        return;
    };
    if (left.y - right.y).abs() > 0.01 || (left.z - right.z).abs() > 0.01 {
        return;
    }
    let center = left.x + right.x;
    let n = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .to::<PackedVector3Array>()
        .len();
    let Ok(bones) = arrays
        .at(ArrayType::BONES.ord() as usize)
        .try_to::<PackedInt32Array>()
    else {
        return;
    };
    let Ok(weights) = arrays
        .at(ArrayType::WEIGHTS.ord() as usize)
        .try_to::<PackedFloat32Array>()
    else {
        return;
    };
    let per = bones.len() / n.max(1);
    if per == 0 || weights.len() < n * per {
        return;
    }
    let mut by_name = HashMap::new();
    let mut sides = Vec::new();
    for i in 0..skin.get_bind_count() {
        let bone = bind(sk, skin, i);
        sides.push(side(sk, bone));
        if bone >= 0 {
            by_name.insert(sk.get_bone_name(bone).to_string(), i);
        }
    }
    let mut other = vec![None; sides.len()];
    for (name, &i) in &by_name {
        let target = format!("{}.L", name.strip_suffix(".R").unwrap_or(name));
        other[i as usize] = by_name.get(&target).copied();
    }
    let mut vertex_side = Vec::with_capacity(n);
    for v in 0..n {
        let start = v * per;
        let mut best = start;
        for i in start + 1..start + per {
            if weights[i] > weights[best] {
                best = i;
            }
        }
        vertex_side.push(sides.get(bones[best] as usize).copied().unwrap_or_default());
    }
    let mut copied = HashMap::new();
    let mut added = Vec::new();
    let mut kept = PackedInt32Array::new();
    for tri in indices(arrays).as_slice().as_chunks::<3>().0 {
        if tri.iter().all(|&v| vertex_side[v as usize] == 1) {
            continue;
        }
        for &v in tri {
            kept.push(v);
        }
        if tri.iter().all(|&v| vertex_side[v as usize] == 2) {
            for v in [tri[0], tri[2], tri[1]] {
                let id = copied.entry(v).or_insert_with(|| {
                    let id = (n + added.len()) as i32;
                    added.push(v as usize);
                    id
                });
                kept.push(*id);
            }
        }
    }
    for slot in 0..arrays.len() {
        if slot == ArrayType::INDEX.ord() as usize {
            continue;
        }
        let src = arrays.at(slot);
        // A missing channel converts to an empty packed array instead of failing.
        if src.is_nil() {
            continue;
        }
        macro_rules! copy {
            ($ty:ty,$value:ident,$column:ident,$adjust:block)=>{
                if let Ok(mut data)=src.try_to::<$ty>(){
                    let width=data.len()/n;
                    for &v in &added {
                        for $column in 0..width {
                            #[allow(unused_mut)] // Only some $adjust blocks write it.
                            let mut $value=data[v*width+$column];
                            $adjust
                            data.push($value);
                        }
                    }
                    arrays.set(slot,&data.to_variant());
                    continue;
                }
            }
        }
        copy!(PackedVector3Array, value, _column, {
            if slot == ArrayType::VERTEX.ord() as usize {
                value.x = center - value.x;
            }
            if slot == ArrayType::NORMAL.ord() as usize {
                value.x = -value.x;
            }
        });
        copy!(PackedFloat32Array, value, column, {
            if slot == ArrayType::TANGENT.ord() as usize && (column == 0 || column == 3) {
                value = -value;
            }
        });
        copy!(PackedInt32Array, value, _column, {
            if slot == ArrayType::BONES.ord() as usize {
                value = other
                    .get(value as usize)
                    .copied()
                    .flatten()
                    .unwrap_or(value);
            }
        });
        copy!(PackedVector2Array, value, _column, {});
        copy!(PackedColorArray, value, _column, {});
    }
    arrays.set(ArrayType::INDEX.ord() as usize, &kept.to_variant());
}
