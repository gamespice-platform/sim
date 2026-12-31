//! `GSSimLaserSight`: a laser sight's beam and dot, aimed and placed once per frame. The script makes the two meshes and
//! holds the settings; `hit` and `hit_point` are written back to it.

use godot::classes::{Camera3D, MeshInstance3D, Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use crate::names::{names, read, write};

names!(LaserNames {
    reach,
    first_person_beam,
    beam_radius,
    dot_per_metre,
    dot_min,
    converge_cos,
    hit,
    hit_point,
});

/// One per laser.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLaserSight {
    names: LaserNames,
    beam: Option<Gd<MeshInstance3D>>,
    dot: Option<Gd<MeshInstance3D>>,
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimLaserSight {
    #[func]
    fn hold(
        &mut self,
        beam: Gd<MeshInstance3D>,
        dot: Gd<MeshInstance3D>,
        ray: Gd<PhysicsRayQueryParameters3D>,
    ) {
        crate::calls::hit("GSSimLaserSight.hold");
        self.beam = Some(beam);
        self.dot = Some(dot);
        self.ray = Some(ray);
    }

    /// One frame. `camera` is the first-person camera, or null for a gun seen from outside.
    #[func]
    pub(crate) fn step(
        &mut self,
        laser: Gd<Node3D>,
        camera: Option<Gd<Camera3D>>,
        first_person: bool,
    ) {
        crate::calls::hit("GSSimLaserSight.step");
        if !laser.is_visible_in_tree() {
            for mesh in [self.beam.as_mut(), self.dot.as_mut()]
                .into_iter()
                .flatten()
            {
                mesh.set_visible(false);
            }
            return;
        }
        let from = laser.get_global_position();
        let forward = ahead(&laser.get_global_transform());
        let (mut origin, mut aim) = (from, forward);
        // The dot is where the shot goes: while the gun points about where the eye looks, the ray leaves the eye.
        if let Some(camera) = camera {
            let eye = camera.get_global_transform();
            let look = ahead(&eye);
            if f64::from(forward.dot(look)) > read::<f64>(&laser, &self.names.converge_cos) {
                origin = eye.origin;
                aim = look;
            }
        }
        let reach: f64 = read(&laser, &self.names.reach);
        let mut target = origin + aim * reach as f32;
        let mut normal = Vector3::ZERO;
        let mut landed = false;
        let space = laser
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state());
        if let (Some(mut space), Some(ray)) = (space, self.ray.as_mut()) {
            ray.set_from(origin);
            ray.set_to(target);
            let found = space.intersect_ray(&*ray);
            if let Some(at) = found.get("position") {
                target = at.try_to().unwrap_or(target);
                normal = found
                    .get("normal")
                    .and_then(|n| n.try_to().ok())
                    .unwrap_or_default();
                landed = true;
            }
        }
        let way = target - from;
        let distance = way.length();
        let toward = if distance > 0.0 {
            way / distance
        } else {
            Vector3::ZERO
        };
        self.place(
            laser,
            first_person,
            from,
            toward,
            f64::from(distance),
            normal,
            landed,
        );
        if way.dot(aim) <= 0.0
            && let Some(beam) = self.beam.as_mut()
        {
            beam.set_visible(false);
        }
    }

    /// Draws the beam from `from` along `forward` and the dot where it `landed`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        mut laser: Gd<Node3D>,
        first_person: bool,
        from: Vector3,
        forward: Vector3,
        distance: f64,
        normal: Vector3,
        landed: bool,
    ) {
        crate::calls::hit("GSSimLaserSight.place");
        let at = from + forward * distance as f32;
        write(&mut laser, &self.names.hit, landed);
        write(&mut laser, &self.names.hit_point, at);
        let (Some(beam), Some(dot)) = (self.beam.as_mut(), self.dot.as_mut()) else {
            return;
        };
        let shown = if first_person {
            distance.min(read(&laser, &self.names.first_person_beam))
        } else {
            distance
        };
        let radius: f64 = read(&laser, &self.names.beam_radius);
        let side = unit(across(forward, Vector3::UP, Vector3::RIGHT));
        let up = unit(side.cross(forward));
        let basis = Basis::from_cols(
            side * radius as f32,
            up * radius as f32,
            -forward * shown as f32,
        );
        beam.set_global_transform(Transform3D::new(basis, from));
        beam.set_visible(true);
        dot.set_visible(landed);
        if !landed {
            return;
        }
        let least: f64 = read(&laser, &self.names.dot_min);
        let per_metre: f64 = read(&laser, &self.names.dot_per_metre);
        let size = least.max(distance * per_metre) as f32;
        let z = if normal.length_squared() > 0.0001 {
            unit(normal)
        } else {
            Vector3::BACK
        };
        let x = unit(-across(z, Vector3::UP, Vector3::RIGHT));
        let facing = Basis::from_cols(x * size, z.cross(x) * size, z * size);
        dot.set_global_transform(Transform3D::new(facing, at + normal * 0.01));
    }
}

/// `along` crossed with `first`, or with `second` when it runs along `first`.
fn across(along: Vector3, first: Vector3, second: Vector3) -> Vector3 {
    let side = along.cross(first);
    if side.length_squared() < 0.0001 {
        along.cross(second)
    } else {
        side
    }
}

/// The unit vector, or zero for a zero one (the engine's own rule; `normalized` panics on it here).
fn unit(v: Vector3) -> Vector3 {
    v.try_normalized().unwrap_or(Vector3::ZERO)
}

fn ahead(at: &Transform3D) -> Vector3 {
    -unit(at.basis.col_c())
}
