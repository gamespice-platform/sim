//! Cosmetic furniture fragments, deterministic across replay views.
use super::GSSimPropDebrisNode;
use godot::builtin::AnyArray;
use godot::classes::{
    BaseMaterial3D, BoxMesh, BoxShape3D, CollisionShape3D, Mesh, MeshInstance3D, Node3D,
    RigidBody3D, StandardMaterial3D,
};
use godot::prelude::*;
type Node = Gd<Node3D>;

struct Stream {
    key: u64,
    index: i64,
}
impl Stream {
    fn range(&mut self, low: f32, high: f32) -> f32 {
        let u = crate::random::unit_at(self.key, self.index);
        self.index += 1;
        (f64::from(low) + u * f64::from(high - low)) as f32
    }
    fn spin(&mut self, scale: f32) -> Vector3 {
        Vector3::new(
            self.range(-scale, scale),
            self.range(-scale, scale),
            self.range(-scale, scale),
        )
    }
}

fn piece(
    parent: &mut Node,
    mask: i64,
    size: Vector3,
    mesh: Gd<Mesh>,
    pose: Transform3D,
) -> Gd<RigidBody3D> {
    let mut body = RigidBody3D::new_alloc();
    body.set_collision_layer(0);
    body.set_collision_mask(mask as u32);
    body.set_mass(0.2);
    let mut shape = CollisionShape3D::new_alloc();
    let mut box_ = BoxShape3D::new_gd();
    box_.set_size(size.coord_max(Vector3::ONE * 0.02));
    shape.set_shape(&box_);
    body.add_child(&shape);
    parent
        .get("_bodies")
        .to::<Array<Gd<RigidBody3D>>>()
        .push(&body);
    let mut drawn = MeshInstance3D::new_alloc();
    drawn.set_mesh(&mesh);
    drawn.set_transform(pose);
    body.add_child(&drawn);
    parent.add_child(&body);
    body
}

pub(crate) fn burst(
    node: &mut Node,
    parts: AnyArray,
    centre: Vector3,
    size: Vector3,
    direction: Vector3,
    mask: i64,
    seed: i64,
) {
    let key = crate::random::child(seed as u64 ^ crate::random::GAMMA, "ph_debris");
    let mut rng = Stream { key, index: 0 };
    let push = if direction.length() > 0.01 {
        direction.normalized_or_zero()
    } else {
        Vector3::UP
    };
    let mut colour = Color::from_rgb(0.8, 0.8, 0.8);
    for part in parts.iter_shared() {
        let Ok(row) = part.try_to::<VarArray>() else {
            continue;
        };
        let Ok(mesh) = row.at(0).try_to::<Gd<Mesh>>() else {
            continue;
        };
        let at = row.at(1).to::<Transform3D>();
        let bounds = mesh.get_aabb();
        let middle = at * bounds.center();
        let mut body = piece(
            node,
            mask,
            bounds.size * at.basis.get_scale(),
            mesh.clone(),
            Transform3D::new(at.basis, at.origin - middle),
        );
        if let Some(drawn) = body
            .get_child(1)
            .and_then(|child| child.try_cast::<MeshInstance3D>().ok())
        {
            node.get("_pieces")
                .to::<Array<Gd<MeshInstance3D>>>()
                .push(&drawn);
        }
        body.set_global_position(middle);
        body.set_linear_velocity(
            push * 2.5 + Vector3::new(rng.range(-1., 1.), rng.range(1., 3.), rng.range(-1., 1.)),
        );
        body.set_angular_velocity(rng.spin(6.));
        if mesh.get_surface_count() > 0
            && let Some(material) = mesh
                .surface_get_material(0)
                .and_then(|mat| mat.try_cast::<BaseMaterial3D>().ok())
        {
            colour = material.get_albedo();
        }
    }
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(colour);
    let chip = Vector3::ONE * (size.x.max(size.y).max(size.z) * 0.12).clamp(0.02, 0.12);
    for _ in 0..node.get("chips").to::<i64>() {
        let mut cube = BoxMesh::new_gd();
        cube.set_size(chip * rng.range(0.5, 1.2));
        cube.set_material(&material);
        let mut body = piece(node, mask, chip, cube.upcast(), Transform3D::IDENTITY);
        body.set_global_position(
            centre
                + size
                    * Vector3::new(
                        rng.range(-0.5, 0.5),
                        rng.range(-0.3, 0.3),
                        rng.range(-0.5, 0.5),
                    ),
        );
        body.set_linear_velocity(
            push * rng.range(1.5, 4.)
                + Vector3::new(rng.range(-2., 2.), rng.range(1., 4.), rng.range(-2., 2.)),
        );
        body.set_angular_velocity(rng.spin(10.));
    }
}
#[godot_api(secondary)]
impl GSSimPropDebrisNode {
    #[func(gd_self)]
    fn burst(
        this: Gd<Self>,
        parts: AnyArray,
        centre: Vector3,
        size: Vector3,
        direction: Vector3,
        world_mask: i64,
        seed_value: i64,
    ) {
        burst(
            &mut this.upcast(),
            parts,
            centre,
            size,
            direction,
            world_mask,
            seed_value,
        );
    }
}
