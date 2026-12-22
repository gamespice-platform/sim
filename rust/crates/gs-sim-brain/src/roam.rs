//! GSBotBrain's `_roam` once nothing on the floor is fetched: holding the post of its goal, or
//! walking to the goal or the waypoint along the route the script was given (`_toward_route`).
//! Whatever needs the world (a route, a waypoint, a corner that starts a ride or a ladder) is
//! left to the script with nothing changed here.

use crate::memory::NOWHERE;
use crate::num::{Vec2, Vec3};

/// GSBotGoal.ARRIVED and ARRIVED_HEIGHT.
const ARRIVED: f64 = 2.0;
const ARRIVED_HEIGHT: f64 = 1.5;
/// GSBotBrainState.CORNER: a corner this near on the ground plane is passed.
const CORNER: f64 = 1.0;
/// A waypoint this near is reached.
const REACHED: f64 = 2.0;

/// The route walked: the script's `_route`, `_route_rides` and `_route_goal`, with the corners
/// passed here still in front of `next`.
#[derive(Clone, Debug, PartialEq)]
pub struct Road {
    goal: Vec3,
    corners: Vec<Vec3>,
    /// Per corner the ride it starts, -1 for none; may be shorter than `corners`.
    rides: Vec<i32>,
    next: usize,
}

impl Default for Road {
    fn default() -> Self {
        Self {
            goal: NOWHERE,
            corners: Vec::new(),
            rides: Vec::new(),
            next: 0,
        }
    }
}

fn flat(a: Vec3) -> Vec2 {
    Vec2::new(a.x, a.z)
}

/// The script's `absf(a.y - b.y)`, in its `f64`.
fn level(a: Vec3, b: Vec3) -> f64 {
    (a.y as f64 - b.y as f64).abs()
}

impl Road {
    /// Takes the script's route to `goal`, reusing the buffers.
    pub fn load(&mut self, goal: Vec3, corners: impl Iterator<Item = Vec3>, rides: &[i32]) {
        self.goal = goal;
        self.next = 0;
        self.corners.clear();
        self.corners.extend(corners);
        self.rides.clear();
        self.rides.extend_from_slice(rides);
    }

    /// `_toward_route`: the flat direction to walk from `here` to `goal` and how many corners
    /// were passed. `None`, nothing changed, when the script must ask for a route or take a ride.
    pub fn toward(&mut self, here: Vec3, goal: Vec3) -> Option<(Vec2, usize)> {
        if goal != self.goal {
            return None;
        }
        if self.next >= self.corners.len() && level(here, goal) >= ARRIVED_HEIGHT {
            return None;
        }
        let at = flat(here);
        let mut next = self.next;
        while let Some(&corner) = self.corners.get(next) {
            if (flat(corner) - at).length() as f64 >= CORNER {
                break;
            }
            if self.rides.get(next).is_some_and(|&ride| ride >= 0) {
                return None;
            }
            next += 1;
        }
        let passed = next - self.next;
        self.next = next;
        let way = flat(self.corners.get(next).copied().unwrap_or(goal)) - at;
        let dir = if way.length() as f64 > 0.01 {
            way.normalized()
        } else {
            Vec2::ZERO
        };
        Some((dir, passed))
    }
}

/// What a roaming bot does now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Roam {
    /// Stand at the goal's post.
    Hold,
    /// Walk this way, having passed so many corners.
    Walk(Vec2, usize),
}

/// `_roam`'s choice for a bot at `here`: its goal's `dest` ([`NOWHERE`]: none) first, else its
/// `waypoint`. `None`, nothing changed, when the script must act.
pub fn roam(road: &mut Road, here: Vec3, dest: Vec3, urgent: bool, waypoint: Vec3) -> Option<Roam> {
    let to = if dest != NOWHERE {
        let off = Vec2::of(here.x as f64 - dest.x as f64, here.z as f64 - dest.z as f64);
        if !urgent && level(here, dest) < ARRIVED_HEIGHT && (off.length() as f64) < ARRIVED {
            return Some(Roam::Hold);
        }
        dest
    } else if waypoint == NOWHERE || ((flat(waypoint) - flat(here)).length() as f64) < REACHED {
        return None;
    } else {
        waypoint
    };
    let (dir, passed) = road.toward(here, to)?;
    Some(Roam::Walk(dir, passed))
}

/// `_nearest_enemy`: the nearest living enemy of `me` (id, team) to `here` among the bodies, the
/// first of equals, or [`NOWHERE`]. Team 0 is everybody's enemy.
pub fn nearest_enemy(
    me: (i64, i64),
    here: Vec3,
    bodies: impl Iterator<Item = (i64, i64, bool, Vec3)>,
) -> Vec3 {
    let mut best = (f32::INFINITY, NOWHERE);
    for (id, team, alive, at) in bodies {
        if !alive || id == me.0 || (me.1 != 0 && team != 0 && team == me.1) {
            continue;
        }
        let d = at.distance_to(here);
        if d < best.0 {
            best = (d, at);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Vec3 = Vec3::new(0.0, 0.0, 0.0);
    const FAR: Vec3 = Vec3::new(10.0, 0.0, 0.0);

    fn road(rides: &[i32]) -> Road {
        let mut r = Road::default();
        let corners = [Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 0.0, 5.0)];
        r.load(FAR, corners.into_iter(), rides);
        r
    }

    #[test]
    fn a_near_corner_is_passed_once() {
        let mut r = road(&[-1, -1]);
        let south = Vec2::new(0.0, 1.0);
        assert_eq!(r.toward(HERE, FAR), Some((south, 1)));
        assert_eq!(r.toward(HERE, FAR), Some((south, 0)));
    }

    #[test]
    fn a_ride_or_another_goal_is_the_scripts() {
        let mut r = road(&[4, -1]);
        let was = r.clone();
        assert_eq!(r.toward(HERE, FAR), None);
        assert_eq!(r.toward(HERE, HERE), None);
        assert_eq!(r, was);
    }

    #[test]
    fn a_walked_out_route_on_another_level_is_asked_again() {
        let mut r = Road::default();
        r.load(FAR, std::iter::empty(), &[]);
        assert_eq!(r.toward(HERE, FAR), Some((Vec2::new(1.0, 0.0), 0)));
        assert_eq!(r.toward(Vec3::new(0.0, 1.5, 0.0), FAR), None);
    }

    #[test]
    fn a_post_is_held_unless_urgent() {
        let mut r = Road::default();
        let post = Vec3::new(1.0, 0.0, 0.0);
        r.load(post, std::iter::empty(), &[]);
        assert_eq!(roam(&mut r, HERE, post, false, NOWHERE), Some(Roam::Hold));
        let walk = Some(Roam::Walk(Vec2::new(1.0, 0.0), 0));
        assert_eq!(roam(&mut r, HERE, post, true, NOWHERE), walk);
        // No goal: a reached or missing waypoint is picked by the script.
        assert_eq!(roam(&mut r, HERE, NOWHERE, false, post), None);
        assert_eq!(roam(&mut r, HERE, NOWHERE, false, NOWHERE), None);
    }

    #[test]
    fn the_nearest_living_enemy_is_hunted() {
        let near = Vec3::new(1.0, 0.0, 0.0);
        let bodies = [
            (1, 1, true, HERE),
            (2, 1, true, near),
            (3, 2, false, near),
            (4, 2, true, FAR),
        ];
        let hunt = |me| nearest_enemy(me, HERE, bodies.into_iter());
        assert_eq!(hunt((1, 1)), FAR);
        assert_eq!(hunt((1, 0)), near);
        assert_eq!(nearest_enemy((1, 1), HERE, std::iter::empty()), NOWHERE);
    }
}
