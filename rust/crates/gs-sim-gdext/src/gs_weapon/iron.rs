//! A hooded front post and rear notch, with the source gun's paint and UVs.
use super::rig_hooks::GSSimRigHooks;
use godot::classes::{
    ArrayMesh, Material, MeshInstance3D,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
type Model = Gd<Node3D>;
#[derive(Default)]
struct Part {
    vertices: PackedVector3Array,
    normals: PackedVector3Array,
    uv: PackedVector2Array,
    paint: Vector2,
    material: Option<Gd<Material>>,
}
impl Part {
    fn new(row: &VarDictionary) -> Self {
        Self {
            paint: row.at("uv").to(),
            material: row.get("material").and_then(|v| v.try_to().ok()),
            ..Default::default()
        }
    }
    fn block(&mut self, centre: Vector3, axes: [Vector3; 3], size: Vector3) {
        let ax = std::array::from_fn::<_, 3, _>(|i| {
            axes[i].normalized_or_zero() * size.to_array()[i] * 0.5
        });
        let uv = [(-1., -1.), (-1., 1.), (1., 1.), (1., -1.)]
            .map(|(x, y)| self.paint + Vector2::new(x, y) * 0.001);
        for i in 0..3 {
            for sign in [1., -1.] {
                let n = ax[i] * sign;
                let a = ax[(i + 1) % 3];
                let mut b = ax[(i + 2) % 3];
                if a.cross(b).dot(n) < 0.0 {
                    b = -b;
                }
                let middle = centre + n;
                let corners = [
                    middle - a - b,
                    middle - a + b,
                    middle + a + b,
                    middle + a - b,
                ];
                let normal = n.normalized_or_zero();
                for k in [0, 1, 2, 0, 2, 3] {
                    self.normals.push(normal);
                    self.uv.push(uv[k]);
                    self.vertices.push(corners[k]);
                }
            }
        }
    }
    fn mount(self, root: &mut Model, name: &str) {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(
            ArrayType::VERTEX.ord() as usize,
            &self.vertices.to_variant(),
        );
        arrays.set(ArrayType::NORMAL.ord() as usize, &self.normals.to_variant());
        arrays.set(ArrayType::TEX_UV.ord() as usize, &self.uv.to_variant());
        let mut mesh = ArrayMesh::new_gd();
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        if let Some(material) = self.material {
            mesh.surface_set_material(0, &material);
        }
        let mut node = MeshInstance3D::new_alloc();
        node.set_name(name);
        node.set_mesh(&mesh);
        root.add_child(&node);
    }
}
pub(super) fn build(line: &VarDictionary, forward: Vector3) -> Model {
    let mut root = Node3D::new_alloc();
    root.set_name("Sight");
    if line.is_empty() {
        return root;
    }
    let f = forward.normalized_or_zero();
    let up = Vector3::UP;
    let side = up.cross(f).normalized_or_zero();
    let axes = [side, up, f];
    let r = line.at("ring").to::<f64>() as f32;
    let rear = line.at("rear").to::<Vector3>();
    let front = line.at("front").to::<Vector3>();
    let front_drop = front.y - line.at("front_top").to::<f64>() as f32;
    let mut hood = Part::new(&line.at("front_paint").to());
    let width = r * 0.28;
    let height = front_drop + width * 0.5;
    hood.block(
        front + up * (width * 0.5 - height * 0.5),
        axes,
        Vector3::new(width, height, width * 1.2),
    );
    let foot = (front_drop - r * 0.7).max(r * 0.15);
    hood.block(
        front - up * (front_drop - foot * 0.5),
        axes,
        Vector3::new(r * 1.5, foot, r * 0.6),
    );
    let tube = r * 0.24;
    for i in 0..16 {
        let angle = std::f32::consts::TAU * (i as f32 + 0.5) / 16.;
        let radial = side * angle.cos() + up * angle.sin();
        let tangent = side * (-angle.sin()) + up * angle.cos();
        hood.block(
            front + radial * (r - tube * 0.5),
            [tangent, radial, f],
            Vector3::new(std::f32::consts::TAU * r / 16. * 1.08, tube, r * 0.45),
        );
    }
    hood.mount(&mut root, "Front");
    let mut notch = Part::new(&line.at("rear_paint").to());
    let opening = r * 0.9;
    let ear = r * 0.5;
    let top = rear.y - r * 0.5;
    let bottom = rear.y - r * 0.85;
    let base = (line.at("rear_top").to::<f64>() as f32).min(bottom - r * 0.1);
    notch.block(
        rear + up * ((base + bottom) * 0.5 - rear.y),
        axes,
        Vector3::new(opening + ear * 2., bottom - base, r * 0.8),
    );
    for s in [-1., 1.] {
        let mut at = rear + side * s * (opening * 0.5 + ear * 0.5);
        at.y = (bottom + top) * 0.5;
        notch.block(at, axes, Vector3::new(ear, top - bottom, r * 0.8));
    }
    notch.mount(&mut root, "Rear");
    root
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn iron_build(line: VarDictionary, forward: Vector3) -> Model {
        build(&line, forward)
    }
}
