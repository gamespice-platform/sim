//! One stand-in's walk to a place: game-prop-hunt's `ph_bots.gd` `_walk_to`, `_next_corner`, `_walk`
//! and the watching half of `_unstick`, to the bit. The nav mesh, the aim, the buttons and what a
//! stand-in gives up on stay the caller's.

use gs_sim_math::{Vec3, Xform, clampf};

const DEG: f64 = std::f64::consts::PI / 180.0;

/// What [`Legs::step`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Close enough: the path is dropped.
    Arrived,
    /// The path in hand still leads there.
    Keep,
    /// A path is wanted: ask the mesh and [`Legs::set_path`].
    Ask,
}

/// The walk a stand-in keeps between ticks.
#[derive(Clone, Debug)]
pub struct Legs {
    path: Vec<Vec3>,
    corner: usize,
    goal: Vec3,
    path_at: f64,
    mark: Vec3,
    mark_at: f64,
    stuck: i64,
    sidestep_until: f64,
    sidestep_side: f64,
    /// Flat distance to the goal at the last step.
    left: f64,
}

impl Default for Legs {
    fn default() -> Self {
        let far = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        Self {
            path: Vec::new(),
            corner: 0,
            goal: far,
            path_at: f64::NEG_INFINITY,
            mark: Vec3::default(),
            mark_at: 0.0,
            stuck: 0,
            sidestep_until: f64::NEG_INFINITY,
            sidestep_side: 1.0,
            left: 0.0,
        }
    }
}

fn flat(from: Vec3, to: Vec3) -> f64 {
    let (x, y) = (to.x - from.x, to.z - from.z);
    f64::from((x * x + y * y).sqrt())
}

fn rise(from: Vec3, to: Vec3) -> f64 {
    f64::from(to.y) - f64::from(from.y)
}

impl Legs {
    /// A fresh walk by a body standing at `at`.
    pub fn reset(&mut self, at: Vec3, now: f64) {
        *self = Self {
            mark: at,
            mark_at: now,
            ..Self::default()
        };
    }

    /// Whether `at` is at `goal`, and if not whether the path in hand still serves.
    pub fn step(&mut self, at: Vec3, goal: Vec3, now: f64) -> Step {
        self.left = flat(at, goal);
        if self.left < 0.45 && rise(at, goal).abs() < 1.2 {
            self.path.clear();
            return Step::Arrived;
        }
        if self.path.is_empty()
            || f64::from(self.goal.distance_to(goal)) > 1.0
            || now - self.path_at > 3.0
        {
            return Step::Ask;
        }
        Step::Keep
    }

    /// Takes the mesh's path; fewer than two points is a straight line.
    pub fn set_path(&mut self, path: &[Vec3], at: Vec3, goal: Vec3, now: f64) {
        self.path.clear();
        if path.len() < 2 {
            self.path.extend([at, goal]);
        } else {
            self.path.extend_from_slice(path);
        }
        self.corner = 1;
        self.goal = goal;
        self.path_at = now;
    }

    /// Forgets the path, so the next step asks for one.
    pub fn drop_path(&mut self) {
        self.path.clear();
    }

    /// The corner to walk at, past the ones already reached; `at` with no path.
    pub fn next_corner(&mut self, at: Vec3) -> Vec3 {
        while self.corner + 1 < self.path.len()
            && flat(at, self.path[self.corner]) < 0.4
            && rise(at, self.path[self.corner]).abs() < 0.9
        {
            self.corner += 1;
        }
        match self.path.last() {
            Some(last) => *self.path.get(self.corner).unwrap_or(last),
            None => at,
        }
    }

    /// Where the eyes go while walking at `corner`: its slope, halved, from the eye's height.
    pub fn look_point(at: Vec3, corner: Vec3, eye_y: f64) -> Vec3 {
        Vec3::new(corner.x, (eye_y + rise(at, corner) * 0.5) as f32, corner.z)
    }

    /// The move for a body at `at` facing `yaw` degrees: at `corner`, or round it while stepping
    /// aside, slowing over the last metre.
    pub fn stride(&self, at: Vec3, corner: Vec3, yaw: f64, now: f64) -> (f32, f32) {
        let mut dir = Vec3::new(corner.x - at.x, 0.0, corner.z - at.z);
        if now < self.sidestep_until && f64::from(dir.length()) > 0.01 {
            let angle = (110.0 * DEG) * self.sidestep_side;
            dir = Xform::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), angle as f32)
                .basis_xform(dir.normalized());
        }
        let (mut x, mut y) = walk(dir, yaw);
        if self.left < 1.0 {
            let slow = clampf(self.left, 0.35, 1.0) as f32;
            x *= slow;
            y *= slow;
        }
        (x, y)
    }

    /// Once a second: whether the body has hardly moved. The number of times running it was stuck
    /// before this one (0, 1 or 2; the third starts the count again), or -1 with nothing to do.
    /// Being stuck drops the path.
    pub fn stuck(&mut self, at: Vec3, now: f64, grounded: bool) -> i64 {
        if now - self.mark_at < 1.0 {
            return -1;
        }
        let still = flat(self.mark, at) < 0.3 && grounded;
        self.mark = at;
        self.mark_at = now;
        if !still {
            self.stuck = 0;
            return -1;
        }
        let before = self.stuck;
        self.path.clear();
        self.stuck = if before + 1 >= 3 { 0 } else { before + 1 };
        before
    }

    /// Steps round what is in the way until `until`, to `side` (1 or -1).
    pub fn sidestep(&mut self, until: f64, side: f64) {
        self.sidestep_until = until;
        self.sidestep_side = side;
    }
}

/// `_walk`: the move that takes a body facing `yaw` degrees along `dir`.
pub fn walk(dir: Vec3, yaw: f64) -> (f32, f32) {
    let along = Vec3::new(dir.x, 0.0, dir.z);
    if f64::from(along.length()) < 0.01 {
        return (0.0, 0.0);
    }
    let along = along.normalized();
    let turn = yaw * DEG;
    let forward = Vec3::new((-turn.sin()) as f32, 0.0, (-turn.cos()) as f32);
    let right = Vec3::new(turn.cos() as f32, 0.0, (-turn.sin()) as f32);
    let (mut x, mut y) = (along.dot(right), along.dot(forward));
    let length = (x * x + y * y).sqrt();
    if length > 1.0 {
        x /= length;
        y /= length;
    }
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn a_walk_asks_once_then_keeps_its_path_and_arrives() {
        let mut legs = Legs::default();
        let (at, goal) = (v(0.0, 0.0, 0.0), v(4.0, 0.0, 0.0));
        legs.reset(at, 0.0);
        assert_eq!(legs.step(at, goal, 0.0), Step::Ask);
        legs.set_path(&[at, v(2.0, 0.0, 0.0), goal], at, goal, 0.0);
        assert_eq!(legs.step(at, goal, 0.1), Step::Keep);
        assert_eq!(legs.next_corner(at), v(2.0, 0.0, 0.0));
        assert_eq!(legs.next_corner(v(1.8, 0.0, 0.0)), goal);
        assert_eq!(legs.step(at, goal, 3.2), Step::Ask, "an old path");
        assert_eq!(
            legs.step(at, v(6.0, 0.0, 0.0), 0.2),
            Step::Ask,
            "a new goal"
        );
        assert_eq!(legs.step(v(3.8, 0.0, 0.0), goal, 0.3), Step::Arrived);
        assert_eq!(legs.next_corner(at), at, "no path left");
    }

    #[test]
    fn no_path_is_a_straight_line() {
        let mut legs = Legs::default();
        let goal = v(0.0, 0.0, -3.0);
        legs.set_path(&[], v(0.0, 0.0, 0.0), goal, 0.0);
        assert_eq!(legs.next_corner(v(0.0, 0.0, 0.0)), goal);
    }

    #[test]
    fn the_stride_follows_the_yaw_and_slows_at_the_end() {
        let mut legs = Legs::default();
        let (at, goal) = (v(0.0, 0.0, 0.0), v(0.0, 0.0, -5.0));
        legs.step(at, goal, 0.0);
        let (x, y) = legs.stride(at, goal, 0.0, 0.0);
        assert!(x.abs() < 1e-6 && (y - 1.0).abs() < 1e-6);
        let (x, y) = legs.stride(at, goal, 90.0, 0.0);
        assert!((x - 1.0).abs() < 1e-6 && y.abs() < 1e-6);
        legs.step(v(0.0, 0.0, -4.5), goal, 0.0);
        let (_, y) = legs.stride(v(0.0, 0.0, -4.5), goal, 0.0, 0.0);
        assert!((y - 0.5).abs() < 1e-6);
        assert_eq!(walk(v(0.0, 3.0, 0.0), 0.0), (0.0, 0.0));
    }

    #[test]
    fn a_sidestep_turns_the_stride_for_its_time() {
        let mut legs = Legs::default();
        let (at, goal) = (v(0.0, 0.0, 0.0), v(0.0, 0.0, -5.0));
        legs.step(at, goal, 0.0);
        legs.sidestep(1.0, 1.0);
        assert!(legs.stride(at, goal, 0.0, 0.5).1 < 0.0);
        assert!(legs.stride(at, goal, 0.0, 1.0).1 > 0.9);
    }

    #[test]
    fn the_third_time_stuck_starts_the_count_again() {
        let mut legs = Legs::default();
        let at = v(1.0, 0.0, 1.0);
        legs.reset(at, 0.0);
        assert_eq!(legs.stuck(at, 0.5, true), -1, "too soon");
        assert_eq!(legs.stuck(at, 1.0, true), 0);
        assert_eq!(legs.stuck(at, 2.0, true), 1);
        assert_eq!(legs.stuck(at, 3.0, true), 2);
        assert_eq!(legs.stuck(at, 4.0, true), 0);
        assert_eq!(legs.stuck(at, 5.0, false), -1, "in the air");
        assert_eq!(legs.stuck(at, 6.0, true), 0);
        assert_eq!(legs.stuck(v(3.0, 0.0, 1.0), 7.0, true), -1, "it moved");
    }
}
