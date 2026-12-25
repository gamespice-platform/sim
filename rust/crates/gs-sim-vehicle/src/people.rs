//! People on foot around vehicles: who a moving hull runs over (`GSVehicleRunOver.step`) and a bot's walk to a point
//! over a path (`GSVehicleWalker.next`). The scripts are the spec; the arithmetic is rounded as they round it.

use gs_sim_math::{Vec3, Xform};

/// A walk is searched again this often, seconds.
pub const REPATH: f64 = 3.0;
/// And this soon after a search that answered nothing.
pub const RETRY: f64 = 0.1;
/// A corner is reached this close, flat metres.
pub const REACHED: f64 = 0.8;
/// And this close in height.
pub const REACHED_HEIGHT: f64 = 1.5;
/// A goal that moved this far is searched again.
pub const MOVED: f64 = 4.0;

/// One vehicle's sweep over the people on foot.
#[derive(Clone, Copy, Debug)]
pub struct Sweep {
    /// The body's world transform, inverted.
    pub inverse: Xform,
    pub velocity: Vec3,
    pub hull_position: Vec3,
    pub hull_size: Vec3,
    /// The hull's middle in the world.
    pub middle: Vec3,
    pub min_speed: f64,
    pub radius: f64,
    pub height: f64,
    pub roof: f64,
}

impl Sweep {
    /// Calls `consider` with the index and feet of every person inside the swept hull; the caller checks the
    /// cooldown and then [`Sweep::driving_at`], in the script's order.
    pub fn run(
        &self,
        delta: f64,
        feet: impl Iterator<Item = Vec3>,
        mut consider: impl FnMut(usize, Vec3),
    ) {
        // `AABB.merge` with the hull swept back over the tick, then `grow`.
        let back = self.inverse.basis_xform(self.velocity.scale(-delta));
        let end = self.hull_position + self.hull_size;
        let moved = self.hull_position + back;
        let moved_end = moved + self.hull_size;
        let low = Vec3::new(
            self.hull_position.x.min(moved.x),
            self.hull_position.y.min(moved.y),
            self.hull_position.z.min(moved.z),
        );
        let high = Vec3::new(
            end.x.max(moved_end.x),
            end.y.max(moved_end.y),
            end.z.max(moved_end.z),
        );
        let r = self.radius as f32;
        let box_position = low - Vec3::new(r, r, r);
        let size = high - low;
        let twice = 2.0f32 * r;
        let box_end = box_position + (size + Vec3::new(twice, twice, twice));
        let top = f64::from(end.y) - self.roof;
        let bottom = f64::from(self.hull_position.y);
        for (i, foot) in feet.enumerate() {
            let at = self.inverse.xform(foot);
            if f64::from(at.y) > top || f64::from(at.y) + self.height < bottom {
                continue;
            }
            if at.x < box_position.x
                || at.x > box_end.x
                || at.z < box_position.z
                || at.z > box_end.z
            {
                continue;
            }
            consider(i, foot);
        }
    }

    /// Whether the vehicle is driving at `foot` fast enough to hurt.
    pub fn driving_at(&self, foot: Vec3) -> bool {
        let mut towards = foot - self.middle;
        towards.y = 0.0;
        let flat = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
        !(flat.dot(towards) <= 0.0
            || f64::from(flat.length_squared()) < self.min_speed * self.min_speed)
    }
}

/// One bot's walk: the corners of the last search and how far along them it is.
#[derive(Clone, Debug)]
pub struct Walk {
    pub points: Vec<Vec3>,
    pub index: usize,
    pub wait: f64,
    pub goal: Vec3,
}

impl Default for Walk {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            index: 0,
            wait: 0.0,
            goal: Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
        }
    }
}

impl Walk {
    /// Counts `delta` down; true when the script would search again (given a path function).
    pub fn tick(&mut self, to: Vec3, delta: f64) -> bool {
        self.wait -= delta;
        let finite = self.goal.x.is_finite() && self.goal.y.is_finite() && self.goal.z.is_finite();
        let moved = !finite || f64::from((to - self.goal).length_squared()) > MOVED * MOVED;
        self.wait <= 0.0 || (moved && self.wait < REPATH - 0.5)
    }

    /// Takes a search's answer: the corners, or `None` when the host had no time for it.
    pub fn found(&mut self, to: Vec3, points: Option<Vec<Vec3>>) {
        match points {
            Some(points) => {
                self.points = points;
                self.index = 0;
                self.wait = REPATH;
                self.goal = to;
            }
            None => self.wait = RETRY,
        }
    }

    /// Where to walk now: the next corner not yet reached, else `to`.
    pub fn ahead(&mut self, from: Vec3, to: Vec3) -> Vec3 {
        while self.index < self.points.len() && is_at(from, self.points[self.index]) {
            self.index += 1;
        }
        self.points.get(self.index).copied().unwrap_or(to)
    }
}

fn is_at(from: Vec3, corner: Vec3) -> bool {
    let (dx, dz) = (from.x - corner.x, from.z - corner.z);
    (f64::from(from.y) - f64::from(corner.y)).abs() < REACHED_HEIGHT
        && f64::from(dx * dx + dz * dz) < REACHED * REACHED
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep() -> Sweep {
        Sweep {
            inverse: Xform::IDENTITY,
            velocity: Vec3::new(0.0, 0.0, -15.0),
            hull_position: Vec3::new(-1.0, 0.0, -2.0),
            hull_size: Vec3::new(2.0, 2.0, 4.0),
            middle: Vec3::default(),
            min_speed: 4.0,
            radius: 0.35,
            height: 1.8,
            roof: 0.4,
        }
    }

    fn hits(s: &Sweep, feet: &[Vec3]) -> Vec<usize> {
        let mut out = Vec::new();
        s.run(0.016, feet.iter().copied(), |i, foot| {
            if s.driving_at(foot) {
                out.push(i);
            }
        });
        out
    }

    #[test]
    fn hits_the_front_and_not_the_back_or_the_roof() {
        let feet = [
            Vec3::new(0.0, 0.0, -2.1),
            Vec3::new(0.0, 0.0, 2.1),
            Vec3::new(0.0, 2.0, -1.8),
        ];
        assert_eq!(hits(&sweep(), &feet), [0]);
        let mut slow = sweep();
        slow.velocity.z = -3.0;
        assert!(hits(&slow, &feet).is_empty());
    }

    #[test]
    fn a_walk_takes_corners_in_turn() {
        let mut walk = Walk::default();
        let goal = Vec3::new(0.0, 0.0, 5.0);
        assert!(walk.tick(goal, 0.0));
        walk.found(goal, Some(vec![Vec3::default(), Vec3::new(5.0, 0.0, 0.0)]));
        assert_eq!(walk.ahead(Vec3::default(), goal), Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(walk.ahead(Vec3::new(4.6, 0.0, 0.0), goal), goal);
        assert!(!walk.tick(goal, 0.1));
    }
}
