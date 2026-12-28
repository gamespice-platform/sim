//! A course's route: the points a stand-in runs through, the ways a fork splits into, and how far
//! along each point is.
//!
//! Points on branch 0 are shared by everyone. A run of points with other branch numbers is a fork:
//! each number is one way through, and all of them meet at the next branch-0 point.

use gs_sim_math::Vec3;

/// One point of a route.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub at: Vec3,
    pub reach: f64,
    pub jump: bool,
    pub board: bool,
    pub ride: bool,
    pub wait: bool,
    pub walk: bool,
    pub span: i64,
    pub bounce: bool,
    pub onward: bool,
    pub branch: i64,
    pub risky: bool,
}

impl Default for Point {
    fn default() -> Self {
        Point {
            at: Vec3::new(0.0, 0.0, 0.0),
            reach: 1.0,
            jump: false,
            board: false,
            ride: false,
            wait: false,
            walk: false,
            span: 1,
            bounce: false,
            onward: false,
            branch: 0,
            risky: false,
        }
    }
}

/// One way through a fork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub branch: i64,
    pub risky: bool,
}

/// A whole route with its distances worked out once.
#[derive(Clone, Debug, Default)]
pub struct Route {
    points: Vec<Point>,
    progress: Vec<f32>,
}

fn apart(a: Vec3, b: Vec3) -> f64 {
    f64::from((b - a).length())
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

impl Route {
    pub fn new(points: Vec<Point>) -> Self {
        let mut route = Route {
            points,
            progress: Vec::new(),
        };
        route.progress = route.measure();
        route
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn point(&self, index: i64) -> Option<&Point> {
        usize::try_from(index).ok().and_then(|i| self.points.get(i))
    }

    pub fn progress(&self) -> &[f32] {
        &self.progress
    }

    /// The branch a walk from `index` stays on: the point's own, or the one asked for.
    fn on_branch(&self, index: i64, branch: i64) -> i64 {
        match self.point(index) {
            Some(point) if point.branch != 0 => point.branch,
            _ => branch,
        }
    }

    /// The point closest to `at`; the first one on a tie, 0 without a route.
    pub fn nearest(&self, at: Vec3) -> i64 {
        let mut best = 0;
        let mut closest = f64::INFINITY;
        for (index, point) in self.points.iter().enumerate() {
            let away = apart(at, point.at);
            if away < closest {
                closest = away;
                best = index;
            }
        }
        best as i64
    }

    /// The point after `index` on `branch`; the route's length when there is none.
    pub fn next(&self, index: i64, branch: i64) -> i64 {
        let branch = self.on_branch(index, branch);
        let mut n = index + 1;
        while let Some(point) = self.point(n) {
            if point.branch == 0 || point.branch == branch || branch == 0 {
                return n;
            }
            n += 1;
        }
        n
    }

    /// The point before `index` on `branch`; -1 when there is none.
    pub fn prev(&self, index: i64, branch: i64) -> i64 {
        let branch = self.on_branch(index, branch);
        let mut b = index - 1;
        while let Some(point) = self.point(b) {
            if point.branch == 0 || point.branch == branch || branch == 0 {
                return b;
            }
            b -= 1;
        }
        -1
    }

    /// The ways out of the fork that starts at `index`, in route order; none when it is not a fork.
    pub fn branches(&self, index: i64) -> Vec<Way> {
        let mut ways: Vec<Way> = Vec::new();
        if self.point(index).is_none_or(|p| p.branch != 0) {
            return ways;
        }
        let mut n = index + 1;
        while let Some(point) = self.point(n) {
            if point.branch == 0 {
                break;
            }
            if !ways.iter().any(|w| w.branch == point.branch) {
                ways.push(Way {
                    branch: point.branch,
                    risky: point.risky,
                });
            }
            n += 1;
        }
        ways
    }

    /// Where a body at `at` should head: the nearest point, or the one after it once passed.
    pub fn after(&self, at: Vec3, branch: i64) -> i64 {
        let best = self.nearest(at);
        let next = self.next(best, branch);
        let (Some(here), Some(there)) = (self.point(best), self.point(next)) else {
            return best;
        };
        if flat(there.at - here.at).dot(flat(at - here.at)) > 0.0 {
            next
        } else {
            best
        }
    }

    /// How far along the whole route a body at `at` is, part legs counted.
    pub fn along(&self, at: Vec3) -> f64 {
        if self.is_empty() {
            return 0.0;
        }
        let index = self.after(at, 0);
        let start = f64::from(self.progress[index as usize]);
        let after = self.next(index, 0);
        let (Some(here), Some(there)) = (self.point(index), self.point(after)) else {
            return start;
        };
        let leg = apart(here.at, there.at).max(0.01);
        let toward = (1.0 - apart(at, there.at) / leg).clamp(-1.0, 1.0);
        start + toward * (f64::from(self.progress[after as usize]) - start)
    }

    /// Every way through a fork counts as long as its shortest, so no choice puts a runner ahead.
    fn measure(&self) -> Vec<f32> {
        let count = self.points.len();
        let mut out = vec![0.0_f32; count];
        let mut fork_from = 0;
        let mut index = 1;
        while index < count {
            if self.points[index].branch == 0 {
                let leg = apart(self.points[index - 1].at, self.points[index].at);
                out[index] = (f64::from(out[index - 1]) + leg) as f32;
                fork_from = index;
                index += 1;
                continue;
            }
            let join = (index..count)
                .find(|&i| self.points[i].branch == 0)
                .unwrap_or(count);
            let mut walked = vec![0.0_f64; join - index];
            let mut lengths: Vec<(i64, f64)> = Vec::new();
            let mut shortest = f64::INFINITY;
            for way in self.branches(fork_from as i64) {
                let mut last = self.points[fork_from].at;
                let mut total = 0.0;
                for k in index..join {
                    if self.points[k].branch == way.branch {
                        total += apart(last, self.points[k].at);
                        walked[k - index] = total;
                        last = self.points[k].at;
                    }
                }
                if join < count {
                    total += apart(last, self.points[join].at);
                }
                let length = total.max(0.01);
                shortest = shortest.min(length);
                lengths.push((way.branch, length));
            }
            let from = f64::from(out[fork_from]);
            for k in index..join {
                let branch = self.points[k].branch;
                if let Some((_, length)) = lengths.iter().find(|(b, _)| *b == branch) {
                    out[k] = (from + walked[k - index] * shortest / length) as f32;
                }
            }
            if join < count {
                out[join] = (from + shortest) as f32;
                fork_from = join;
            }
            index = join + 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, z: f32, branch: i64) -> Point {
        Point {
            at: Vec3::new(x, 0.0, z),
            branch,
            ..Point::default()
        }
    }

    /// Start, a fork with a straight way (1) and a wide way (2), then the end.
    fn forked() -> Route {
        let mut wide = at(10.0, 5.0, 2);
        wide.risky = true;
        Route::new(vec![
            at(0.0, 0.0, 0),
            at(5.0, 0.0, 1),
            wide,
            at(10.0, 0.0, 0),
        ])
    }

    #[test]
    fn a_walk_stays_on_its_branch() {
        let route = forked();
        assert_eq!(route.next(0, 1), 1);
        assert_eq!(route.next(0, 2), 2);
        assert_eq!(route.next(1, 0), 3);
        assert_eq!(route.prev(3, 2), 2);
        assert_eq!(route.prev(3, 1), 1);
        assert_eq!(route.prev(2, 0), 0);
        assert_eq!(route.prev(0, 0), -1);
        assert_eq!(route.next(3, 0), 4);
    }

    #[test]
    fn a_fork_lists_its_ways_once() {
        let route = forked();
        let ways = route.branches(0);
        assert_eq!(ways.len(), 2);
        assert!(!ways[0].risky && ways[1].risky);
        assert!(route.branches(1).is_empty());
        assert!(route.branches(3).is_empty());
    }

    #[test]
    fn both_ways_through_a_fork_are_as_long_as_the_short_one() {
        let route = forked();
        assert_eq!(route.progress()[3], 10.0);
        assert_eq!(route.progress()[1], 5.0);
        assert!(route.progress()[2] < 10.0);
    }

    #[test]
    fn a_passed_point_is_left_behind() {
        let route = Route::new(vec![at(0.0, 0.0, 0), at(10.0, 0.0, 0)]);
        assert_eq!(route.after(Vec3::new(-1.0, 0.0, 0.0), 0), 0);
        assert_eq!(route.after(Vec3::new(1.0, 0.0, 0.0), 0), 1);
        assert!(route.along(Vec3::new(5.0, 0.0, 0.0)) <= 10.0);
        assert_eq!(Route::default().along(Vec3::new(1.0, 0.0, 0.0)), 0.0);
    }
}
