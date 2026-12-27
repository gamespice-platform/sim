//! A thrown knife's flight (gs-weapon's `GSWeaponKnives`): the fall, the bounce, the Boomerang's out-circle-back path
//! and its homing. Vectors are f32 in the engine's order, metres and seconds f64 as a script float is.

use gs_sim_math::{Vec3, Xform, clampf, lerp_f32};

/// Gravity on the throw until its first contact, then the players' own.
pub const THROW_GRAVITY: f64 = 8.0;
pub const GRAVITY: f64 = 22.0;
/// Speed kept off a bounce into the surface and along it.
pub const RESTITUTION: f64 = 0.3;
pub const SURFACE_KEEP: f64 = 0.55;
pub const REST_SPEED: f64 = 1.5;
/// Past this many bounces it settles on the next floor, and past three times it stops anywhere.
pub const MAX_BOUNCES: i64 = 10;
/// How hard a homing Boomerang turns toward the hand each tick.
pub const HOME_BLEND: f32 = 0.2;
/// Feet to the top of a body that can pick a knife up.
pub const BODY_HEIGHT: f64 = 1.8;

const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);

/// The Boomerang's path: straight out, round a circle, and back on the tangent to where it left the hand.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    pub origin: Vec3,
    pub dir: Vec3,
    pub side: Vec3,
    pub out: f64,
    pub radius: f64,
    pub angle: f64,
}

impl Path {
    /// Where it is after `s` metres, and the unit direction it points there.
    pub fn point(&self, s: f64) -> (Vec3, Vec3) {
        let (d, side, r) = (self.dir, self.side, self.radius);
        if s <= self.out {
            return (self.origin + d.scale(s), d);
        }
        if r <= 0.0 {
            return (self.origin + d.scale(self.out) - d.scale(s - self.out), -d);
        }
        let arc = r * self.angle;
        let centre = self.origin + d.scale(self.out) + side.scale(r);
        let on_circle = |phi: f64| centre + (d.scale(phi.sin()) - side.scale(phi.cos())).scale(r);
        let heading = |phi: f64| d.scale(phi.cos()) + side.scale(phi.sin());
        if s <= self.out + arc {
            let phi = (s - self.out) / r;
            return (on_circle(phi), heading(phi));
        }
        let back = heading(self.angle);
        (on_circle(self.angle) + back.scale(s - self.out - arc), back)
    }

    /// Which leg `s` metres in: 0 straight out, 1 the turn, 2 straight back.
    pub fn leg(&self, s: f64) -> i64 {
        if s < self.out {
            0
        } else if s < self.out + self.radius * self.angle {
            1
        } else {
            2
        }
    }

    /// The velocity's turn on `leg` (axis times rad/s): none on the straights.
    pub fn turn(&self, leg: i64, speed: f64) -> Vec3 {
        if leg != 1 || self.radius <= 0.0 {
            return Vec3::ZERO;
        }
        self.dir.cross(self.side).scale(speed / self.radius)
    }
}

/// The velocity after `delta` seconds of falling.
pub fn fall(mut velocity: Vec3, bounces: i64, delta: f64) -> Vec3 {
    let gravity = if bounces == 0 { THROW_GRAVITY } else { GRAVITY };
    velocity.y = (f64::from(velocity.y) - gravity * delta) as f32;
    velocity
}

/// The velocity after gliding `delta` seconds with `turn`.
pub fn glide(velocity: Vec3, turn: Vec3, delta: f64) -> Vec3 {
    if turn == Vec3::ZERO {
        return velocity;
    }
    let angle = (f64::from(turn.length()) * delta) as f32;
    Xform::from_axis_angle(turn.normalized(), angle).basis_xform(velocity)
}

/// The velocity of a homing one bent toward a hand `to` away.
pub fn home(velocity: Vec3, to: Vec3, speed: f64) -> Vec3 {
    let want = to.normalized().scale(speed);
    let bent = Vec3::new(
        lerp_f32(velocity.x, want.x, HOME_BLEND),
        lerp_f32(velocity.y, want.y, HOME_BLEND),
        lerp_f32(velocity.z, want.z, HOME_BLEND),
    );
    bent.normalized().scale(speed)
}

/// What a contact with the world leaves of a flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounced {
    pub at: Vec3,
    pub velocity: Vec3,
    pub facing: Vec3,
    pub bounces: i64,
    /// It came to rest, flat along `facing`.
    pub rests: bool,
}

/// Off the surface at `point` with `normal` (zero for a contact inside something: back the way it came).
pub fn bounce(velocity: Vec3, facing: Vec3, bounces: i64, point: Vec3, normal: Vec3) -> Bounced {
    let normal = if f64::from(normal.length_squared()) < 0.0001 {
        -velocity.normalized()
    } else {
        normal
    };
    let into = f64::from(velocity.dot(normal));
    let along = velocity - normal.scale(into);
    let mut out = Bounced {
        at: point + normal.scale(0.03),
        velocity: along.scale(SURFACE_KEEP) - normal.scale(into).scale(RESTITUTION),
        facing,
        bounces: bounces + 1,
        rests: false,
    };
    let slow = f64::from(out.velocity.length()) < REST_SPEED;
    let on_floor = f64::from(normal.y) > 0.7 && (slow || out.bounces >= MAX_BOUNCES);
    if on_floor || out.bounces >= MAX_BOUNCES * 3 {
        let flat = Vec3::new(facing.x, 0.0, facing.z);
        out.facing = if f64::from(flat.length()) > 0.01 {
            flat.normalized()
        } else {
            FORWARD
        };
        out.velocity = Vec3::ZERO;
        out.rests = true;
    }
    out
}

/// Whether a body standing at `feet` reaches a knife at `at`.
pub fn in_reach(feet: Vec3, at: Vec3, reach: f64) -> bool {
    let low = f64::from(feet.y);
    let y = clampf(f64::from(at.y), low, low + BODY_HEIGHT) as f32;
    f64::from(Vec3::new(feet.x, y, feet.z).distance_to(at)) <= reach
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

    /// As `_launch_boomerang` lays it out.
    fn launch(origin: Vec3, aim: Vec3, distance: f64, radius: f64, left: bool) -> Option<Path> {
        if distance <= 0.0 {
            return None;
        }
        let right = aim.cross(UP);
        let right = if f64::from(right.length()) < 0.01 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            right
        };
        let radius = radius.max(0.0);
        let out = (distance - radius).max(0.0);
        Some(Path {
            origin,
            dir: aim,
            side: right.normalized().scale(if left { -1.0 } else { 1.0 }),
            out,
            radius,
            angle: std::f64::consts::PI + 2.0 * radius.atan2(out),
        })
    }

    fn length(path: &Path) -> f64 {
        2.0 * path.out + path.radius * path.angle
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance_to(b) < 0.001
    }

    #[test]
    fn a_boomerang_comes_back_to_the_hand() {
        let hand = Vec3::new(3.0, 1.5, -2.0);
        for left in [false, true] {
            let path = launch(hand, FORWARD, 18.0, 5.0, left).unwrap();
            assert!(near(path.point(0.0).0, hand));
            assert!(near(path.point(length(&path)).0, hand));
            assert_eq!(path.out, 13.0);
            assert_eq!([0.0, 14.0, length(&path)].map(|s| path.leg(s)), [0, 1, 2]);
            // The far side of the circle is the distance away, and the curve goes to the side asked for.
            let far = path.point(path.out + 5.0 * std::f64::consts::FRAC_PI_2).0;
            assert!(f64::from((hand.z - far.z - 18.0).abs()) < 0.001);
            assert_eq!(far.x < hand.x, left);
        }
    }

    #[test]
    fn the_path_has_no_corner() {
        let path = launch(Vec3::ZERO, FORWARD, 18.0, 5.0, false).unwrap();
        let turn_end = path.out + path.radius * path.angle;
        for s in [path.out, turn_end] {
            let (before, after) = (path.point(s - 0.0005), path.point(s + 0.0005));
            assert!(before.0.distance_to(after.0) < 0.0011);
            assert!(before.1.dot(after.1) > 0.9999);
        }
        assert_eq!(path.turn(0, 30.0), Vec3::ZERO);
        assert!((path.turn(1, 30.0).length() - 6.0).abs() < 0.001);
    }

    #[test]
    fn no_radius_turns_on_the_spot_and_no_distance_has_no_path() {
        let path = launch(Vec3::ZERO, FORWARD, 10.0, 0.0, false).unwrap();
        assert!(near(path.point(12.0).0, Vec3::new(0.0, 0.0, -8.0)));
        assert_eq!(path.point(12.0).1, -FORWARD);
        assert!(launch(Vec3::ZERO, FORWARD, 0.0, 5.0, false).is_none());
        // Thrown straight up it still has a side to turn to.
        assert!(
            launch(Vec3::ZERO, UP, 10.0, 5.0, false)
                .unwrap()
                .side
                .length()
                > 0.99
        );
    }

    #[test]
    fn a_knife_bounces_dead_and_rests_flat() {
        let hit = bounce(Vec3::new(10.0, -10.0, 0.0), FORWARD, 0, Vec3::ZERO, UP);
        assert!(near(hit.velocity, Vec3::new(5.5, 3.0, 0.0)));
        assert!(!hit.rests && hit.bounces == 1);
        let slow = bounce(
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            1,
            Vec3::ZERO,
            UP,
        );
        assert!(slow.rests);
        assert_eq!(slow.velocity, Vec3::ZERO);
        assert_eq!(slow.facing, Vec3::new(1.0, 0.0, 0.0));
        // A wall never holds it before the last bounce.
        let wall = Vec3::new(1.0, 0.0, 0.0);
        assert!(!bounce(Vec3::ZERO, FORWARD, 12, Vec3::ZERO, wall).rests);
        assert!(bounce(Vec3::ZERO, FORWARD, 29, Vec3::ZERO, wall).rests);
        // No normal: back the way it came.
        let back = bounce(
            Vec3::new(0.0, 0.0, -10.0),
            FORWARD,
            0,
            Vec3::ZERO,
            Vec3::ZERO,
        );
        assert!(back.velocity.z > 0.0);
    }

    #[test]
    fn it_falls_turns_and_homes() {
        assert_eq!(fall(Vec3::ZERO, 0, 0.5).y, -4.0);
        assert_eq!(fall(Vec3::ZERO, 1, 0.5).y, -11.0);
        let quarter = glide(FORWARD, UP.scale(std::f64::consts::PI), 0.5);
        assert!(near(quarter, Vec3::new(-1.0, 0.0, 0.0)));
        assert_eq!(glide(FORWARD, Vec3::ZERO, 1.0), FORWARD);
        let mut v = FORWARD.scale(20.0);
        for _ in 0..40 {
            v = home(v, UP, 20.0);
        }
        assert!(near(v.div_scalar(20.0), UP));
    }

    #[test]
    fn a_body_reaches_from_feet_to_head() {
        let feet = Vec3::ZERO;
        assert!(in_reach(feet, Vec3::new(0.9, 1.7, 0.0), 1.0));
        assert!(in_reach(feet, Vec3::new(0.0, 2.7, 0.0), 1.0));
        assert!(!in_reach(feet, Vec3::new(0.0, 2.9, 0.0), 1.0));
        assert!(!in_reach(feet, Vec3::new(1.1, 0.0, 0.0), 1.0));
    }
}
