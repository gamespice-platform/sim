//! One sphere sweep with a ray down the same line, areas ignored: what every camera kept out of walls asks
//! (`GSSimCameraProbe`, `GSSimKillLens`). Its query objects are reused, so a sweep allocates nothing here.

use godot::classes::{
    PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, PhysicsShapeQueryParameters3D,
    SphereShape3D,
};
use godot::prelude::*;
use gs_sim_math::{clampf, maxf, minf};

pub(crate) struct Sweep {
    sphere: Gd<SphereShape3D>,
    ball: Gd<PhysicsShapeQueryParameters3D>,
    ray: Gd<PhysicsRayQueryParameters3D>,
    radius: f64,
    position: Variant,
}

impl Sweep {
    pub(crate) fn new() -> Self {
        let sphere = SphereShape3D::new_gd();
        let mut ball = PhysicsShapeQueryParameters3D::new_gd();
        ball.set_shape(&sphere);
        ball.set_collide_with_areas(false);
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collide_with_areas(false);
        Self {
            sphere,
            ball,
            ray,
            radius: -1.0,
            position: "position".to_variant(),
        }
    }

    /// The sphere's radius and the layers the next calls stop against.
    pub(crate) fn aim(&mut self, radius: f64, mask: u32) {
        if radius != self.radius {
            self.radius = radius;
            self.sphere.set_radius(maxf(radius, 0.01) as f32);
        }
        self.ball.set_collision_mask(mask);
        self.ray.set_collision_mask(mask);
    }

    /// The bodies the next calls pass through.
    pub(crate) fn exclude(&mut self, bodies: &Array<Rid>) {
        self.ball.set_exclude(bodies);
        self.ray.set_exclude(bodies);
    }

    /// How far the sphere goes from `from` to `to` before it meets something. The ray is for what it already overlaps
    /// at `from`, which `cast_motion` ignores; the nearer wins.
    pub(crate) fn clear_length(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        from: Vector3,
        to: Vector3,
    ) -> f64 {
        let offset = to - from;
        let length = f64::from(offset.length());
        if length < 0.0001 {
            return length;
        }
        self.ball
            .set_transform(Transform3D::new(Basis::IDENTITY, from));
        self.ball.set_motion(offset);
        let mut safe = length;
        if let Some(part) = space.cast_motion(&self.ball).get(0) {
            safe = clampf(f64::from(part), 0.0, 1.0) * length;
        }
        self.ray.set_from(from);
        self.ray.set_to(to);
        if let Some(hit) = space.intersect_ray(&self.ray).get(&self.position) {
            let at: Vector3 = hit.to();
            let along = f64::from(from.distance_to(at)) - self.radius;
            safe = minf(safe, maxf(along, 0.0));
        }
        safe
    }

    /// Whether the sphere at `at` overlaps anything.
    pub(crate) fn inside(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        at: Vector3,
    ) -> bool {
        self.ball
            .set_transform(Transform3D::new(Basis::IDENTITY, at));
        self.ball.set_motion(Vector3::ZERO);
        !space
            .intersect_shape_ex(&self.ball)
            .max_results(1)
            .done()
            .is_empty()
    }
}
