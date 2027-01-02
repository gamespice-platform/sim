//! Cut the shoulders in rest space and close the resulting rims across UV seams.
use super::indices;
use godot::classes::mesh::ArrayType;
use godot::prelude::*;
use std::collections::{HashMap, HashSet};
type Edge = (usize, usize);
type Point = (i32, i32, i32);
fn point(p: Vector3) -> Point {
    (
        (p.x * 10000.).round() as i32,
        (p.y * 10000.).round() as i32,
        (p.z * 10000.).round() as i32,
    )
}
fn key<T: Ord>(a: T, b: T) -> (T, T) {
    if a < b { (a, b) } else { (b, a) }
}

fn loops(verts: &PackedVector3Array, edges: Vec<Edge>) -> Vec<Vec<usize>> {
    let mut next: HashMap<Point, Vec<Edge>> = HashMap::new();
    for &edge in &edges {
        next.entry(point(verts[edge.0])).or_default().push(edge);
    }
    let mut used = HashSet::new();
    let mut loops = Vec::new();
    for edge in edges {
        let mut current = edge;
        let mut rim = Vec::new();
        while used.insert(current) {
            rim.push(current.0);
            let Some(step) = next
                .get(&point(verts[current.1]))
                .and_then(|list| list.iter().find(|e| !used.contains(*e)))
            else {
                break;
            };
            current = *step;
        }
        if rim.len() >= 3 {
            loops.push(rim);
        }
    }
    loops
}

struct Copy {
    from: usize,
    position: Vector3,
    normal: Vector3,
}

fn append(arrays: &mut VarArray, n: usize, plan: &[Copy]) {
    for slot in 0..arrays.len() {
        if slot == ArrayType::INDEX.ord() as usize {
            continue;
        }
        let src = arrays.at(slot);
        // A missing channel converts to an empty packed array instead of failing.
        if src.is_nil() {
            continue;
        }
        macro_rules! grow {
            ($ty:ty,$value:ident,$item:ident,$column:ident,$adjust:block)=>{
                if let Ok(mut data)=src.try_to::<$ty>(){
                    let width=data.len()/n;
                    for $item in plan {
                        for $column in 0..width {
                            #[allow(unused_mut)] // Only some $adjust blocks write it.
                            let mut $value=data[$item.from*width+$column];
                            $adjust
                            data.push($value);
                        }
                    }
                    arrays.set(slot,&data.to_variant());
                    continue;
                }
            }
        }
        grow!(PackedVector3Array, value, item, _column, {
            if slot == ArrayType::VERTEX.ord() as usize {
                value = item.position;
            }
            if slot == ArrayType::NORMAL.ord() as usize {
                value = item.normal;
            }
        });
        grow!(PackedFloat32Array, value, _item, column, {
            if slot == ArrayType::TANGENT.ord() as usize {
                value = if column == 0 || column == 3 { 1.0 } else { 0.0 };
            }
        });
        grow!(PackedInt32Array, value, _item, _column, {});
        grow!(PackedVector2Array, value, _item, _column, {});
        grow!(PackedColorArray, value, _item, _column, {});
    }
}

pub(super) fn cut(mut arrays: VarArray, cut: Vector2) -> VarArray {
    let index = indices(&arrays);
    let verts = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .to::<PackedVector3Array>();
    let n = verts.len();
    let Ok(rest) = arrays
        .at(ArrayType::CUSTOM0.ord() as usize)
        .try_to::<PackedFloat32Array>()
    else {
        return arrays;
    };
    if index.len() < 3 || n == 0 || rest.len() < n * 4 {
        return arrays;
    }
    let inside: Vec<_> = rest
        .as_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3] < 1.5 && p[0].abs() < cut.x && p[1] > cut.y)
        .collect();
    let mut kept = PackedInt32Array::new();
    let mut counts = HashMap::new();
    let mut edges = Vec::new();
    let mut removed = HashSet::new();
    let mut sum = Vector3::ZERO;
    let mut count = 0;
    for tri in index.as_slice().as_chunks::<3>().0 {
        let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let pairs = [(a, b), (b, c), (c, a)];
        if inside[a] || inside[b] || inside[c] {
            for (x, y) in pairs {
                removed.insert(key(point(verts[x]), point(verts[y])));
            }
            for v in [a, b, c] {
                if inside[v] {
                    sum += verts[v];
                    count += 1;
                }
            }
        } else {
            for &i in tri {
                kept.push(i);
            }
            for (x, y) in pairs {
                *counts.entry(key(x, y)).or_insert(0) += 1;
                edges.push((x, y));
            }
        }
    }
    if count == 0 {
        return arrays;
    }
    let toward = sum / (count as f32);
    edges.retain(|&(x, y)| {
        counts[&key(x, y)] == 1 && removed.contains(&key(point(verts[x]), point(verts[y])))
    });
    let mut plan = Vec::new();
    for rim in loops(&verts, edges) {
        let mut center = Vector3::ZERO;
        for &v in &rim {
            center += verts[v];
        }
        center /= rim.len() as f32;
        let face = toward - center;
        if face.length_squared() < 1e-12 {
            continue;
        }
        let normal = face.normalized();
        let base = (n + plan.len()) as i32;
        let hub = base + rim.len() as i32;
        for (i, &v) in rim.iter().enumerate() {
            plan.push(Copy {
                from: v,
                position: verts[v],
                normal,
            });
            let j = (i + 1) % rim.len();
            let mut a = base + i as i32;
            let mut b = base + j as i32;
            if (verts[v] - center)
                .cross(verts[rim[j]] - center)
                .dot(normal)
                < 0.0
            {
                std::mem::swap(&mut a, &mut b);
            }
            for k in [hub, a, b] {
                kept.push(k);
            }
        }
        plan.push(Copy {
            from: rim[0],
            position: center,
            normal,
        });
    }
    append(&mut arrays, n, &plan);
    arrays.set(ArrayType::INDEX.ord() as usize, &kept.to_variant());
    arrays
}
