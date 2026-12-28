//! `GSSimDeathrunWalk` (`gs_sim_deathrun::Walkway`): a stand-in activator's walk to every trap's button in one call,
//! with the sight and floor rays it takes.

use crate::traps::v3;
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_deathrun::{Walkway, World};
use gs_sim_math::Vec3;

/// The rays of one call. Without a space nothing is in the way and there is floor everywhere.
pub(crate) struct Rays<'a> {
    pub(crate) space: Option<Gd<PhysicsDirectSpaceState3D>>,
    pub(crate) ray: &'a mut Gd<PhysicsRayQueryParameters3D>,
}

impl Rays<'_> {
    fn hits(&mut self, from: Vector3, to: Vector3) -> bool {
        let Some(space) = self.space.as_mut() else {
            return false;
        };
        self.ray.set_from(from);
        self.ray.set_to(to);
        !space.intersect_ray(&*self.ray).is_empty()
    }
}

impl World for Rays<'_> {
    fn clear(&mut self, from: Vec3, to: Vec3) -> bool {
        let waist = Vector3::new(0.0, 0.7, 0.0);
        !self.hits(
            Vector3::new(from.x, from.y, from.z) + waist,
            Vector3::new(to.x, to.y, to.z) + waist,
        )
    }

    fn floored(&mut self, at: Vec3) -> bool {
        let at = Vector3::new(at.x, at.y, at.z);
        self.space.is_none()
            || self.hits(
                at + Vector3::new(0.0, 0.5, 0.0),
                at + Vector3::new(0.0, -1.5, 0.0),
            )
    }
}

/// A course's walkway as stand-in activators use it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeathrunWalk {
    walkway: Walkway,
    #[init(val = PhysicsRayQueryParameters3D::new_gd())]
    ray: Gd<PhysicsRayQueryParameters3D>,
}

#[godot_api]
impl GSSimDeathrunWalk {
    /// The course: the walkway's points, and per trap its button and the point it is pressed from (-1: none).
    #[func]
    fn set_course(
        &mut self,
        points: PackedVector3Array,
        buttons: PackedVector3Array,
        stops: PackedInt32Array,
    ) {
        crate::calls::hit("GSSimDeathrunWalk.set_course");
        self.walkway = Walkway::new(
            points.as_slice().iter().map(|&p| v3(p)).collect(),
            buttons.as_slice().iter().map(|&p| v3(p)).collect(),
            stops.as_slice().iter().map(|&s| i64::from(s)).collect(),
        );
    }

    /// The walkway point a player at [param at] has already reached on the way to walkway point [param stop], else
    /// [param here]. Rays are cast in [param space] on [param mask].
    #[func]
    fn shortcut(
        &mut self,
        at: Vector3,
        here: i64,
        stop: i64,
        mask: i64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
    ) -> i64 {
        crate::calls::hit("GSSimDeathrunWalk.shortcut");
        self.ray.set_collision_mask(mask as u32);
        let mut rays = Rays {
            space,
            ray: &mut self.ray,
        };
        self.walkway.shortcut(&mut rays, v3(at), here, stop)
    }

    /// The seconds a player at [param at] running at [param speed], having reached walkway point [param here] (-1: still
    /// at the spawn), needs to the button of each of [param traps].
    #[func]
    fn arrivals(
        &mut self,
        at: Vector3,
        here: i64,
        traps: PackedInt32Array,
        speed: f64,
        mask: i64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimDeathrunWalk.arrivals");
        self.ray.set_collision_mask(mask as u32);
        let mut rays = Rays {
            space,
            ray: &mut self.ray,
        };
        let far = self
            .walkway
            .distances(&mut rays, v3(at), here, traps.as_slice(), speed);
        PackedFloat64Array::from(far.as_slice())
    }
}
