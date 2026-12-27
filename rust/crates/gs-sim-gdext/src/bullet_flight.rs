//! `GSSimBulletFlight`: the simulated bullets of gs-weapon before API 104 (`GSSimBullets` since). It flies a run of bullets that meet
//! nothing in one call, world rays included, and stops at the first the script must fly: a hit, an end, or a rewind whose
//! bodies it was not told of (`rewound`).

use godot::classes::{PhysicsRayQueryParameters3D, World3D};
use godot::prelude::*;
use gs_sim_weapon::bullet::V3;
use gs_sim_weapon::bullet_flight::{Bounds, Bullet, Tuning, fly};

pub(crate) fn v3(v: Vector3) -> V3 {
    [v.x, v.y, v.z]
}

pub(crate) fn vector(v: V3) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

pub(crate) fn spheres(centres: &[Vector3], radii: &[f64]) -> impl Iterator<Item = Bounds> {
    centres.iter().zip(radii).map(|(c, r)| Bounds {
        centre: v3(*c),
        radius: *r,
    })
}

/// What the bullets of one tick fly by and against.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBulletFlight {
    tunings: Vec<Tuning>,
    subs: i64,
    dt: f64,
    rewinds: bool,
    air: V3,
    bodies: Vec<Bounds>,
    /// How many of `bodies` stand as they are now; the rest are where a rewind may put one.
    present: usize,
    swept: bool,
    world: Option<Gd<World3D>>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimBulletFlight {
    /// Raised when a call here changes shape.
    #[constant]
    const API: i64 = 2;

    /// The tick's [param subs] steps of [param dt] seconds, and gravity, drag and max range per tuning in
    /// [param tunings]. With [param rewinds] a bullet with lag is the script's until
    /// [method rewound] is called. The air is still until [method wind] is called.
    #[func]
    fn begin(&mut self, subs: i64, dt: f64, rewinds: bool, tunings: PackedFloat64Array) {
        crate::calls::hit("GSSimBulletFlight.begin");
        self.subs = subs;
        self.dt = dt;
        self.rewinds = rewinds;
        self.air = [0.0; 3];
        self.swept = false;
        self.tunings.clear();
        self.tunings.extend(
            tunings
                .as_slice()
                .as_chunks::<3>()
                .0
                .iter()
                .map(|r| Tuning {
                    gravity: r[0],
                    drag: r[1],
                    max_range: r[2],
                }),
        );
    }

    /// The air's velocity this tick in m/s, which drag pulls bullets towards (API 2). Call after [method begin].
    #[func]
    fn wind(&mut self, air: Vector3) {
        crate::calls::hit("GSSimBulletFlight.wind");
        self.air = v3(air);
    }

    /// Spheres around everywhere a rewind of this tick may put a body (API 2): a bullet with lag that stays clear of
    /// them, and of the present ones, flies here too. Call after each [method aim].
    #[func]
    fn rewound(&mut self, centres: PackedVector3Array, radii: PackedFloat64Array) {
        crate::calls::hit("GSSimBulletFlight.rewound");
        self.bodies.truncate(self.present);
        self.bodies
            .extend(spheres(centres.as_slice(), radii.as_slice()));
        self.swept = true;
    }

    /// The world to cast in, as gs-combat's `GSTracePhysics` does, and each body's bounds as they stand now.
    #[func]
    fn aim(
        &mut self,
        world: Option<Gd<World3D>>,
        mask: u32,
        exclude: Array<Rid>,
        centres: PackedVector3Array,
        radii: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimBulletFlight.aim");
        self.world = world;
        let query = self
            .query
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        query.set_collision_mask(mask);
        query.set_exclude(&exclude);
        query.set_collide_with_areas(false);
        query.set_collide_with_bodies(true);
        query.set_hit_from_inside(false);
        self.bodies.clear();
        self.bodies
            .extend(spheres(centres.as_slice(), radii.as_slice()));
        self.present = self.bodies.len();
        self.swept = false;
    }

    /// Flies bullet [param last] and those below it, last first, until one is the script's. Returns
    /// `[how many flew, positions, velocities, distances]`, or an empty array when none did.
    #[func]
    fn fly(
        &mut self,
        last: i64,
        mut positions: PackedVector3Array,
        mut velocities: PackedVector3Array,
        mut distances: PackedFloat32Array,
        lags: PackedFloat32Array,
        tunings: PackedInt32Array,
    ) -> VarArray {
        crate::calls::hit("GSSimBulletFlight.fly");
        let mut out = VarArray::new();
        let space = self.world.as_ref().and_then(|w| w.get_direct_space_state());
        let (Some(mut space), Some(query)) = (space, self.query.as_mut()) else {
            return out;
        };
        let mut blocked = |from: V3, direction: V3, reach: f64| {
            let from = vector(from);
            query.set_from(from);
            query.set_to(from + vector(direction) * reach as f32);
            !space.intersect_ray(&*query).is_empty()
        };
        let mut flew: Vec<Bullet> = Vec::new();
        for i in (0..=last).rev() {
            let i = i as usize;
            let row = (
                positions.get(i),
                velocities.get(i),
                distances.get(i),
                lags.get(i),
                tunings.get(i),
            );
            let (Some(position), Some(velocity), Some(flown), Some(lag), Some(tuning)) = row else {
                break;
            };
            let lagged = self.rewinds && lag > 0.0;
            if lagged && !self.swept {
                break;
            }
            let bodies = if lagged {
                &self.bodies[..]
            } else {
                &self.bodies[..self.present]
            };
            let Some(tuning) = self.tunings.get(tuning as usize) else {
                break;
            };
            let bullet = Bullet {
                position: v3(position),
                velocity: v3(velocity),
                flown,
            };
            let time = (self.subs, self.dt);
            match fly(bullet, tuning, self.air, time, bodies, &mut blocked) {
                Some(b) => flew.push(b),
                None => break,
            }
        }
        if flew.is_empty() {
            return out;
        }
        let first = last as usize + 1 - flew.len();
        let (p, v, d) = (
            positions.as_mut_slice(),
            velocities.as_mut_slice(),
            distances.as_mut_slice(),
        );
        for (i, b) in (first..).zip(flew.iter().rev()) {
            p[i] = vector(b.position);
            v[i] = vector(b.velocity);
            d[i] = b.flown;
        }
        out.push(&(flew.len() as i64).to_variant());
        out.push(&positions.to_variant());
        out.push(&velocities.to_variant());
        out.push(&distances.to_variant());
        out
    }
}
