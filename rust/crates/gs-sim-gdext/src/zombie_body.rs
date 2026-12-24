//! `GSSimZombieBody`: one zombie's body in Zombie Zone. It holds the body and its ray query, so a far zombie's move in
//! the open (`zz_zombie_body.gd`'s `_cheap_move`: two rays ahead, one down, then the new place) is one call.

use godot::classes::{CharacterBody3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_zombie::open_move::{Move, Size, open_move};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

struct Held {
    body: Gd<CharacterBody3D>,
    query: Gd<PhysicsRayQueryParameters3D>,
    step_up: f64,
    position: Variant,
    normal: Variant,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZombieBody {
    held: Option<Held>,
}

#[godot_api]
impl GSSimZombieBody {
    /// Takes [param body], which is lifted over a lip of at most [param step_up] metres.
    #[func]
    fn bind(&mut self, body: Gd<CharacterBody3D>, step_up: f64) {
        crate::calls::hit("GSSimZombieBody.bind");
        self.held = Some(Held {
            body,
            query: PhysicsRayQueryParameters3D::new_gd(),
            step_up,
            position: "position".to_variant(),
            normal: "normal".to_variant(),
        });
    }

    /// Moves the body by [param motion] when nothing is ahead and a floor it can walk on is there. False, having moved
    /// nothing, otherwise: the script then sweeps. The mask, snap and slope are the body's own, read each time.
    #[func]
    fn open_move(&mut self, motion: Vector3, radius: f64, height: f64) -> bool {
        crate::calls::hit("GSSimZombieBody.open_move");
        let Some(held) = self.held.as_mut().filter(|h| h.body.is_instance_valid()) else {
            return false;
        };
        let Some(mut space) = held
            .body
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state())
        else {
            return false;
        };
        let size = Size {
            radius,
            height,
            step_up: held.step_up,
            snap: f64::from(held.body.get_floor_snap_length()),
            floor_angle: f64::from(held.body.get_floor_max_angle()),
        };
        held.query
            .set_collision_mask(held.body.get_collision_mask());
        let at = v3(held.body.get_global_position());
        let (query, position, normal) = (&mut held.query, &held.position, &held.normal);
        let done = open_move(at, v3(motion), &size, |from, to| {
            query.set_from(gv(from));
            query.set_to(gv(to));
            let hit = space.intersect_ray(&*query);
            if hit.is_empty() {
                return None;
            }
            Some((v3(hit.get(position)?.to()), v3(hit.get(normal)?.to())))
        });
        match done {
            Move::Still => true,
            Move::Sweep => false,
            Move::To(place) => {
                held.body.set_global_position(gv(place));
                true
            }
        }
    }
}
