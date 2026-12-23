//! Hide-n-Seek's doors as a state the tick reads: game-hide-n-seek's `HsDoors` pose (`fraction`,
//! `moving`, `flips_for`, `panel_transform`, `panel_ends`, `sweeps`) and the two loops its bots run
//! over every door (`HsBots._door_detour` and `_open_door_index_near`), to the bit.
//!
//! A door's pose is a pure function of the tick and its last use, so the table holds what the map
//! document says of a door ([`Spec`], once a map) and the last use ([`Swing`], once a use); nothing
//! is written per tick. Precision follows the script: vectors `f32`, script floats `f64`.

use crate::{Spot, on_level};
use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};
use std::f64::consts::PI;

/// The engine's `CMP_EPSILON`.
const CMP_EPSILON: f64 = 0.00001;
/// Poses along its path a door's sweep is tested at, as `SWEEP_SAMPLES`.
const SWEEP_SAMPLES: i32 = 7;
/// Below this far open a door is a doorway, as the bots' `0.1`.
const AJAR: f64 = 0.1;

/// How a door opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    /// About its hinge edge.
    #[default]
    Swing,
    /// Along its own width.
    Slide,
    /// Straight up.
    Lift,
}

/// What the map document says of one door, at the document's own `f64`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spec {
    /// The shut panel's centre.
    pub at: [f64; 3],
    /// The panel's box.
    pub size: [f64; 3],
    /// Degrees about up.
    pub yaw: f64,
    /// Degrees a swinging door opens.
    pub angle: f64,
    /// Metres a sliding or lifting door travels (0: its own width or height).
    pub travel: f64,
    /// 1 hinged on the right, -1 on the left.
    pub side: f64,
    /// How it opens.
    pub motion: Motion,
    /// Whether it opens away from whoever opens it.
    pub away: bool,
}

/// A door's last use: `since` is the tick it set off, or below zero at rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swing {
    /// Which way it is, or is going.
    pub open: bool,
    /// Whether it swung the other way.
    pub flip: bool,
    /// The tick it set off.
    pub since: i64,
    /// How many ticks it takes.
    pub ticks: i64,
}

/// One door.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Door {
    /// The document's part.
    pub spec: Spec,
    /// The last use.
    pub swing: Swing,
    /// How far open it was last posed.
    pub posed: Option<f64>,
}

/// What a bot's detour is measured with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// `BODY_RADIUS`.
    pub radius: f64,
    /// A panel's foot is within this of the feet (`BODY_STEP + 0.1`).
    pub below: f64,
    /// A panel's head is over this above the feet (`BODY_CROUCH`).
    pub above: f64,
    /// How far ahead a walk is looked along (`DETOUR_LOOK`).
    pub look: f64,
}

/// The open panel across a walk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detour {
    /// Which door.
    pub index: usize,
    /// The waypoint this side of the free edge, and the one past it, at the walker's height.
    pub points: [Vec3; 2],
    /// The free edge at waist height, and how far past it must be clear for a body to pass.
    pub edge: Vec3,
    /// The end of the line that must be clear past the free edge.
    pub reach: Vec3,
    /// The end of the line across the detour's side that must be clear for a seeker.
    pub pinch: Vec3,
}

/// `Vector2`, as much of it as the bots' door loops use.
#[derive(Clone, Copy)]
struct Flat {
    x: f32,
    y: f32,
}

impl Flat {
    fn of(v: Vec3) -> Self {
        Self { x: v.x, y: v.z }
    }
    fn sub(self, o: Self) -> Self {
        Self {
            x: self.x - o.x,
            y: self.y - o.y,
        }
    }
    fn add(self, o: Self) -> Self {
        Self {
            x: self.x + o.x,
            y: self.y + o.y,
        }
    }
    fn mul(self, s: f64) -> Self {
        let s = s as f32;
        Self {
            x: self.x * s,
            y: self.y * s,
        }
    }
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y
    }
    fn length(self) -> f64 {
        f64::from(self.dot(self).sqrt())
    }
    fn normalized(self) -> Self {
        let l = self.dot(self);
        if l == 0.0 {
            return self;
        }
        let l = l.sqrt();
        Self {
            x: self.x / l,
            y: self.y / l,
        }
    }
}

fn signf(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn is_equal_approx(a: f64, b: f64) -> bool {
    if a == b {
        return true;
    }
    (a - b).abs() < maxf(CMP_EPSILON * a.abs(), CMP_EPSILON)
}

fn turned(degrees: f64, origin: Vec3) -> Xform {
    let up = Vec3::new(0.0, 1.0, 0.0);
    let turn = Xform::from_axis_angle(up, (degrees * (PI / 180.0)) as f32);
    Xform { origin, ..turn }
}

fn moved(origin: Vec3) -> Xform {
    Xform {
        origin,
        ..Xform::IDENTITY
    }
}

impl Spec {
    fn size3(&self) -> Vec3 {
        let [x, y, z] = self.size;
        Vec3::new(x as f32, y as f32, z as f32)
    }

    /// The shut panel's frame.
    fn frame(&self) -> Xform {
        let [x, y, z] = self.at;
        turned(self.yaw, Vec3::new(x as f32, y as f32, z as f32))
    }

    fn spot(&self) -> Spot {
        Spot {
            x: self.at[0],
            y: self.at[1],
            z: self.at[2],
            half: self.size[1] * 0.5,
            swing: self.motion == Motion::Swing,
        }
    }

    /// `HsDoors.flips_for`: whether the door, opened by somebody at `user`, swings the other way.
    pub fn flips_for(&self, user: Vec3) -> bool {
        if self.motion != Motion::Swing || !self.away {
            return false;
        }
        let theirs = signf(f64::from(self.frame().affine_inverse().xform(user).z));
        theirs != 0.0 && signf(self.side * self.angle) == theirs
    }

    /// `HsDoors.panel_transform` at `f` of the way open.
    pub fn panel(&self, f: f64, flip: bool) -> Xform {
        let size = self.size3();
        let frame = self.frame();
        match self.motion {
            Motion::Slide => {
                let along = if self.travel > 0.0 {
                    self.travel
                } else {
                    f64::from(size.x)
                };
                frame.mul(&moved(Vec3::new((self.side * along * f) as f32, 0.0, 0.0)))
            }
            Motion::Lift => {
                let up = if self.travel > 0.0 {
                    self.travel
                } else {
                    f64::from(size.y) - 0.08
                };
                frame.mul(&moved(Vec3::new(0.0, (up * f) as f32, 0.0)))
            }
            Motion::Swing => {
                let hinge = Vec3::new((self.side * f64::from(size.x) * 0.5) as f32, 0.0, 0.0);
                let angle = self.angle * if flip { -1.0 } else { 1.0 };
                frame
                    .mul(&moved(hinge))
                    .mul(&turned(angle * f, Vec3::default()))
                    .mul(&moved(-hinge))
            }
        }
    }

    /// `HsDoors.panel_ends`: the hinge edge and the free edge.
    pub fn ends(&self, f: f64, flip: bool) -> [Vec3; 2] {
        let half = f64::from(self.size3().x) * 0.5;
        let frame = self.panel(f, flip);
        [
            frame.xform(Vec3::new((self.side * half) as f32, 0.0, 0.0)),
            frame.xform(Vec3::new((-self.side * half) as f32, 0.0, 0.0)),
        ]
    }

    /// `HsDoors.sweeps`: whether a body at `feet` is anywhere the panel passes from `from` to
    /// `to` of the way open.
    pub fn sweeps(
        &self,
        feet: Vec3,
        radius: f64,
        height: f64,
        from: f64,
        to: f64,
        flip: bool,
    ) -> bool {
        let size = self.size3();
        let half = |s: f32| f64::from(s) * 0.5;
        let head = Vec3::new(feet.x, feet.y + height as f32, feet.z);
        (0..SWEEP_SAMPLES).any(|step| {
            let f = from + (to - from) * (f64::from(step) / f64::from(SWEEP_SAMPLES - 1));
            let inverse = self.panel(f, flip).affine_inverse();
            let bottom = inverse.xform(feet);
            let top = inverse.xform(head);
            let low = minf(f64::from(bottom.y), f64::from(top.y));
            let high = maxf(f64::from(bottom.y), f64::from(top.y));
            if high < -half(size.y) || low > half(size.y) {
                return false;
            }
            f64::from(bottom.x).abs() < half(size.x) + radius
                && f64::from(bottom.z).abs() < half(size.z) + radius
        })
    }
}

impl Swing {
    /// `HsDoors.fraction`: 0 shut, 1 open.
    pub fn fraction(&self, tick: i64) -> f64 {
        if self.since < 0 {
            return if self.open { 1.0 } else { 0.0 };
        }
        let progress = clampf((tick - self.since) as f64 / self.ticks as f64, 0.0, 1.0);
        if self.open { progress } else { 1.0 - progress }
    }

    /// `HsDoors.moving`.
    pub fn moving(&self, tick: i64) -> bool {
        self.since >= 0 && tick >= self.since && tick - self.since < self.ticks
    }
}

/// The doors `HsDoors.pose_at` would write on `tick`, into `out` (cleared first), taken as posed.
pub fn due(doors: &mut [Door], tick: i64, out: &mut Vec<i32>) {
    out.clear();
    for (index, door) in doors.iter_mut().enumerate() {
        let f = door.swing.fraction(tick);
        if door.posed.is_some_and(|posed| is_equal_approx(posed, f)) {
            continue;
        }
        door.posed = Some(f);
        out.push(index as i32);
    }
}

/// `HsBots._door_detour` up to its rays: the first open swinging panel the walk from `at` to
/// `corner` crosses, with the waypoints round its free edge and the lines that must be clear.
pub fn detour(doors: &[Door], at: Vec3, corner: Vec3, tick: i64, body: &Body) -> Option<Detour> {
    let a = Flat::of(at);
    let to = Flat::of(corner).sub(a);
    if to.length() < 0.05 {
        return None;
    }
    let b = a.add(to.normalized().mul(minf(to.length(), body.look)));
    let clear = body.radius + 0.08;
    for (index, door) in doors.iter().enumerate() {
        let spot = door.spec.spot();
        if !spot.swing || !on_level(&spot, at, body.below, body.above) {
            continue;
        }
        let off = Flat {
            x: (spot.x - f64::from(at.x)) as f32,
            y: (spot.z - f64::from(at.z)) as f32,
        };
        if off.length() > 3.5 {
            continue;
        }
        let f = door.swing.fraction(tick);
        if f < AJAR {
            continue;
        }
        let ends = door.spec.ends(f, door.swing.flip);
        let (h, e) = (Flat::of(ends[0]), Flat::of(ends[1]));
        let length = h.sub(e).length();
        if length < 0.1 {
            continue;
        }
        let span = e.sub(h);
        let along = Flat {
            x: span.x / length as f32,
            y: span.y / length as f32,
        };
        let normal = Flat {
            x: -along.y,
            y: along.x,
        };
        let side = |p: Flat| f64::from(normal.dot(p.sub(h)));
        let (side_a, side_b) = (side(a), side(b));
        let across = signf(side_a) != signf(side(Flat::of(corner)))
            && signf(side_a) != signf(side_b)
            && (side_a - side_b).abs() > 0.001;
        if !across {
            continue;
        }
        let cross = a.add(b.sub(a).mul(side_a / (side_a - side_b)));
        let on = f64::from(along.dot(cross.sub(h)));
        if !(on > 0.1 && on < length + clear) {
            continue;
        }
        let near = if side_a != 0.0 { signf(side_a) } else { 1.0 };
        let k = body.radius + 0.35;
        let lean = normal.mul(near);
        let first = e.add(along.mul(k)).add(lean.mul(0.3));
        let second = e.add(along.mul(body.radius + 0.12)).sub(lean.mul(k));
        let edge = Vec3::new(e.x, at.y, e.y) + Vec3::new(0.0, 0.6, 0.0);
        let ahead = Vec3::new(along.x, 0.0, along.y).scale(k + body.radius);
        let beside = Vec3::new(-along.y, 0.0, along.x)
            .scale(near)
            .scale(-1.0)
            .scale(body.radius * 2.0 + 0.05);
        return Some(Detour {
            index,
            points: [
                Vec3::new(first.x, at.y, first.y),
                Vec3::new(second.x, at.y, second.y),
            ],
            edge,
            reach: edge + ahead,
            pinch: edge + beside,
        });
    }
    None
}

/// `Geometry2D.get_closest_point_to_segment`.
fn closest_on_segment(p: Flat, a: Flat, b: Flat) -> Flat {
    let n = b.sub(a);
    let l2 = n.dot(n);
    if l2 < 1e-20 {
        return a;
    }
    let d = n.dot(p.sub(a)) / l2;
    if d <= 0.0 {
        a
    } else if d >= 1.0 {
        b
    } else {
        a.add(n.mul(f64::from(d)))
    }
}

/// `HsBots._open_door_index_near`: the nearest open (or opening) door whose panel is within
/// `reach` of `at`, flat, on its storey; the first of equals.
pub fn open_near(doors: &[Door], at: Vec3, reach: f64, tick: i64, body: &Body) -> Option<usize> {
    let mut best = None;
    let mut nearest = reach;
    let here = Flat::of(at);
    for (index, door) in doors.iter().enumerate() {
        let f = door.swing.fraction(tick);
        if f < AJAR || !on_level(&door.spec.spot(), at, body.below, body.above) {
            continue;
        }
        let [h, e] = door.spec.ends(f, door.swing.flip);
        let p = closest_on_segment(here, Flat::of(h), Flat::of(e));
        let d = here.sub(p).length();
        if d < nearest {
            nearest = d;
            best = Some(index);
        }
    }
    best
}

#[cfg(test)]
mod tests;
