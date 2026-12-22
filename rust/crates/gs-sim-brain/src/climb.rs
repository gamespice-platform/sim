//! `GSBotClimb`: one ladder ride, stepped as the script steps it.

use crate::num::{Vec2, Vec3, clampf, minf, rad_to_deg, scale3};

const TIMEOUT: f64 = 20.0;
const EXIT: f64 = 1.5;
const GRAB: f64 = 0.4;
const DOWN: f64 = 1.0;

#[derive(Clone, Copy, Debug)]
pub struct Climb {
    pos: Vec3,
    size: Vec3,
    to: Vec3,
    since: f64,
    exit_since: f64,
    down: bool,
    started: bool,
}

impl Default for Climb {
    fn default() -> Self {
        Self::new(Vec3::default(), Vec3::default(), Vec3::default(), 0.0)
    }
}

/// One tick's legs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// Degrees; NaN keeps the view.
    pub yaw: f64,
    pub forward: f64,
    pub jump: bool,
}

impl Climb {
    /// A ride of the ladder in the box at `pos`, `size` across, that lands at `to`.
    pub fn new(pos: Vec3, size: Vec3, to: Vec3, now: f64) -> Self {
        Self {
            pos,
            size,
            to,
            since: now,
            exit_since: f64::NAN,
            down: false,
            started: false,
        }
    }

    /// `GSBotClimb.step`; `None` when the ride is over.
    pub fn step(&mut self, at: Vec3, now: f64) -> Option<Step> {
        if now - self.since > TIMEOUT {
            return None;
        }
        if !self.started {
            self.started = true;
            self.down = (self.to.y as f64) < at.y as f64 - DOWN;
        }
        if self.down {
            if at.y as f64 <= self.to.y as f64 + 0.3 {
                return None;
            }
            let push = now - self.since < GRAB;
            return Some(Step {
                yaw: yaw_to(at, self.face(at)),
                forward: if push { 1.0 } else { -1.0 },
                jump: false,
            });
        }
        let mut hop = false;
        let end = self.pos + self.size;
        let top = minf(self.to.y as f64 - 0.1, end.y as f64 + 0.02);
        if at.y as f64 >= top && self.exit_since.is_nan() {
            self.exit_since = now;
            hop = true;
        }
        let mut target = self.to;
        if self.exit_since.is_nan() {
            target = self.face(at);
        } else if (flat(at, self.to).length() as f64) < 0.5 || now - self.exit_since > EXIT {
            return None;
        }
        Some(Step {
            yaw: yaw_to(at, target),
            forward: 1.0,
            jump: hop,
        })
    }

    fn face(&self, at: Vec3) -> Vec3 {
        let end = self.pos + self.size;
        let mid = self.pos + scale3(self.size, 0.5);
        let along = |v: f32, lo: f32, hi: f32| clampf(v as f64, lo as f64, hi as f64) as f32;
        if self.size.x < self.size.z {
            Vec3::new(mid.x, 0.0, along(at.z, self.pos.z, end.z))
        } else {
            Vec3::new(along(at.x, self.pos.x, end.x), 0.0, mid.z)
        }
    }
}

fn flat(from: Vec3, to: Vec3) -> Vec2 {
    Vec2::of(to.x as f64 - from.x as f64, to.z as f64 - from.z as f64)
}

fn yaw_to(from: Vec3, to: Vec3) -> f64 {
    let d = flat(from, to);
    if d.length() as f64 > 0.01 {
        rad_to_deg((-d.x as f64).atan2(-d.y as f64))
    } else {
        f64::NAN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ladder(to: Vec3) -> Climb {
        // Thin on z, its face toward +z.
        Climb::new(
            Vec3::new(-0.5, 0.0, -0.1),
            Vec3::new(1.0, 4.0, 0.2),
            to,
            10.0,
        )
    }

    #[test]
    fn up_faces_the_ladder_hops_once_at_the_top_and_lands() {
        let mut c = ladder(Vec3::new(0.0, 4.0, -2.0));
        let s = c.step(Vec3::new(0.2, 0.0, 1.0), 10.0).unwrap();
        assert_eq!((s.yaw, s.forward, s.jump), (0.0, 1.0, false));
        assert!(c.step(Vec3::new(0.0, 3.95, 0.3), 12.0).unwrap().jump);
        assert!(!c.step(Vec3::new(0.0, 4.1, 0.0), 12.1).unwrap().jump);
        assert_eq!(c.step(Vec3::new(0.0, 4.0, -1.8), 12.4), None);
    }

    #[test]
    fn down_grabs_the_face_then_backs_to_the_foot() {
        let mut c = ladder(Vec3::new(0.0, 0.0, 1.0));
        let top = Vec3::new(0.0, 4.0, 0.3);
        assert_eq!(c.step(top, 10.0).unwrap().forward, 1.0);
        assert_eq!(c.step(top, 10.5).unwrap().forward, -1.0);
        assert_eq!(c.step(Vec3::new(0.0, 0.2, 0.3), 12.0), None);
    }

    #[test]
    fn a_ride_that_never_ends_is_given_up() {
        let mut c = ladder(Vec3::new(0.0, 4.0, -2.0));
        assert!(c.step(Vec3::new(0.0, 1.0, 1.0), 30.0).is_some());
        assert_eq!(c.step(Vec3::new(0.0, 1.0, 1.0), 30.1), None);
    }
}
