//! The bots' way round what stands in the bowl: the nudge past one obstacle, and the clear floor round a point.
//!
//! The numbers are the script's to the bit: vectors are `f32` and worked in the engine's order, plain numbers `f64`.

/// A point on the floor: x and z.
pub type Flat = [f32; 2];

pub(crate) fn less(a: Flat, b: Flat) -> Flat {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn dot(a: Flat, b: Flat) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn length(a: Flat) -> f32 {
    dot(a, a).sqrt()
}

/// An upright obstacle in plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub at: Flat,
    pub radius: f32,
}

impl Disc {
    fn clear_of(&self, at: Flat) -> f64 {
        f64::from(length(less(at, self.at))) - f64::from(self.radius)
    }
}

/// An axis-aligned footprint: x from, x to, z from, z to.
pub type Edges = [f64; 4];

/// What stands in a bowl of `radius`.
#[derive(Clone, Debug, Default)]
pub struct Roads {
    pub discs: Vec<Disc>,
    pub boxes: Vec<Edges>,
    pub radius: f64,
}

impl Roads {
    /// `target`, or a point beside the first disc that a bus going from `from` straight to it would pass closer than
    /// `clearance` to: on the side it already leans to, or the other when that has more room.
    #[must_use]
    pub fn round(&self, from: Flat, target: Flat, clearance: f64) -> Option<Flat> {
        let line = less(target, from);
        let distance = length(line);
        if self.discs.is_empty() || f64::from(distance) < 0.5 {
            return None;
        }
        let forward = [line[0] / distance, line[1] / distance];
        let right = [-forward[1], forward[0]];
        let mut found: Option<(usize, f32, f32)> = None;
        for (i, disc) in self.discs.iter().enumerate() {
            let to = less(disc.at, from);
            let along = dot(to, forward);
            if along <= 0.0 || along > distance {
                continue;
            }
            let offset = dot(to, right);
            if f64::from(offset.abs()) > f64::from(disc.radius) + clearance {
                continue;
            }
            if found.is_none_or(|(_, nearest, _)| along < nearest) {
                found = Some((i, along, offset));
            }
        }
        let (blocking, _, offset) = found?;
        let away: f32 = if f64::from(offset.abs()) > 0.05 && offset > 0.0 {
            -1.0
        } else {
            1.0
        };
        let preferred = self.beside(blocking, right, away, clearance);
        let other = self.beside(blocking, right, -away, clearance);
        if self.room_at(other, blocking) > self.room_at(preferred, blocking) + 0.01 {
            return Some(other);
        }
        Some(preferred)
    }

    fn beside(&self, blocking: usize, right: Flat, away: f32, clearance: f64) -> Flat {
        let disc = self.discs[blocking];
        let out = (f64::from(disc.radius) + clearance) as f32;
        [
            disc.at[0] + right[0] * away * out,
            disc.at[1] + right[1] * away * out,
        ]
    }

    /// Room at `at`, to the nearest disc but `blocking`.
    fn room_at(&self, at: Flat, blocking: usize) -> f64 {
        self.discs
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != blocking)
            .fold(f64::INFINITY, |room, (_, disc)| room.min(disc.clear_of(at)))
    }

    /// The clear floor round `at`: to the wall, a disc or a box, whichever is nearest.
    #[must_use]
    pub fn clear_at(&self, at: Flat) -> f64 {
        let wall = self.radius - f64::from(length(at));
        let nearest = self
            .discs
            .iter()
            .fold(wall, |nearest, disc| nearest.min(disc.clear_of(at)));
        self.boxes
            .iter()
            .fold(nearest, |nearest, edges| nearest.min(to_box(at, *edges)))
    }
}

/// From `at` to a footprint; zero inside it.
fn to_box(at: Flat, [x0, x1, z0, z1]: Edges) -> f64 {
    let [x, z] = at.map(f64::from);
    let dx = (x0 - x).max(x - x1).max(0.0);
    let dz = (z0 - z).max(z - z1).max(0.0);
    f64::from(length([dx as f32, dz as f32]))
}

/// The nearest of `points` (their rows as given) ahead of a bus at `at` facing the unit `forward`: at least a metre
/// ahead, nearer than `reach`, no further than `to_goal`, and within `half` of its line.
#[must_use]
pub fn ahead(
    points: impl Iterator<Item = Flat>,
    at: Flat,
    forward: Flat,
    reach: f64,
    to_goal: f64,
    half: f64,
) -> Option<usize> {
    let right = [-forward[1], forward[0]];
    let mut nearest = reach;
    let mut found = None;
    for (i, point) in points.enumerate() {
        let rel = less(point, at);
        let ahead = f64::from(dot(rel, forward));
        if ahead < 1.0 || ahead >= nearest || ahead > to_goal {
            continue;
        }
        if f64::from(dot(rel, right).abs()) > half {
            continue;
        }
        nearest = ahead;
        found = Some(i);
    }
    found
}

/// The first of the points nearest `to`.
#[must_use]
pub fn nearest(points: impl Iterator<Item = [f32; 3]>, to: [f32; 3]) -> Option<usize> {
    let mut best = f32::INFINITY;
    let mut found = None;
    for (i, p) in points.enumerate() {
        let [x, y, z] = [to[0] - p[0], to[1] - p[1], to[2] - p[2]];
        let distance = (x * x + y * y + z * z).sqrt();
        if distance < best {
            best = distance;
            found = Some(i);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bowl(discs: &[(f32, f32, f32)]) -> Roads {
        Roads {
            discs: discs
                .iter()
                .map(|&(x, z, radius)| Disc { at: [x, z], radius })
                .collect(),
            boxes: vec![[-2.5, 2.5, -30.0, -20.0]],
            radius: 40.0,
        }
    }

    #[test]
    fn a_clear_line_is_left_alone() {
        let roads = bowl(&[(10.0, 0.0, 1.0), (0.0, 25.0, 1.0), (0.0, -5.0, 1.0)]);
        assert_eq!(roads.round([0.0, 0.0], [0.0, 20.0], 3.6), None);
        assert_eq!(bowl(&[]).round([0.0, 0.0], [0.0, 20.0], 3.6), None);
        assert_eq!(roads.round([0.0, 0.0], [0.0, 0.4], 3.6), None);
    }

    #[test]
    fn a_pillar_in_the_way_is_passed_on_the_side_it_is_not_on() {
        // Going +z, right is -x: a pillar at +x lies left, so the bus goes to -x.
        let on = bowl(&[(1.0, 10.0, 1.0)]).round([0.0, 0.0], [0.0, 20.0], 3.0);
        assert_eq!(on, Some([-3.0, 10.0]));
        let on = bowl(&[(-1.0, 10.0, 1.0)]).round([0.0, 0.0], [0.0, 20.0], 3.0);
        assert_eq!(on, Some([3.0, 10.0]));
    }

    #[test]
    fn the_nearest_of_two_is_the_one_and_the_roomier_side_wins() {
        let roads = bowl(&[(0.0, 15.0, 1.0), (1.0, 10.0, 1.0), (-6.0, 10.0, 1.0)]);
        assert_eq!(roads.round([0.0, 0.0], [0.0, 20.0], 3.0), Some([5.0, 10.0]));
    }

    #[test]
    fn the_clear_floor_is_to_whatever_is_nearest() {
        let roads = bowl(&[(10.0, 0.0, 1.0)]);
        assert_eq!(roads.clear_at([4.0, 0.0]), 5.0);
        assert_eq!(roads.clear_at([-38.0, 0.0]), 2.0);
        assert_eq!(roads.clear_at([0.0, -17.0]), 3.0);
        assert_eq!(roads.clear_at([0.0, -25.0]), 0.0);
        assert!(roads.clear_at([10.0, 0.5]) < 0.0);
    }

    #[test]
    fn a_block_ahead_is_the_nearest_inside_the_lane_and_before_the_goal() {
        let look = |points: &[Flat], to_goal: f64| {
            ahead(
                points.iter().copied(),
                [0.0, 0.0],
                [0.0, 1.0],
                12.0,
                to_goal,
                4.0,
            )
        };
        assert_eq!(look(&[[0.0, 9.0], [3.9, 6.0], [4.1, 3.0]], 20.0), Some(1));
        assert_eq!(look(&[[0.0, 0.9], [0.0, 12.0], [0.0, -4.0]], 20.0), None);
        assert_eq!(look(&[[0.0, 9.0]], 8.0), None);
    }

    #[test]
    fn the_first_of_two_as_near_is_the_nearest() {
        let at = [[5.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, -3.0]];
        assert_eq!(nearest(at.into_iter(), [0.0; 3]), Some(1));
        assert_eq!(nearest(std::iter::empty(), [0.0; 3]), None);
    }
}
