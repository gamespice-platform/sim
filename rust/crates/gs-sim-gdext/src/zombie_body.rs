//! `GSSimZombieBody`: one zombie's body in Zombie Zone. It holds the body and its ray query, so a far zombie's move in
//! the open (`zz_zombie_body.gd`'s `_cheap_move`: two rays ahead, one down, then the new place) is one call, and so is a whole
//! grounded move (`advance`: the fall, that move or the sweep, and the lift over a lip).

use godot::classes::{CharacterBody3D, KinematicCollision3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_zombie::ground::{Ask, Ground, NoStep, advance};
use gs_sim_zombie::open_move::{Move, Size, open_move};

pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

pub(crate) struct Held {
    pub(crate) body: Gd<CharacterBody3D>,
    query: Gd<PhysicsRayQueryParameters3D>,
    step_up: f64,
    position: Variant,
    normal: Variant,
    barricade: StringName,
    landing: Gd<KinematicCollision3D>,
    pub(crate) no_step: NoStep,
}

impl Held {
    pub(crate) fn new(body: Gd<CharacterBody3D>, step_up: f64) -> Self {
        Self {
            body,
            query: PhysicsRayQueryParameters3D::new_gd(),
            step_up,
            position: "position".to_variant(),
            normal: "normal".to_variant(),
            barricade: StringName::from("barricade"),
            landing: KinematicCollision3D::new_gd(),
            no_step: NoStep::default(),
        }
    }

    fn open(&mut self, motion: Vec3, radius: f64, height: f64) -> bool {
        let Some(mut space) = self
            .body
            .get_world_3d()
            .and_then(|w| w.get_direct_space_state())
        else {
            return false;
        };
        let size = Size {
            radius,
            height,
            step_up: self.step_up,
            snap: f64::from(self.body.get_floor_snap_length()),
            floor_angle: f64::from(self.body.get_floor_max_angle()),
        };
        self.query
            .set_collision_mask(self.body.get_collision_mask());
        let at = v3(self.body.get_global_position());
        let (query, position, normal) = (&mut self.query, &self.position, &self.normal);
        let done = open_move(at, motion, &size, |from, to| {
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
                self.body.set_global_position(gv(place));
                true
            }
        }
    }

    fn moved_to(&self, at: Vec3) -> Transform3D {
        Transform3D::new(self.body.get_global_transform().basis, gv(at))
    }
}

/// A body as one move sees it, with the size its rays run by.
pub(crate) struct Walker<'a> {
    pub(crate) held: &'a mut Held,
    pub(crate) radius: f64,
    pub(crate) height: f64,
}

impl Ground for Walker<'_> {
    fn on_floor(&self) -> bool {
        self.held.body.is_on_floor()
    }

    fn at(&self) -> Vec3 {
        v3(self.held.body.get_global_position())
    }

    fn place(&mut self, at: Vec3) {
        let place = self.held.moved_to(at);
        self.held.body.set_global_transform(place);
    }

    fn slide(&mut self, velocity: Vec3) -> Vec3 {
        self.held.body.set_velocity(gv(velocity));
        self.held.body.move_and_slide();
        v3(self.held.body.get_velocity())
    }

    fn open(&mut self, motion: Vec3) -> bool {
        self.held.open(motion, self.radius, self.height)
    }

    fn barred(&self) -> bool {
        let body = self.held.body.clone();
        (0..body.get_slide_collision_count()).any(|i| {
            body.get_slide_collision(i)
                .and_then(|hit| hit.get_collider())
                .is_some_and(|other| other.has_meta(&self.held.barricade))
        })
    }

    fn hits(&mut self, from: Vec3, motion: Vec3) -> bool {
        let from = self.held.moved_to(from);
        self.held.body.test_move(from, gv(motion))
    }

    fn drop(&mut self, from: Vec3, motion: Vec3) -> Option<f32> {
        let from = self.held.moved_to(from);
        let landing = self.held.landing.clone();
        self.held
            .body
            .test_move_ex(from, gv(motion))
            .collision(&landing)
            .done()
            .then(|| landing.get_travel().length())
    }
}

/// `walk` left the body standing on a floor.
const STOOD: i64 = 1;
/// The shove dies away by this `walk`.
const DECAYS: i64 = 2;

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
        self.held = Some(Held::new(body, step_up));
    }

    /// Moves the body by [param motion] when nothing is ahead and a floor it can walk on is there. False, having moved
    /// nothing, otherwise: the script then sweeps. The mask, snap and slope are the body's own, read each time.
    #[func]
    fn open_move(&mut self, motion: Vector3, radius: f64, height: f64) -> bool {
        crate::calls::hit("GSSimZombieBody.open_move");
        self.held
            .as_mut()
            .filter(|h| h.body.is_instance_valid())
            .is_some_and(|h| h.open(v3(motion), radius, height))
    }

    /// One whole move on the ground (or falling to it) at [param horizontal], [param ticks] ticks' worth in
    /// [param delta] seconds, by the open move first when [param cheap]. The body's velocity is what it was given and
    /// what is left on it. Bit 0 of the answer: it stands on a floor; bit 1: a shove dies away by this move. -1 without
    /// a body, having done nothing.
    #[func]
    fn walk(
        &mut self,
        horizontal: Vector3,
        delta: f64,
        ticks: i64,
        radius: f64,
        height: f64,
        cheap: bool,
    ) -> i64 {
        crate::calls::hit("GSSimZombieBody.walk");
        let Some(held) = self.held.as_mut().filter(|h| h.body.is_instance_valid()) else {
            return -1;
        };
        let ask = Ask {
            velocity: v3(held.body.get_velocity()),
            horizontal: v3(horizontal),
            delta,
            ticks,
            cheap,
        };
        let mut no_step = held.no_step;
        let mut walker = Walker {
            held,
            radius,
            height,
        };
        let done = advance(&mut walker, &ask, &mut no_step);
        walker.held.no_step = no_step;
        walker.held.body.set_velocity(gv(done.velocity));
        (if done.stood { STOOD } else { 0 }) | (if done.decays { DECAYS } else { 0 })
    }
}
