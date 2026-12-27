//! GSBotBrain's `_roam` once nothing on the floor is fetched: holding the post of its goal, or
//! walking to the goal or the waypoint along the route the script was given (`_toward_route`).
//! The game answers a route and a ladder through [`Guide`]; without one, whatever needs the
//! world is left to the script with nothing changed here.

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
    /// It ends as near the goal as this body may go.
    short: bool,
}

impl Default for Road {
    fn default() -> Self {
        Self {
            goal: NOWHERE,
            corners: Vec::new(),
            rides: Vec::new(),
            next: 0,
            short: false,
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

/// A ladder's box (its corner and size) and where the ride lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ladder {
    pub pos: Vec3,
    pub size: Vec3,
    pub to: Vec3,
}

/// The game's two answers to a walk.
pub trait Guide {
    /// The corners from `from` to `to` and per corner the ride it starts (-1 none).
    /// `None` when the game has no time for it now: the walk goes on as it was and asks again.
    fn route(&mut self, from: Vec3, to: Vec3) -> Option<(Vec<Vec3>, Vec<i32>)>;
    /// Whether the last route ends short of its goal, on ground this body must not leave for it.
    fn short(&self) -> bool {
        false
    }
    /// The ladder behind a ride id; `None` when the game takes the ride itself.
    fn ladder(&mut self, ride: i32) -> Option<Ladder>;
}

/// One step along the road.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walked {
    pub dir: Vec2,
    pub passed: usize,
    /// A route was taken; `passed` counts its corners.
    pub asked: bool,
    /// The last ride reached that is no ladder, -1 for none.
    pub ride: i32,
    /// The ladder reached; the walk stopped passing corners there.
    pub ladder: Option<Ladder>,
    /// This step came to the end of a road that is short of the goal.
    pub ended: bool,
}

impl Road {
    /// Whether the road to `goal` is walked out and stops short of it: nothing nearer may be reached.
    pub fn ended(&self, goal: Vec3) -> bool {
        self.short && goal == self.goal && self.next >= self.corners.len()
    }

    /// Where it leads, the corners left and their rides (fewer when the route had fewer).
    pub fn left(&self) -> (Vec3, &[Vec3], &[i32]) {
        (
            self.goal,
            self.corners.get(self.next..).unwrap_or_default(),
            self.rides.get(self.next..).unwrap_or_default(),
        )
    }

    /// The next walk asks for a route again, whatever the goal; the corners stay until it answers.
    pub fn forget(&mut self) {
        self.goal = NOWHERE;
    }

    /// The whole of `_toward_route`. `riding`: a ladder ride is under way, which passes one
    /// corner a step at most.
    pub fn walk(&mut self, here: Vec3, goal: Vec3, riding: bool, guide: &mut impl Guide) -> Walked {
        let spent = self.next >= self.corners.len();
        let lost =
            spent && !self.ended(goal) && goal != NOWHERE && level(here, goal) >= ARRIVED_HEIGHT;
        let asked = goal != self.goal || lost;
        let mut answered = false;
        if asked {
            if let Some((corners, rides)) = guide.route(here, goal) {
                self.load(goal, corners.into_iter(), &rides);
                self.short = guide.short();
                answered = true;
            } else {
                // still on the old corners; the goal is not theirs, so the next step asks again
                self.goal = NOWHERE;
            }
        }
        let at = flat(here);
        let from = self.next;
        let mut ride = -1;
        let mut ladder = None;
        while let Some(&corner) = self.corners.get(self.next) {
            if (flat(corner) - at).length() as f64 >= CORNER {
                break;
            }
            let id = self.rides.get(self.next).copied().unwrap_or(-1);
            self.next += 1;
            if id >= 0 {
                ladder = guide.ladder(id);
                if ladder.is_none() {
                    ride = id;
                }
            }
            if riding || ladder.is_some() {
                break;
            }
        }
        Walked {
            dir: self.heading(at, goal),
            passed: self.next - from,
            asked: answered,
            ride,
            ladder,
            ended: (answered || self.next > from) && self.ended(goal),
        }
    }

    /// The flat direction from `at` to the next corner, else to `goal`; none at the end of a short road.
    fn heading(&self, at: Vec2, goal: Vec3) -> Vec2 {
        if self.ended(goal) {
            return Vec2::ZERO;
        }
        let way = flat(self.corners.get(self.next).copied().unwrap_or(goal)) - at;
        if way.length() as f64 > 0.01 {
            way.normalized()
        } else {
            Vec2::ZERO
        }
    }

    /// Takes the script's route to `goal`, reusing the buffers.
    pub fn load(&mut self, goal: Vec3, corners: impl Iterator<Item = Vec3>, rides: &[i32]) {
        // the script's copy of the same road, handed back
        self.short &= goal == self.goal;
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
        if !self.ended(goal)
            && self.next >= self.corners.len()
            && level(here, goal) >= ARRIVED_HEIGHT
        {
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
        Some((self.heading(at, goal), passed))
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

/// Whether a free bot at `here` must pick its next waypoint: it has none, or reached it.
pub fn arrived(here: Vec3, waypoint: Vec3) -> bool {
    waypoint == NOWHERE || ((flat(waypoint) - flat(here)).length() as f64) < REACHED
}

/// `_roam`'s choice for a bot at `here`: its goal's `dest` ([`NOWHERE`]: none) first, else its
/// `waypoint`. `None`, nothing changed, when the script must act.
pub fn roam(
    here: Vec3,
    dest: Vec3,
    urgent: bool,
    waypoint: Vec3,
    step: impl FnOnce(Vec3) -> Option<(Vec2, usize)>,
) -> Option<Roam> {
    let to = if dest != NOWHERE {
        let off = Vec2::of(here.x as f64 - dest.x as f64, here.z as f64 - dest.z as f64);
        if !urgent && level(here, dest) < ARRIVED_HEIGHT && (off.length() as f64) < ARRIVED {
            return Some(Roam::Hold);
        }
        dest
    } else if arrived(here, waypoint) {
        return None;
    } else {
        waypoint
    };
    let (dir, passed) = step(to)?;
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
        let mut go =
            |dest, urgent, waypoint| roam(HERE, dest, urgent, waypoint, |to| r.toward(HERE, to));
        assert_eq!(go(post, false, NOWHERE), Some(Roam::Hold));
        let walk = Some(Roam::Walk(Vec2::new(1.0, 0.0), 0));
        assert_eq!(go(post, true, NOWHERE), walk);
        // No goal: a reached or missing waypoint is picked by the script.
        assert_eq!(go(NOWHERE, false, post), None);
        assert_eq!(go(NOWHERE, false, NOWHERE), None);
    }

    /// Answers one route; ride 9 is a ladder.
    struct Map(Vec<Vec3>, Vec<i32>, usize);

    impl Guide for Map {
        fn route(&mut self, _from: Vec3, _to: Vec3) -> Option<(Vec<Vec3>, Vec<i32>)> {
            self.2 += 1;
            (!self.0.is_empty()).then(|| (self.0.clone(), self.1.clone()))
        }

        fn ladder(&mut self, ride: i32) -> Option<Ladder> {
            (ride == 9).then_some(Ladder {
                pos: HERE,
                size: FAR,
                to: FAR,
            })
        }
    }

    #[test]
    fn a_walk_asks_once_and_passes_rides_up_to_a_ladder() {
        let near = Vec3::new(0.5, 0.0, 0.0);
        let mut map = Map(vec![near, near, near, FAR], vec![-1, 4, 9], 0);
        let mut r = Road::default();
        let w = r.walk(HERE, FAR, false, &mut map);
        assert_eq!((w.passed, w.asked, w.ride), (3, true, 4));
        assert!(w.ladder.is_some());
        assert_eq!(r.left(), (FAR, &[FAR][..], &[][..]));
        let w = r.walk(HERE, FAR, false, &mut map);
        assert_eq!((w.passed, w.asked, w.ride), (0, false, -1));
        assert_eq!((w.dir, map.2), (Vec2::new(1.0, 0.0), 1));
    }

    #[test]
    fn a_route_put_off_is_asked_for_again() {
        let mut r = Road::default();
        let mut busy = Map(vec![], vec![], 0);
        let side = Vec3::new(0.0, 0.0, 5.0);
        r.walk(HERE, side, false, &mut Map(vec![side], vec![], 0));
        let w = r.walk(HERE, FAR, false, &mut busy);
        assert_eq!((w.asked, w.dir), (false, Vec2::new(0.0, 1.0)));
        assert!(!r.walk(HERE, FAR, false, &mut busy).asked);
        assert_eq!(busy.2, 2);
        let w = r.walk(HERE, FAR, false, &mut Map(vec![FAR], vec![], 0));
        assert_eq!((w.asked, w.dir), (true, Vec2::new(1.0, 0.0)));
    }

    #[test]
    fn a_rider_passes_one_corner_a_step() {
        let near = Vec3::new(0.5, 0.0, 0.0);
        let mut map = Map(vec![near, near], vec![], 0);
        let mut r = Road::default();
        assert_eq!(r.walk(HERE, FAR, true, &mut map).passed, 1);
        assert_eq!(r.walk(HERE, FAR, false, &mut map).passed, 1);
        // Walked out: a goal on this level is walked at, one above is asked for each time.
        assert_eq!(r.walk(HERE, FAR, false, &mut map).passed, 0);
        assert_eq!(map.2, 1);
        assert!(r.walk(Vec3::new(9.0, 2.0, 9.0), FAR, false, &mut map).asked);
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

    /// A map that will not lead to the goal.
    struct Barred(usize);

    impl Guide for Barred {
        fn route(&mut self, from: Vec3, _to: Vec3) -> Option<(Vec<Vec3>, Vec<i32>)> {
            self.0 += 1;
            Some((vec![from, Vec3::new(5.0, 0.0, 0.0)], vec![-1, -1]))
        }
        fn short(&self) -> bool {
            true
        }
        fn ladder(&mut self, _ride: i32) -> Option<Ladder> {
            None
        }
    }

    #[test]
    fn a_short_road_is_not_left_for_the_goal() {
        let (mut road, mut map) = (Road::default(), Barred(0));
        let goal = Vec3::new(9.0, 3.0, 0.0);
        let w = road.walk(Vec3::new(0.0, 0.0, 0.0), goal, false, &mut map);
        assert_eq!((w.dir, w.ended), (Vec2::new(1.0, 0.0), false));
        let edge = Vec3::new(5.0, 0.0, 0.0);
        let w = road.walk(edge, goal, false, &mut map);
        assert_eq!((w.dir, w.ended), (Vec2::ZERO, true));
        // it stands there, tells it once and asks no more
        let w = road.walk(edge, goal, false, &mut map);
        assert_eq!((w.dir, w.ended, map.0), (Vec2::ZERO, false, 1));
        assert_eq!(road.toward(edge, goal), Some((Vec2::ZERO, 0)));
        assert!(road.ended(goal) && !road.ended(edge));
        // the script's copy handed back is the same road
        road.load(goal, [edge].into_iter(), &[-1]);
        road.toward(edge, goal);
        assert!(road.ended(goal));
        road.load(edge, [].into_iter(), &[]);
        assert!(!road.ended(edge));
    }
}
