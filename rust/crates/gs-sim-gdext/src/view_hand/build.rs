//! Hand skeleton and shared geometry. Only the finger pose varies between rigs.
use super::GSSimViewHand;
use godot::classes::{
    ArrayMesh, MeshInstance3D, Node3D, Script, Skeleton3D, Skin,
    mesh::{ArrayFormat, ArrayType, PrimitiveType},
};
use godot::prelude::*;
mod glove;
mod primitive;
const BASE: &str = "res://addons/gs_player_char/nodes/gs_view_hand.gd";
const NAMES: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];
const KNUCKLES: [Vector3; 5] = [
    Vector3::new(0.031, 0.022, 0.007),
    Vector3::new(0.0425, 0.088, 0.0),
    Vector3::new(0.0138, 0.092, 0.0),
    Vector3::new(-0.016, 0.088, 0.0),
    Vector3::new(-0.0425, 0.079, 0.0),
];
const LENGTHS: [[f32; 3]; 5] = [
    [0.042, 0.032, 0.026],
    [0.042, 0.025, 0.021],
    [0.046, 0.029, 0.022],
    [0.043, 0.027, 0.021],
    [0.034, 0.021, 0.019],
];
const RADII: [[f32; 2]; 5] = [
    [0.015, 0.0105],
    [0.0119, 0.0095],
    [0.0123, 0.0098],
    [0.0117, 0.0094],
    [0.0105, 0.0084],
];
const OFFSET: Vector3 = Vector3::new(0.0, -0.003, -0.013);
const SIZE: Vector3 = Vector3::new(0.0105, 0.009, 0.007);
const CUFF: f32 = -0.04;

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn mirrored(t: Transform3D) -> Transform3D {
    let flip = Basis::from_scale(Vector3::new(-1., 1., 1.));
    Transform3D::new(flip * t.basis * flip, flip * t.origin)
}
fn rest(f: usize, j: usize, right: bool) -> Transform3D {
    if j > 0 {
        return Transform3D::new(Basis::IDENTITY, Vector3::UP * LENGTHS[f][j - 1]);
    }
    let basis = if f == 0 {
        let y = Vector3::new(0.62, 0.72, 0.3).normalized();
        let bend = Vector3::new(-0.55, 0.15, 0.82);
        let z = (bend - y * bend.dot(y)).normalized();
        Basis::from_cols(y.cross(z), y, z)
    } else {
        Basis::from_axis_angle(Vector3::BACK, [0f32, 4., 0., -4., -9.][f].to_radians())
    };
    let t = Transform3D::new(basis, KNUCKLES[f]);
    if right { t } else { mirrored(t) }
}

#[derive(Clone, Copy)]
struct Segment {
    frame: Transform3D,
    length: f32,
    start: f32,
    r0: f32,
    r1: f32,
}
fn segments(sk: &Gd<Skeleton3D>) -> Vec<Segment> {
    let mut out = Vec::with_capacity(15);
    for f in 0..5 {
        let total = LENGTHS[f].iter().sum::<f32>();
        let [base, tip] = RADII[f];
        let mut start = 0.;
        for length in LENGTHS[f] {
            let frame = sk.get_bone_global_rest(out.len() as i32 + 1);
            let r0 = base + (tip - base) * start / total;
            let r1 = base + (tip - base) * (start + length) / total;
            out.push(Segment {
                frame,
                length,
                start,
                r0,
                r1,
            });
            start += length;
        }
    }
    out
}

#[derive(Default)]
struct Surface {
    verts: PackedVector3Array,
    normals: PackedVector3Array,
    bones: PackedInt32Array,
    weights: PackedFloat32Array,
    indices: PackedInt32Array,
    color: PackedColorArray,
    rest: PackedFloat32Array,
}
impl Surface {
    fn vertex(
        &mut self,
        p: Vector3,
        normal: Vector3,
        skin: [(i32, f32); 4],
        color: Color,
        region: f32,
    ) -> i32 {
        let id = self.verts.len() as i32;
        self.verts.push(p);
        self.normals.push(normal.normalized_or_zero());
        self.color.push(color);
        for (bone, weight) in skin {
            self.bones.push(bone);
            self.weights.push(weight);
        }
        for v in [p.x, p.y, p.z, 2. + region] {
            self.rest.push(v);
        }
        id
    }
    fn mesh(self, uv: Vector2) -> Gd<ArrayMesh> {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        let mut atlas = PackedVector2Array::new();
        atlas.resize(self.verts.len());
        atlas.fill(uv);
        for (kind, data) in [
            (ArrayType::VERTEX, self.verts.to_variant()),
            (ArrayType::NORMAL, self.normals.to_variant()),
            (ArrayType::BONES, self.bones.to_variant()),
            (ArrayType::WEIGHTS, self.weights.to_variant()),
            (ArrayType::INDEX, self.indices.to_variant()),
            (ArrayType::COLOR, self.color.to_variant()),
            (ArrayType::TEX_UV, atlas.to_variant()),
            (ArrayType::CUSTOM0, self.rest.to_variant()),
        ] {
            arrays.set(kind.ord() as usize, &data);
        }
        let mut mesh = ArrayMesh::new_gd();
        mesh.add_surface_from_arrays_ex(PrimitiveType::TRIANGLES, &arrays)
            .flags(ArrayFormat::from_ord(
                7u64 << ArrayFormat::CUSTOM0_SHIFT.ord(),
            ))
            .done();
        mesh
    }
}

fn geometry(hand: &Gd<Node3D>, sk: &Gd<Skeleton3D>, right: bool) -> Gd<ArrayMesh> {
    let uv = hand.get("skin_uv").to::<Vector2>();
    let modelled = hand.get("modelled").booleanize();
    let key = varray![right, uv, modelled];
    let mut cache = try_load::<Script>(BASE)
        .ok()
        .and_then(|s| s.get("_mesh_cache").try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if let Some(value) = cache.get(&key)
        && let Ok(mesh) = value.try_to::<Gd<ArrayMesh>>()
    {
        return mesh;
    }
    let segments = segments(sk);
    let data = if modelled {
        glove::model(&segments, right)
    } else {
        None
    };
    let mesh = data
        .unwrap_or_else(|| primitive::build(&segments, right))
        .mesh(uv);
    cache.set(&key, &mesh);
    mesh
}

pub(crate) fn build(hand: &mut Gd<Node3D>) {
    for mut child in hand.get_children().iter_shared() {
        hand.remove_child(&child);
        child.queue_free();
    }
    let right = hand.get("right").booleanize();
    let mut sk = Skeleton3D::new_alloc();
    sk.set_name("Skeleton");
    hand.add_child(&sk);
    sk.add_bone("Wrist");
    let mut joints = VarArray::new();
    let mut flat = PackedInt32Array::new();
    for (f, name) in NAMES.iter().enumerate() {
        let mut chain = Array::<i32>::new();
        let mut parent = 0;
        for j in 0..3 {
            let id = sk.get_bone_count();
            sk.add_bone(&format!("{name}{}", j + 1));
            sk.set_bone_parent(id, parent);
            sk.set_bone_rest(id, rest(f, j, right));
            chain.push(id);
            flat.push(id);
            parent = id;
        }
        joints.push(&chain.to_variant());
    }
    sk.call("reset_bone_poses", &[]);
    hand.set("_skeleton", &sk.to_variant());
    hand.set("_joints", &joints.to_variant());
    let mut native = GSSimViewHand::new_gd();
    native.bind_mut().bind(sk.clone(), flat);
    hand.set("_native", &native.to_variant());
    let mut mesh = MeshInstance3D::new_alloc();
    mesh.set_name("Mesh");
    sk.add_child(&mesh);
    mesh.set_mesh(&geometry(hand, &sk, right));
    let mut skin = Skin::new_gd();
    for i in 0..sk.get_bone_count() {
        skin.call(
            "add_named_bind",
            &vslice![
                sk.get_bone_name(i),
                sk.get_bone_global_rest(i).affine_inverse()
            ],
        );
    }
    mesh.set_skin(&skin);
    mesh.set_skeleton_path(&NodePath::from(".."));
    mesh.set("material_override", &hand.get("material"));
    hand.set("_mesh", &mesh.to_variant());
}

#[godot_api(secondary)]
impl GSSimViewHand {
    #[func]
    fn build_hand(mut hand: Gd<Node3D>) {
        build(&mut hand);
    }
}
