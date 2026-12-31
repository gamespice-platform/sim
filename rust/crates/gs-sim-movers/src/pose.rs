//! Where a mover is for its travel, and what its box does to a body in its way, to the bit as GameSpice Map's
//! `GSMapMoverNode` poses it (its `pose_delta` stays in script for the volumes and game code that hang from a mover).

use std::f64::consts::{PI, TAU};

use gs_sim_math::{Vec3, Xform, clampf, lerp_f32, minf, orthonormalized, wrapf};

use crate::Mover;

/// Metres either side of a corner over which a tank train turns.
const TANK_TURN_M: f64 = 1.0;
/// Steps in a row a push may move a body less than half its way before the body counts as blocking the mover.
pub const BLOCK_TICKS: i64 = 3;

/// A train's path: its corners, how far along it each is, and whether it turns to face it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub corners: Vec<Vec3>,
    pub cum: Vec<f64>,
    pub turns: bool,
}

/// What a mover's travel does to it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Shape {
    /// Nothing: a record that cannot move.
    #[default]
    Still,
    /// Its direction and how far it goes that way.
    Slide(Vec3, f64),
    /// The unit axis and the degrees it opens, by the side it opens to.
    Hinge(Vec3, f64),
    /// The unit axis it spins about.
    Spin(Vec3),
    Path(Path),
}

/// One mover: its motion, its shape and the box it pushes with.
#[derive(Clone, Debug)]
pub struct Track {
    pub mover: Mover,
    pub shape: Shape,
    /// The way a hinge turns: 1, or -1 for the other side.
    pub side: f64,
    /// The pivot of a hinge or a spinner.
    pub origin: Vec3,
    /// The box at rest: its frame in the world and half extents.
    pub frame: Xform,
    pub half: Vec3,
    /// The node's own rest pose.
    pub base: Xform,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            mover: Mover::default(),
            shape: Shape::Still,
            side: 1.0,
            origin: Vec3::default(),
            frame: Xform::IDENTITY,
            half: Vec3::default(),
            base: Xform::IDENTITY,
        }
    }
}

fn moved(origin: Vec3) -> Xform {
    Xform {
        origin,
        ..Xform::IDENTITY
    }
}

/// `basis` turned about `pivot`.
fn about(pivot: Vec3, basis: Xform) -> Xform {
    Xform {
        rows: basis.rows,
        origin: pivot - basis.basis_xform(pivot),
    }
}

/// The script's `lerp_angle`: the short way round.
fn lerp_angle(from: f64, to: f64, weight: f64) -> f64 {
    let d = (to - from) % TAU;
    from + ((2.0 * d) % TAU - d) * weight
}

/// An upper bound on how far a basis stretches any vector: 1 (plus rounding) for a rotation, else its Frobenius norm.
fn stretch_of(rows: &[Vec3; 3]) -> f64 {
    let straight = orthonormalized(rows);
    if straight
        .iter()
        .zip(rows)
        .all(|(a, b)| a.is_equal_approx(*b))
    {
        return 1.0001;
    }
    rows.iter()
        .map(|r| f64::from(r.length_squared()))
        .sum::<f64>()
        .sqrt()
}

impl Path {
    fn segments(&self, ring: bool) -> usize {
        let n = self.corners.len();
        if ring { n } else { n - 1 }
    }

    /// Where segment `i` starts and ends along the path.
    fn span(&self, i: usize, length: f64) -> (f64, f64) {
        (self.cum[i], self.cum.get(i + 1).copied().unwrap_or(length))
    }

    /// The segment `s` metres along falls in.
    fn segment(&self, s: f64, m: &Mover) -> usize {
        let last = self.segments(m.ring) - 1;
        (0..last)
            .find(|&i| s <= self.span(i, m.length).1)
            .unwrap_or(last)
    }

    pub fn point(&self, s: f64, m: &Mover) -> Vec3 {
        let n = self.corners.len();
        if n < 2 {
            return self.corners.first().copied().unwrap_or_default();
        }
        let s = m.wrap(s);
        let i = self.segment(s, m);
        let (a, b) = self.span(i, m.length);
        let (p, q) = (self.corners[i], self.corners[(i + 1) % n]);
        let w = if b > a {
            clampf((s - a) / (b - a), 0.0, 1.0)
        } else {
            0.0
        };
        let w = w as f32;
        Vec3::new(
            lerp_f32(p.x, q.x, w),
            lerp_f32(p.y, q.y, w),
            lerp_f32(p.z, q.z, w),
        )
    }

    fn heading(&self, i: usize) -> f64 {
        let d = self.corners[(i + 1) % self.corners.len()] - self.corners[i];
        let (x, z) = (f64::from(d.x), f64::from(d.z));
        if x.abs() + z.abs() > 0.0001 {
            x.atan2(z)
        } else {
            0.0
        }
    }

    /// The heading `s` metres along, relative to the heading at the start.
    pub fn yaw(&self, s: f64, m: &Mover) -> f64 {
        if self.corners.len() < 2 {
            return 0.0;
        }
        let segs = self.segments(m.ring);
        let s = m.wrap(s);
        let i = self.segment(s, m);
        let (a, b) = self.span(i, m.length);
        let cur = self.heading(i);
        let half = minf(TANK_TURN_M, (b - a) * 0.5);
        let mut out = cur;
        if half > 0.0 {
            if s > b - half && (m.ring || i < segs - 1) {
                let next = self.heading((i + 1) % segs);
                out = lerp_angle(cur, next, (s - (b - half)) / (2.0 * half));
            } else if s < a + half && (m.ring || i > 0) {
                let last = self.heading((i + segs - 1) % segs);
                out = lerp_angle(last, cur, 0.5 + (s - a) / (2.0 * half));
            }
        }
        wrapf(out - self.heading(0), -PI, PI)
    }
}

impl Track {
    /// Where the box can be over the whole travel, for [`Mover::any_near`]: again when the box or the record changes.
    pub fn bound(&mut self) {
        let o = self.frame.origin;
        let m = &mut self.mover;
        m.stretch = stretch_of(&self.frame.rows);
        m.reach = f64::from(self.half.length());
        (m.centre, m.off) = match &self.shape {
            Shape::Path(_) => (o, -1.0),
            Shape::Spin(_) | Shape::Hinge(..) => {
                (self.origin, f64::from(o.distance_to(self.origin)) + 0.01)
            }
            Shape::Slide(way, distance) => {
                let travel = way.scale(*distance);
                (
                    o + travel.scale(0.5),
                    f64::from(travel.length()) * 0.5 + 0.01,
                )
            }
            Shape::Still => (o, 0.01),
        };
    }

    fn hinge(&self, axis: Vec3, degrees: f64, f: f64) -> Xform {
        let angle = degrees.to_radians() * clampf(f, 0.0, 1.0) * self.side;
        Xform::from_axis_angle(axis, angle as f32)
    }

    /// The pose for travel `f`, relative to the rest pose, in the world.
    pub fn pose(&self, f: f64) -> Xform {
        match &self.shape {
            Shape::Still => Xform::IDENTITY,
            Shape::Slide(way, distance) => moved(way.scale(*distance).scale(clampf(f, 0.0, 1.0))),
            Shape::Hinge(axis, degrees) => about(self.origin, self.hinge(*axis, *degrees, f)),
            Shape::Spin(axis) => about(self.origin, Xform::from_axis_angle(*axis, f as f32)),
            Shape::Path(path) => {
                let start = path.corners.first().copied().unwrap_or_default();
                let to = moved(path.point(f, &self.mover) - start);
                if !path.turns {
                    return to;
                }
                let yaw = path.yaw(f, &self.mover) as f32;
                to.mul(&about(start, Xform::from_axis_angle(UP, yaw)))
            }
        }
    }

    /// The node's transform for travel `f`; `None` for a record that cannot move.
    pub fn shown(&self, f: f64) -> Option<Xform> {
        let base = &self.base;
        let turned = |by: Xform| Xform {
            rows: by.mul(base).rows,
            origin: base.origin,
        };
        let slid = |by: Vec3| Xform {
            rows: base.rows,
            origin: base.origin + by,
        };
        Some(match &self.shape {
            Shape::Still => return None,
            Shape::Slide(way, distance) => slid(way.scale(*distance).scale(clampf(f, 0.0, 1.0))),
            Shape::Hinge(axis, degrees) => turned(self.hinge(*axis, *degrees, f)),
            Shape::Spin(axis) => turned(Xform::from_axis_angle(*axis, f as f32)),
            Shape::Path(path) => {
                let at = path.point(f, &self.mover);
                if !path.turns {
                    return Some(slid(at));
                }
                let start = path.corners.first().copied().unwrap_or_default();
                let yaw = path.yaw(f, &self.mover) as f32;
                moved(at)
                    .mul(&Xform::from_axis_angle(UP, yaw))
                    .mul(&moved(-start))
                    .mul(&slid(start))
            }
        })
    }
}

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// What a moving box does to one body this step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    /// Nothing.
    Clear,
    /// The body stands on its top face and goes this way with it.
    Rides(Vec3),
    /// The box is in the body, which goes this way.
    Pushes(Vec3),
}

/// One step of a moving box.
pub struct Sweep {
    step: Xform,
    into_now: Xform,
    into_before: Xform,
    into_box: Xform,
    centre_now: Vec3,
    centre_before: Vec3,
    half: Vec3,
    reach: f64,
    stretch: f64,
    ride: f64,
    pushes: bool,
}

fn squared_to(a: Vec3, b: Vec3) -> f64 {
    f64::from((a - b).length_squared())
}

impl Sweep {
    /// The step from pose `before` to pose `now`, or `None` when they are the same. A body up to `ride` metres above
    /// the top face rides (0: none does); without `pushes` a body in the way is left alone.
    pub fn new(
        track: &Track,
        before: &Xform,
        now: &Xform,
        ride: f64,
        pushes: bool,
    ) -> Option<Self> {
        let same = now
            .rows
            .iter()
            .zip(&before.rows)
            .all(|(a, b)| a.is_equal_approx(*b));
        if same && now.origin.is_equal_approx(before.origin) {
            return None;
        }
        let into_before = before.affine_inverse();
        let top = before.mul(&track.frame).basis_xform(UP);
        Some(Self {
            step: now.mul(&into_before),
            into_now: now.affine_inverse(),
            into_before,
            into_box: track.frame.affine_inverse(),
            centre_now: now.xform(track.frame.origin),
            centre_before: before.xform(track.frame.origin),
            half: track.half,
            reach: track.mover.reach,
            stretch: track.mover.stretch,
            ride: if top.y > 0.5 { ride } else { 0.0 },
            pushes,
        })
    }

    /// Whether `q`, in the box's frame, is within the box grown by `side` around and in the heights `low..high`.
    fn over(&self, q: Vec3, side: f64, low: f64, high: f64) -> bool {
        let (x, y, z) = (f64::from(q.x), f64::from(q.y), f64::from(q.z));
        x.abs() < f64::from(self.half.x) + side
            && z.abs() < f64::from(self.half.z) + side
            && y > low
            && y < high
    }

    /// What the step does to a body `h` metres tall and `r` wide with its feet at `feet`. The poses are rigid, so a
    /// body too far from the box's centre is told from its distance alone.
    pub fn touch(&self, feet: Vec3, h: f64, r: f64) -> Touch {
        let top = f64::from(self.half.y);
        if self.ride > 0.0 {
            let far = self.stretch * (self.reach + r + self.ride + 0.06);
            if squared_to(feet, self.centre_before) <= far * far {
                let q = self.into_box.xform(self.into_before.xform(feet));
                if self.over(q, r * 0.5, top - 0.05, top + self.ride) {
                    return Touch::Rides(self.step.xform(feet) - feet);
                }
            }
        }
        if !self.pushes {
            return Touch::Clear;
        }
        let far = self.stretch * (self.reach + r * 1.415 + 0.01) + h + 0.05;
        if squared_to(feet, self.centre_now) > far * far {
            return Touch::Clear;
        }
        let inside = [0.05, h * 0.5, h - 0.05].into_iter().any(|y| {
            let p = feet + Vec3::new(0.0, y as f32, 0.0);
            let q = self.into_box.xform(self.into_now.xform(p));
            self.over(q, r - 0.02, -(top - 0.02), top - 0.02)
        });
        if !inside {
            return Touch::Clear;
        }
        let mid = feet + Vec3::new(0.0, (h * 0.5) as f32, 0.0);
        Touch::Pushes(self.step.xform(mid) - mid)
    }
}

/// A body in a moving box: where its feet were, how far the last push went and how many pushes in a row moved it less
/// than half of theirs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    feet: Vec3,
    push: f64,
    pub steps: i64,
}

impl Held {
    /// The next push of a body, held since `last` or not before.
    pub fn next(last: Option<&Self>, feet: Vec3, push: Vec3) -> Self {
        let stuck = last.filter(|l| f64::from(feet.distance_to(l.feet)) < 0.5 * l.push);
        Self {
            feet,
            push: f64::from(push.length()),
            steps: stuck.map_or(0, |l| l.steps + 1),
        }
    }
}
