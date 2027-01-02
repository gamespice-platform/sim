//! Skin the right-hand model against its finger capsules before reflecting a left hand.
use super::{BASE, CUFF, KNUCKLES, OFFSET, SIZE, Segment, Surface, mirrored, smooth};
use godot::classes::{MeshInstance3D, PackedScene, Script, mesh::ArrayType};
use godot::prelude::*;

fn read() -> Option<VarArray> {
    let model = try_load::<PackedScene>("res://addons/gs_player_char/people/view_glove.glb")
        .ok()?
        .instantiate()?;
    let source = model
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .get(0)
        .and_then(|node| node.try_cast::<MeshInstance3D>().ok())
        .and_then(|node| {
            let mesh = node.get_mesh()?;
            if mesh.get_surface_count() == 0 {
                return None;
            }
            let arrays = mesh.surface_get_arrays(0);
            let mut verts = arrays
                .at(ArrayType::VERTEX.ord() as usize)
                .try_to::<PackedVector3Array>()
                .ok()?;
            let mut normals = arrays
                .at(ArrayType::NORMAL.ord() as usize)
                .try_to::<PackedVector3Array>()
                .ok()?;
            let indices = arrays
                .at(ArrayType::INDEX.ord() as usize)
                .try_to::<PackedInt32Array>()
                .ok()?;
            if normals.len() != verts.len() {
                return None;
            }
            let t = node.get_transform();
            for p in verts.as_mut_slice() {
                *p = t * *p;
            }
            for n in normals.as_mut_slice() {
                *n = (t.basis * *n).normalized_or_zero();
            }
            Some(varray![&verts, &normals, &indices])
        });
    model.free();
    source
}

fn source() -> Option<VarArray> {
    let script = try_load::<Script>(BASE).ok()?;
    let mut cache = script.get("_mesh_cache").to::<VarDictionary>();
    let key = StringName::from("glove");
    if let Some(hit) = cache.get(&key) {
        return hit.try_to().ok();
    }
    let loaded = read();
    cache.set(
        &key,
        &loaded
            .as_ref()
            .map_or_else(Variant::nil, |l| l.to_variant()),
    );
    loaded
}

struct Nearest {
    segment: usize,
    along: f32,
    distance: f32,
    second: f32,
}
fn nearest(segments: &[Segment], p: Vector3) -> Nearest {
    let mut best = Nearest {
        segment: 0,
        along: 0.,
        distance: f32::INFINITY,
        second: f32::INFINITY,
    };
    let mut fingers = [f32::INFINITY; 5];
    for (i, s) in segments.iter().enumerate() {
        let axis = s.frame.basis.col_b();
        let u = (p - s.frame.origin).dot(axis);
        let t = u.clamp(0., s.length);
        let radius = s.r0 + (s.r1 - s.r0) * t / s.length;
        let dist = p.distance_to(s.frame.origin + axis * t) - radius;
        fingers[i / 3] = fingers[i / 3].min(dist);
        if dist < best.distance {
            best.segment = i;
            best.along = u;
            best.distance = dist;
        }
    }
    for (i, dist) in fingers.into_iter().enumerate() {
        if i != best.segment / 3 {
            best.second = best.second.min(dist);
        }
    }
    best
}

fn skin(chain: &[Segment], f: usize, along: f32) -> [(i32, f32); 4] {
    let mut steps = [0.; 3];
    for j in 0..3 {
        let at = chain[j].start;
        let h = if j > 0 {
            0.0035
        } else if f == 0 {
            0.01
        } else {
            0.006
        };
        steps[j] = smooth(at - h, at + h, along);
    }
    let base = (f * 3) as i32;
    let mut slots = [
        (0, 1. - steps[0]),
        (base + 1, steps[0] - steps[1]),
        (base + 2, steps[1] - steps[2]),
        (base + 3, steps[2]),
    ];
    slots.sort_by(|x, y| y.1.total_cmp(&x.1));
    slots
}

fn marks(chain: &[Segment], p: Vector3, n: Vector3, near: &Nearest, thumb: bool) -> (Color, f32) {
    let f = near.segment / 3;
    let j = near.segment % 3;
    let mut region = if thumb { 1. } else { 0. };
    let mut knuckle = 0f32;
    let mut cuff = 0.;
    let mut open = 1.;
    let mut local = n;
    if near.distance < 0.0045 {
        let s = &chain[j];
        local = s.frame.basis.transposed() * n;
        let along = s.start + near.along;
        let t = (near.along / s.length).clamp(0., 1.);
        let back = (-local.z * 2.5 - 1.2).clamp(0., 1.);
        for joint in &chain[1..] {
            let crease = (along - joint.start).abs();
            open *= 1.
                - 0.55
                    * smooth(0.004, 0., crease)
                    * (0.6 + 0.4 * (local.z * 0.5 + 0.5).clamp(0., 1.));
        }
        if f > 0 && local.x.abs() > 0.5 {
            open *= 1. - 0.5 * smooth(0.55, 0.95, local.x.abs());
        }
        if j == 0 && f > 0 {
            knuckle = back * (1. - smooth(0.1, 0.6, t));
        }
        if j > 0 || f == 0 {
            region += 0.4 * back * smooth(0.12, 0.3, t) * smooth(0.88, 0.7, t);
        }
    } else {
        cuff = 1. - smooth(CUFF - 0.001, CUFF + 0.001, p.y);
        open = 1. - 0.3 * smooth(0.065, 0.097, p.y) * smooth(-0.2, 0.4, n.z);
        for root in &KNUCKLES[1..] {
            let reach = (p - *root - OFFSET) / (SIZE * 1.4);
            knuckle =
                knuckle.max((1. - smooth(0.7, 1.3, reach.length())) * (-n.z * 2.).clamp(0., 1.));
        }
    }
    open *= 0.45 + 0.55 * smooth(0., 0.005, near.second);
    (
        Color::from_rgba(open, smooth(-0.2, 0.3, local.z), cuff, knuckle),
        region,
    )
}

pub(super) fn model(segments: &[Segment], right: bool) -> Option<Surface> {
    let source = source()?;
    let verts = source.at(0).to::<PackedVector3Array>();
    let normals = source.at(1).to::<PackedVector3Array>();
    let mut indices = source.at(2).to::<PackedInt32Array>();
    let mut frames = segments.to_vec();
    if !right {
        for segment in &mut frames {
            segment.frame = mirrored(segment.frame);
        }
        for tri in indices.as_mut_slice().as_chunks_mut::<3>().0 {
            tri.swap(1, 2);
        }
    }
    let mut surface = Surface {
        indices,
        ..Default::default()
    };
    for (mut p, mut n) in verts
        .as_slice()
        .iter()
        .copied()
        .zip(normals.as_slice().iter().copied())
    {
        let near = nearest(&frames, p);
        let f = near.segment / 3;
        let chain = &frames[f * 3..f * 3 + 3];
        let weights = if near.distance < 0.0045 {
            skin(chain, f, frames[near.segment].start + near.along)
        } else {
            [(0, 1.), (0, 0.), (0, 0.), (0, 0.)]
        };
        let thumb = f == 0 && weights[0].1 >= 0.5 && weights[0].0 != 0;
        let (color, region) = marks(chain, p, n, &near, thumb);
        if !right {
            p.x = -p.x;
            n.x = -n.x;
        }
        surface.vertex(p, n, weights, color, region);
    }
    Some(surface)
}
