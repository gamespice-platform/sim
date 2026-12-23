//! Which of a box map's props a point is on, and which are near it: gs-map's
//! `GSMapPropQuery.containing` with gs-props' `GSPropPieces.contains`, and a game's nearest point on
//! a prop's box, to the bit. A hull's planes are built once, on the first point inside its box.

use gs_sim_math::{Vec3, Xform, clampf};
use std::cell::OnceCell;

/// A plane as the engine keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f32,
}

impl Plane {
    /// `Plane(a, b, c)`, clockwise.
    fn through(a: Vec3, b: Vec3, c: Vec3) -> Self {
        let normal = (a - c).cross(a - b).normalized();
        Self {
            normal,
            d: normal.dot(a),
        }
    }

    /// `distance_to`.
    pub fn distance_to(&self, p: Vec3) -> f64 {
        f64::from(self.normal.dot(p) - self.d)
    }
}

/// `GSPropPieces.planes`: every outward face plane of the hull round `points`, once each.
pub fn planes(points: &[Vec3]) -> Vec<Plane> {
    let mut out: Vec<Plane> = Vec::new();
    let n = points.len();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let mut plane = Plane::through(points[i], points[j], points[k]);
                let m = plane.normal;
                if m == Vec3::default() || !(m.x.is_finite() && m.y.is_finite() && m.z.is_finite())
                {
                    continue;
                }
                let (mut above, mut below) = (false, false);
                for p in points {
                    let d = plane.distance_to(*p);
                    above |= d > 0.0005;
                    below |= d < -0.0005;
                    if above && below {
                        break;
                    }
                }
                if above && below {
                    continue;
                }
                if above {
                    plane = Plane {
                        normal: -m,
                        d: -plane.d,
                    };
                }
                let seen = out.iter().any(|q| {
                    f64::from(q.normal.dot(plane.normal)) > 0.9999
                        && (f64::from(q.d) - f64::from(plane.d)).abs() < 0.001
                });
                if !seen {
                    out.push(plane);
                }
            }
        }
    }
    out
}

/// One convex piece of a prop, in the prop's frame.
#[derive(Clone, Debug, Default)]
pub struct Piece {
    points: Vec<Vec3>,
    position: Vec3,
    size: Vec3,
    planes: OnceCell<Vec<Plane>>,
}

impl Piece {
    pub fn new(points: Vec<Vec3>) -> Self {
        let mut position = points.first().copied().unwrap_or_default();
        let mut size = Vec3::default();
        for p in &points {
            // AABB.expand
            let end = position + size;
            let begin = Vec3::new(
                position.x.min(p.x),
                position.y.min(p.y),
                position.z.min(p.z),
            );
            let end = Vec3::new(end.x.max(p.x), end.y.max(p.y), end.z.max(p.z));
            position = begin;
            size = end - begin;
        }
        Self {
            points,
            position,
            size,
            planes: OnceCell::new(),
        }
    }

    /// `_inside_hull`.
    pub fn contains(&self, point: Vec3, margin: f64) -> bool {
        let by = margin as f32;
        let within = |p: f32, position: f32, size: f32| {
            let (low, long) = (position - by, size + 2.0 * by);
            !(p < low || p > low + long)
        };
        within(point.x, self.position.x, self.size.x)
            && within(point.y, self.position.y, self.size.y)
            && within(point.z, self.position.z, self.size.z)
            && self
                .planes
                .get_or_init(|| planes(&self.points))
                .iter()
                .all(|plane| {
                    // As the script refuses: only a distance over the margin puts it outside.
                    let outside = plane.distance_to(point) > margin;
                    !outside
                })
    }
}

/// One placed prop.
#[derive(Clone, Debug)]
struct Prop {
    frame: Xform,
    inverse: Xform,
    size: Vec3,
    kind: usize,
}

/// A map's props, by index.
#[derive(Clone, Debug, Default)]
pub struct PropBoxes {
    kinds: Vec<Vec<Piece>>,
    props: Vec<Prop>,
}

impl PropBoxes {
    pub fn clear(&mut self) {
        self.kinds.clear();
        self.props.clear();
    }

    pub fn len(&self) -> usize {
        self.props.len()
    }

    pub fn is_empty(&self) -> bool {
        self.props.is_empty()
    }

    /// Adds a kind of prop with its pieces (none: its box); the number [`Self::add`] takes.
    pub fn add_kind(&mut self, pieces: Vec<Piece>) -> usize {
        self.kinds.push(pieces);
        self.kinds.len() - 1
    }

    /// Adds the next prop.
    pub fn add(&mut self, frame: Xform, size: Vec3, kind: usize) {
        self.props.push(Prop {
            inverse: frame.affine_inverse(),
            frame,
            size,
            kind,
        });
    }

    /// The first prop from index `from` on whose pieces (or box) hold `point`, within `margin`.
    pub fn containing(&self, point: Vec3, margin: f64, from: usize) -> Option<usize> {
        let near = margin as f32;
        (from..self.props.len()).find(|index| {
            let prop = &self.props[*index];
            let local = prop.inverse.xform(point);
            let pieces = self.kinds.get(prop.kind).map_or(&[][..], Vec::as_slice);
            if !pieces.is_empty() {
                return pieces.iter().any(|piece| piece.contains(local, margin));
            }
            let half = |size: f32| f64::from(size * 0.5 + near);
            let y = f64::from(local.y);
            f64::from(local.x).abs() <= half(prop.size.x)
                && y >= -margin
                && y <= f64::from(prop.size.y) + margin
                && f64::from(local.z).abs() <= half(prop.size.z)
        })
    }

    /// The nearest point to `point` on prop `index`'s box; `point` with no such prop.
    pub fn nearest(&self, index: usize, point: Vec3) -> Vec3 {
        let Some(prop) = self.props.get(index) else {
            return point;
        };
        let local = prop.inverse.xform(point);
        let clamp = |v: f32, low: f32, high: f32| {
            clampf(f64::from(v), f64::from(low), f64::from(high)) as f32
        };
        let (x, z) = (prop.size.x * 0.5, prop.size.z * 0.5);
        prop.frame.xform(Vec3::new(
            clamp(local.x, -x, x),
            clamp(local.y, 0.0, prop.size.y),
            clamp(local.z, -z, z),
        ))
    }

    /// Every prop whose box comes within `radius` of `point`, nearest first (the lower index on a tie).
    pub fn near(&self, point: Vec3, radius: f64) -> Vec<i32> {
        let mut found: Vec<(f32, i32)> = (0..self.props.len())
            .map(|i| (self.nearest(i, point).distance_to(point), i as i32))
            .filter(|(d, _)| f64::from(*d) <= radius)
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.into_iter().map(|(_, i)| i).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn at(x: f32) -> Xform {
        Xform {
            origin: v(x, 0.0, 0.0),
            ..Xform::IDENTITY
        }
    }

    fn cube() -> Vec<Vec3> {
        (0..8)
            .map(|i| v((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32))
            .collect()
    }

    #[test]
    fn a_cube_has_six_outward_planes() {
        let faces = planes(&cube());
        assert_eq!(faces.len(), 6);
        let middle = v(0.5, 0.5, 0.5);
        assert!(faces.iter().all(|f| f.distance_to(middle) < -0.4));
    }

    #[test]
    fn a_hull_is_tighter_than_its_box() {
        let wedge = Piece::new(vec![
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(0.0, 1.0, 0.0),
            v(0.0, 0.0, 1.0),
        ]);
        assert!(wedge.contains(v(0.1, 0.1, 0.1), 0.0));
        assert!(!wedge.contains(v(0.9, 0.9, 0.9), 0.06));
        assert!(wedge.contains(v(-0.05, 0.1, 0.1), 0.06));
        assert!(!wedge.contains(v(-0.07, 0.1, 0.1), 0.06));
    }

    #[test]
    fn the_search_goes_on_from_an_index() {
        let mut table = PropBoxes::default();
        let boxed = table.add_kind(Vec::new());
        let hull = table.add_kind(vec![Piece::new(cube())]);
        table.add(at(0.0), v(1.0, 1.0, 1.0), boxed);
        table.add(at(0.0), v(1.0, 1.0, 1.0), hull);
        table.add(at(5.0), v(1.0, 1.0, 1.0), boxed);
        let p = v(0.2, 0.5, 0.2);
        assert_eq!(table.containing(p, 0.06, 0), Some(0));
        assert_eq!(table.containing(p, 0.06, 1), Some(1));
        assert_eq!(table.containing(p, 0.06, 2), None);
        assert_eq!(table.containing(v(5.55, 0.0, 0.0), 0.06, 0), Some(2));
        assert_eq!(table.containing(v(5.57, 0.0, 0.0), 0.06, 0), None);
    }

    #[test]
    fn near_lists_the_nearest_first() {
        let mut table = PropBoxes::default();
        let boxed = table.add_kind(Vec::new());
        for x in [4.0, 1.0, 9.0] {
            table.add(at(x), v(1.0, 1.0, 1.0), boxed);
        }
        assert_eq!(table.near(v(0.0, 0.0, 0.0), 4.0), vec![1, 0]);
        assert_eq!(table.nearest(1, v(0.0, 0.0, 0.0)), v(0.5, 0.0, 0.0));
    }
}
