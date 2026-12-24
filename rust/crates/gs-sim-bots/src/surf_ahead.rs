//! What gs-bot's surf pilot does with one tick of a simulated ride, besides the player's own
//! motor: the command an action stands for (`GSBotSurfPilot.command_for`), and what the course
//! says of where the ride has come to (a surf edge's `event_at`).
//!
//! The arithmetic is the scripts' own, f32 where they hold vectors and f64 where they hold
//! floats, so a ride simulated here is the ride the script simulates.

use std::collections::HashMap;

use crate::Vec3;

/// The ride goes on.
pub const NONE: i64 = 0;
/// It stands on a landing, or is about to.
pub const GOAL: i64 = 1;
/// It is in a teleport.
pub const PIT: i64 = 2;
/// It is under the course.
pub const BELOW: i64 = 3;

/// The actions a pilot chooses between.
#[derive(Default, Debug, Clone)]
pub struct Moves {
    /// Per action, degrees of the stick off the heading; NaN for a stick left alone.
    pub turns: Vec<f64>,
    pub jumps: Vec<bool>,
    /// Actions from this one on are held against the course's heading, not the ride's.
    pub anchored_from: usize,
    /// Slower than this over ground, a ride has no heading of its own.
    pub heading_speed: f64,
}

/// One tick's command.
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Command {
    pub yaw: f64,
    pub stick: [f32; 2],
    pub jump: bool,
}

impl Moves {
    /// Degrees a ride faces: along its velocity, or `reference` when it hardly moves.
    pub fn heading(&self, v: Vec3, reference: f64) -> f64 {
        let speed = (v.x * v.x + v.z * v.z).sqrt() as f64;
        if speed < self.heading_speed {
            return reference;
        }
        (-v.x as f64).atan2(-v.z as f64) * (180.0 / std::f64::consts::PI)
    }

    /// The command `action` stands for; `None` for an action the pilot does not have.
    pub fn command(&self, action: usize, v: Vec3, reference: f64) -> Option<Command> {
        let turn = *self.turns.get(action)?;
        let jump = *self.jumps.get(action)?;
        let yaw = self.heading(v, reference);
        let mut stick = [0.0; 2];
        if !turn.is_nan() {
            let anchor = if action >= self.anchored_from {
                reference - yaw
            } else {
                0.0
            };
            let a = (turn + anchor) * (std::f64::consts::PI / 180.0);
            stick = [-a.sin() as f32, a.cos() as f32];
        }
        Some(Command { yaw, stick, jump })
    }
}

/// Where a ride may end.
#[derive(Default, Debug, Clone)]
pub struct Course {
    pub floor_y: f64,
    /// Falling faster than this, a ride has not landed.
    pub land_fall: f64,
    /// How far off a landing's height still stands on it.
    pub reach: f64,
    /// Side of a landing grid's cell.
    pub cell: f64,
    /// Teleports, as corner and size.
    pub pits: Vec<(Vec3, Vec3)>,
    /// The landings' triangles by grid cell.
    pub triangles: HashMap<(i32, i32), Vec<[Vec3; 3]>>,
}

impl Course {
    /// What the course says of a ride at `p` with velocity `v`.
    pub fn event(&self, p: Vec3, v: Vec3, grounded: bool) -> i64 {
        if (p.y as f64) < self.floor_y {
            return BELOW;
        }
        if self.pits.iter().any(|(at, size)| inside(*at, *size, p)) {
            return PIT;
        }
        if (grounded || v.y as f64 > -self.land_fall) && self.lands(p) {
            return GOAL;
        }
        NONE
    }

    fn lands(&self, p: Vec3) -> bool {
        let cell = (
            (p.x as f64 / self.cell).floor() as i32,
            (p.z as f64 / self.cell).floor() as i32,
        );
        self.triangles.get(&cell).is_some_and(|list| {
            list.iter().any(|[a, b, c]| {
                let y = height_in(p, *a, *b, *c);
                !y.is_nan() && (p.y as f64 - y).abs() <= self.reach
            })
        })
    }
}

/// Godot's `AABB.has_point`: both ends count.
fn inside(at: Vec3, size: Vec3, p: Vec3) -> bool {
    let end = Vec3::new(at.x + size.x, at.y + size.y, at.z + size.z);
    p.x >= at.x && p.y >= at.y && p.z >= at.z && p.x <= end.x && p.y <= end.y && p.z <= end.z
}

/// `GSBotNavGeometry.height_in`: a triangle's height over a point, or NaN beside it.
fn height_in(at: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let flat = |p: Vec3| [p.x - a.x, p.z - a.z];
    let dot = |p: [f32; 2], q: [f32; 2]| (p[0] * q[0] + p[1] * q[1]) as f64;
    let (v0, v1, v2) = (flat(c), flat(b), flat(at));
    let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
    let (d20, d21) = (dot(v2, v0), dot(v2, v1));
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-9 {
        return f64::NAN;
    }
    let u = (d11 * d20 - d01 * d21) / denom;
    let v = (d00 * d21 - d01 * d20) / denom;
    if u < -0.001 || v < -0.001 || u + v > 1.001 {
        return f64::NAN;
    }
    let (ay, by, cy) = (a.y as f64, b.y as f64, c.y as f64);
    ay + u * (cy - ay) + v * (by - ay)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moves() -> Moves {
        Moves {
            turns: vec![f64::NAN, -90.0, 0.0, 90.0],
            jumps: vec![false, false, true, false],
            anchored_from: 3,
            heading_speed: 1.143,
        }
    }

    fn course() -> Course {
        let tri = [
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 2.0),
        ];
        Course {
            floor_y: -10.0,
            land_fall: 3.0,
            reach: 0.6,
            cell: 2.0,
            pits: vec![(Vec3::new(5.0, 0.0, 5.0), Vec3::new(1.0, 1.0, 1.0))],
            triangles: HashMap::from([((0, 0), vec![tri])]),
        }
    }

    #[test]
    fn heads_along_its_velocity_unless_slow() {
        let m = moves();
        assert_eq!(m.heading(Vec3::new(0.0, 5.0, -4.0), 30.0), 0.0);
        assert_eq!(m.heading(Vec3::new(0.0, 5.0, -1.0), 30.0), 30.0);
        assert!((m.heading(Vec3::new(-4.0, 0.0, 0.0), 30.0) - 90.0).abs() < 1e-9);
    }

    #[test]
    fn stick_follows_the_action() {
        let m = moves();
        let v = Vec3::new(0.0, 0.0, -4.0);
        assert_eq!(m.command(0, v, 0.0).unwrap().stick, [0.0, 0.0]);
        assert_eq!(m.command(1, v, 0.0).unwrap().stick[0], 1.0);
        let ahead = m.command(2, v, 0.0).unwrap();
        assert!(ahead.jump && ahead.stick[1] == 1.0);
        // Held against a course that runs 90 degrees off the ride: a half turn of the stick.
        assert_eq!(m.command(3, v, 90.0).unwrap().stick[1], -1.0);
        assert_eq!(m.command(4, v, 0.0), None);
    }

    #[test]
    fn course_events() {
        let c = course();
        let still = Vec3::new(0.0, 0.0, 0.0);
        let falling = Vec3::new(0.0, -5.0, 0.0);
        assert_eq!(c.event(Vec3::new(0.5, -11.0, 0.5), still, false), BELOW);
        assert_eq!(c.event(Vec3::new(6.0, 1.0, 6.0), still, false), PIT);
        assert_eq!(c.event(Vec3::new(0.5, 1.5, 0.5), still, false), GOAL);
        assert_eq!(c.event(Vec3::new(0.5, 1.5, 0.5), falling, false), NONE);
        assert_eq!(c.event(Vec3::new(0.5, 1.5, 0.5), falling, true), GOAL);
        assert_eq!(c.event(Vec3::new(0.5, 1.7, 0.5), still, true), NONE);
        assert_eq!(c.event(Vec3::new(1.5, 1.0, 1.5), still, true), NONE);
    }
}
