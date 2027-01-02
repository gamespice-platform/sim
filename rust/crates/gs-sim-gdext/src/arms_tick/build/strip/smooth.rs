//! Split each triangle at curved edge midpoints, welding normals across UV seams.
use super::indices;
use godot::classes::mesh::ArrayType;
use godot::prelude::*;
use std::collections::HashMap;
type Edge = (usize, usize);

fn welded(
    verts: &PackedVector3Array,
    index: &PackedInt32Array,
    given: &PackedVector3Array,
) -> PackedVector3Array {
    let mut slots = HashMap::new();
    let mut sums = Vec::new();
    let mut keys = Vec::with_capacity(verts.len());
    for &p in verts.as_slice() {
        let key = (
            (p.x * 10000.).round() as i32,
            (p.y * 10000.).round() as i32,
            (p.z * 10000.).round() as i32,
        );
        keys.push(*slots.entry(key).or_insert_with(|| {
            sums.push(Vector3::ZERO);
            sums.len() - 1
        }));
    }
    for tri in index.as_slice().as_chunks::<3>().0 {
        let p = verts[tri[0] as usize];
        let face = (verts[tri[1] as usize] - p).cross(verts[tri[2] as usize] - p);
        for &v in tri {
            sums[keys[v as usize]] += face;
        }
    }
    let mut out = PackedVector3Array::new();
    for (v, &key) in keys.iter().enumerate() {
        let sum = sums[key];
        let normal = given.as_slice().get(v).copied().unwrap_or(Vector3::UP);
        let mut value = if sum.length_squared() > 1e-20 {
            sum.normalized()
        } else {
            normal
        };
        if value.dot(normal) < 0.0 {
            value = -value;
        }
        out.push(value);
    }
    out
}

fn weights(arrays: &mut VarArray, n: usize, edges: &[Edge]) {
    let Ok(mut bones) = arrays
        .at(ArrayType::BONES.ord() as usize)
        .try_to::<PackedInt32Array>()
    else {
        return;
    };
    let Ok(mut weights) = arrays
        .at(ArrayType::WEIGHTS.ord() as usize)
        .try_to::<PackedFloat32Array>()
    else {
        return;
    };
    let per = bones.len() / n;
    if per == 0 || weights.len() != bones.len() {
        return;
    }
    let mut merged: Vec<(i32, f32)> = Vec::with_capacity(per * 2);
    for &(a, b) in edges {
        merged.clear();
        for v in [a, b] {
            for i in v * per..(v + 1) * per {
                let weight = weights[i] * 0.5;
                if weight <= 0.0 {
                    continue;
                }
                if let Some(entry) = merged.iter_mut().find(|entry| entry.0 == bones[i]) {
                    entry.1 += weight;
                } else {
                    merged.push((bones[i], weight));
                }
            }
        }
        // Give ties to the lower bind, independent of the mirrored edge's order.
        merged.sort_by(|a, b| {
            if (a.1 - b.1).abs() <= 1e-5 {
                a.0.cmp(&b.0)
            } else {
                b.1.total_cmp(&a.1)
            }
        });
        let total = merged.iter().take(per).map(|p| p.1).sum::<f32>();
        for k in 0..per {
            let (bone, weight) = merged.get(k).copied().unwrap_or_default();
            bones.push(bone);
            weights.push(if total > 0.0 { weight / total } else { 0.0 });
        }
    }
    arrays.set(ArrayType::BONES.ord() as usize, &bones.to_variant());
    arrays.set(ArrayType::WEIGHTS.ord() as usize, &weights.to_variant());
}

fn split(arrays: &mut VarArray) {
    let mut verts = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .to::<PackedVector3Array>();
    let index = indices(arrays);
    let n = verts.len();
    if n == 0 || index.len() < 3 {
        return;
    }
    let given = arrays
        .at(ArrayType::NORMAL.ord() as usize)
        .try_to()
        .unwrap_or_default();
    let mut normals = welded(&verts, &index, &given);
    let mut edges = Vec::new();
    let mut mids = HashMap::new();
    let mut next = PackedInt32Array::new();
    for tri in index.as_slice().as_chunks::<3>().0 {
        let [a, b, c] = [tri[0], tri[1], tri[2]];
        let [ab, bc, ca] = [(a, b), (b, c), (c, a)].map(|(x, y)| {
            let key = (x.min(y) as usize, x.max(y) as usize);
            *mids.entry(key).or_insert_with(|| {
                edges.push(key);
                (n + edges.len() - 1) as i32
            })
        });
        for i in [a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca] {
            next.push(i);
        }
    }
    for &(a, b) in &edges {
        let (pa, pb, na, nb) = (verts[a], verts[b], normals[a], normals[b]);
        let c1 = pa * 2. + pb - na * (pb - pa).dot(na);
        let c2 = pb * 2. + pa - nb * (pa - pb).dot(nb);
        verts.push((pa + c1 + c2 + pb) * 0.125);
        let nm = na + nb;
        normals.push(if nm.length_squared() > 1e-12 {
            nm.normalized()
        } else {
            na
        });
    }
    arrays.set(ArrayType::VERTEX.ord() as usize, &verts.to_variant());
    arrays.set(ArrayType::NORMAL.ord() as usize, &normals.to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &next.to_variant());
    weights(arrays, n, &edges);
    for kind in [
        ArrayType::TEX_UV,
        ArrayType::TEX_UV2,
        ArrayType::COLOR,
        ArrayType::TANGENT,
        ArrayType::CUSTOM0,
    ] {
        let slot = kind.ord() as usize;
        let src = arrays.at(slot);
        // A missing channel converts to an empty packed array instead of failing.
        if src.is_nil() {
            continue;
        }
        if let Ok(mut uv) = src.try_to::<PackedVector2Array>() {
            for &(a, b) in &edges {
                uv.push((uv[a] + uv[b]) * 0.5);
            }
            arrays.set(slot, &uv.to_variant());
        } else if let Ok(mut color) = src.try_to::<PackedColorArray>() {
            for &(a, b) in &edges {
                color.push(color[a].lerp(color[b], 0.5));
            }
            arrays.set(slot, &color.to_variant());
        } else if let Ok(mut data) = src.try_to::<PackedFloat32Array>() {
            for &(a, b) in &edges {
                for k in 0..4 {
                    data.push((data[a * 4 + k] + data[b * 4 + k]) * 0.5);
                }
            }
            arrays.set(slot, &data.to_variant());
        }
    }
}

pub(super) fn subdivide(mut arrays: VarArray, levels: i64) -> VarArray {
    for _ in 0..levels {
        split(&mut arrays);
    }
    arrays
}
