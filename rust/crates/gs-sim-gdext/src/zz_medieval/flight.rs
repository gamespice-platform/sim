//! `GSSimMedievalFlight`: the drawn arrow or bolt in flight, one call a frame. The script's `_land` is its hit.

use godot::classes::{Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use super::arms::facing;
use crate::names::{names, read, write};
use crate::stock::Stock;

names!(FlightNames {
    velocity,
    gravity_scale,
    life,
    stuck_for,
    stuck,
    mask,
    age = "_age",
    land = "_land",
    step,
});

thread_local! {
    static KEYS: FlightNames = FlightNames::default();
}

static FLIGHT: Stock = Stock::new("zz_projectile_flight.gd", &["step", "_land"]);

/// `ZzProjectileFlight.GRAVITY`.
const GRAVITY: f64 = 9.8;

/// What the flight meets between two points, as `_land` takes it.
fn hit(flight: &Gd<Node3D>, from: Vector3, to: Vector3, mask: u32) -> Option<[Variant; 3]> {
    let mut space = flight.get_world_3d()?.get_direct_space_state()?;
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_from(from);
    ray.set_to(to);
    ray.set_collision_mask(mask);
    let met = space.intersect_ray(&ray);
    Some([
        met.get("position")?,
        met.get("normal")?,
        met.get("collider").unwrap_or_default(),
    ])
}

/// A drawn frame of `flight`: its own `step` when its class has one.
pub(super) fn frame(mut flight: Gd<Node3D>, dt: f64) {
    if FLIGHT.own(&flight) & 1 == 0 {
        step(flight, dt);
    } else {
        KEYS.with(|k| flight.call(&k.step, &[dt.to_variant()]));
    }
}

fn step(mut flight: Gd<Node3D>, dt: f64) {
    KEYS.with(|k| {
        let age = read::<f64>(&flight, &k.age) + dt;
        write(&mut flight, &k.age, age);
        let stuck = read::<bool>(&flight, &k.stuck);
        let kept = if stuck { &k.stuck_for } else { &k.life };
        if age > read::<f64>(&flight, kept) {
            flight.queue_free();
            return;
        }
        if stuck {
            return;
        }
        let mut velocity = read::<Vector3>(&flight, &k.velocity);
        velocity.y -= (GRAVITY * read::<f64>(&flight, &k.gravity_scale) * dt) as f32;
        write(&mut flight, &k.velocity, velocity);
        let from = flight.get_global_position();
        let to = from + velocity * dt as f32;
        let mask = u32::try_from(read::<i64>(&flight, &k.mask)).unwrap_or(0);
        if mask != 0
            && flight.is_inside_tree()
            && let Some(met) = hit(&flight, from, to, mask)
        {
            if FLIGHT.own(&flight) & 2 != 0 {
                flight.call(&k.land, &met);
            } else {
                write(&mut flight, &k.stuck, true);
                write(&mut flight, &k.age, 0.0_f64);
                let point = met[0].to::<Vector3>();
                flight.set_global_position(point);
                if let Some(parent) = flight.get_parent() {
                    super::held::events::burst(
                        parent,
                        point,
                        met[1].to(),
                        flight.get("surface").to(),
                    );
                }
                flight.emit_signal("landed", &met);
            }
            return;
        }
        let mut at = flight.get_global_transform();
        at.origin = to;
        if velocity.length_squared() > 0.01 {
            let dir = velocity.normalized();
            let up = if dir.y.abs() < 0.99 {
                Vector3::UP
            } else {
                Vector3::RIGHT
            };
            at.basis = facing(dir, up).scaled(at.basis.get_scale());
        }
        flight.set_global_transform(at);
    });
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMedievalFlight {}

#[godot_api]
impl GSSimMedievalFlight {
    /// Flies a `ZzProjectileFlight` on by `dt` seconds, or lets it age where it stuck.
    #[func]
    fn step(flight: Gd<Node3D>, dt: f64) {
        crate::calls::hit("GSSimMedievalFlight.step");
        step(flight, dt);
    }
}
