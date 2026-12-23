//! A course whose traps are pure functions of the tick and the tick each was pressed on, to the bit of the script it
//! replaces (game-deathrun's `lethal_at`, `push_at`, `carry`, `trap_running`, `route_progress`). Geometry is written
//! once a course; the presses come with every question, so nothing here can go stale between two of them.
//! A vector's arithmetic is `f32` in the engine's order; a component the script reads widens to `f64`.

use gs_sim_math::{Vec3, Xform, clampf, maxf};

#[cfg(test)]
mod tests;

pub const PLAYER_RADIUS: f64 = 0.35;
pub const PLAYER_HEIGHT: f64 = 1.8;
pub const PLAYER_CROUCHED: f64 = 0.9;
/// Killed by the course itself (a pit, a pool), not by a trap.
pub const KILLED_BY_COURSE: i32 = -2;
pub const NOTHING: i32 = -1;
/// How far over the feet a body is asked for a trap's reach.
const REACH_LIFT: f32 = 0.5;

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const ZERO: Vec3 = Vec3::new(0.0, 0.0, 0.0);

/// A trap's timeline in seconds from its press. A negative `hold` stays out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    pub delay: f64,
    pub out: f64,
    pub hold: f64,
    pub back: f64,
}

/// A part's turn about `pivot`: `degrees` at full extension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub axis: Vec3,
    pub pivot: Vec3,
    pub degrees: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub rest: Xform,
    pub size: Vec3,
    /// Degrees a second about the part's own up while the trap runs.
    pub spin: f64,
    pub turn: Option<Turn>,
    pub shift: Vec3,
    /// Metres a second given to a body inside while the trap is at least half out.
    pub push: Vec3,
    pub lethal: bool,
    /// Lethal only while the trap is at least half out.
    pub switched: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trap {
    pub timing: Timing,
    /// The box a trap reaches, as corner and size.
    pub zone: (Vec3, Vec3),
    pub parts: Vec<Part>,
}

/// A piece that moves all the time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mover {
    Slide {
        yaw: Xform,
        from: Vec3,
        to: Vec3,
        period: f64,
        phase: f64,
    },
    Turntable {
        yaw: Xform,
        at: Vec3,
        speed: f64,
        phase: f64,
    },
}

/// The presses of a course (the tick each trap was pressed on, or negative) and its tick rate.
#[derive(Clone, Copy, Debug)]
pub struct Presses<'a> {
    pub fired: &'a [i32],
    pub rate: i64,
}

/// A body asked about: its feet, and whether it is crouched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub feet: Vec3,
    pub crouched: bool,
}

/// What a body stands in this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// A trap's index, [`KILLED_BY_COURSE`] or [`NOTHING`].
    pub lethal: i32,
    /// The first running trap whose reach holds it, or [`NOTHING`].
    pub reach: i32,
}

fn deg_to_rad(d: f64) -> f64 {
    d * (std::f64::consts::PI / 180.0)
}

/// The engine's `smoothstep(0, 1, x)`.
fn ease(x: f64) -> f64 {
    let s = clampf(x, 0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

fn lerp(from: Vec3, to: Vec3, weight: f64) -> Vec3 {
    from + (to - from).scale(weight)
}

fn turned(axis: Vec3, degrees: f64) -> Xform {
    Xform::from_axis_angle(axis, deg_to_rad(degrees) as f32)
}

impl Timing {
    /// How far out a trap is, 0 at rest and 1 at full, `seconds` after its press.
    pub fn extension(&self, seconds: f64) -> f64 {
        if seconds < 0.0 {
            return 0.0;
        }
        let mut t = seconds - self.delay;
        if t <= 0.0 {
            return 0.0;
        }
        if t < self.out {
            return ease(t / maxf(self.out, 0.0001));
        }
        t -= self.out;
        if self.hold < 0.0 || t < self.hold {
            return 1.0;
        }
        t -= self.hold;
        if t < self.back {
            return 1.0 - ease(t / maxf(self.back, 0.0001));
        }
        0.0
    }

    /// Seconds from the press until the parts are home; infinite for a trap that stays out.
    pub fn duration(&self) -> f64 {
        if self.hold < 0.0 {
            return f64::INFINITY;
        }
        self.delay + self.out + self.hold + self.back
    }

    /// Seconds the parts have been running, `since` seconds after the press.
    pub fn running(&self, since: f64) -> f64 {
        if since < 0.0 {
            return 0.0;
        }
        clampf(since - self.delay, 0.0, self.duration() - self.delay)
    }
}

impl Part {
    /// Where the part is at extension `e`, `running` seconds into the run.
    pub fn frame(&self, e: f64, running: f64) -> Xform {
        let mut at = self.rest;
        if self.spin.abs() >= 0.00001 && running > 0.0 {
            // The product of two bases, with this part's own origin kept.
            let origin = at.origin;
            at = at.mul(&turned(UP, self.spin * running));
            at.origin = origin;
        }
        if let Some(turn) = self.turn {
            let mut rotation = turned(turn.axis, turn.degrees * e);
            rotation.origin = turn.pivot - rotation.basis_xform(turn.pivot);
            at = rotation.mul(&at);
        }
        at.origin = at.origin + self.shift.scale(e);
        at
    }
}

impl Mover {
    pub fn frame(&self, t: f64) -> Xform {
        match *self {
            Self::Slide {
                yaw,
                from,
                to,
                period,
                phase,
            } => {
                let cycle = t / period + phase;
                let weight = 0.5 - 0.5 * (std::f64::consts::TAU * cycle).cos();
                Xform {
                    rows: yaw.rows,
                    origin: lerp(from, to, weight),
                }
            }
            Self::Turntable {
                yaw,
                at,
                speed,
                phase,
            } => Xform {
                rows: yaw.mul(&turned(UP, phase + speed * t)).rows,
                origin: at,
            },
        }
    }
}

impl Presses<'_> {
    pub fn hertz(&self) -> f64 {
        self.rate.max(1) as f64
    }

    fn pressed(&self, trap: usize) -> Option<i32> {
        self.fired.get(trap).copied().filter(|tick| *tick >= 0)
    }

    /// Seconds from trap `trap`'s press to `seconds`, or -1 when it was not pressed.
    pub fn since(&self, trap: usize, seconds: f64) -> f64 {
        match self.pressed(trap) {
            Some(tick) => seconds - f64::from(tick) / self.hertz(),
            None => -1.0,
        }
    }
}

/// A box ready to be asked: the inverse of its frame, and half its size.
#[derive(Clone, Copy, Debug)]
struct Hot {
    inverse: Xform,
    half: Vec3,
}

impl Hot {
    fn new(frame: &Xform, size: Vec3) -> Self {
        Self {
            inverse: frame.affine_inverse(),
            half: size.scale(0.5),
        }
    }

    /// Whether a capsule between two sphere centres touches the box, by the script's five samples of its axis.
    fn touches(&self, bottom: Vec3, top: Vec3) -> bool {
        (0..5).any(|step| {
            let local = self.inverse.xform(lerp(bottom, top, f64::from(step) / 4.0));
            let near =
                |v: f32, half: f32| clampf(f64::from(v), f64::from(-half), f64::from(half)) as f32;
            let clamped = Vec3::new(
                near(local.x, self.half.x),
                near(local.y, self.half.y),
                near(local.z, self.half.z),
            );
            f64::from(local.distance_to(clamped)) <= PLAYER_RADIUS
        })
    }

    fn holds(&self, point: Vec3) -> bool {
        let local = self.inverse.xform(point);
        local.x.abs() <= self.half.x && local.y.abs() <= self.half.y && local.z.abs() <= self.half.z
    }
}

fn zone_holds((low, size): (Vec3, Vec3), point: Vec3) -> bool {
    let high = low + size;
    !(point.x < low.x
        || point.y < low.y
        || point.z < low.z
        || point.x > high.x
        || point.y > high.y
        || point.z > high.z)
}

fn height(crouched: bool) -> f64 {
    if crouched {
        PLAYER_CROUCHED
    } else {
        PLAYER_HEIGHT
    }
}

fn between(before: &Xform, after: &Xform, at: Vec3) -> Vec3 {
    after.mul(&before.affine_inverse()).xform(at) - at
}

/// A course's traps, kill boxes, always-moving pieces and route, each in document order.
#[derive(Clone, Debug, Default)]
pub struct Course {
    pub traps: Vec<Trap>,
    pub movers: Vec<Mover>,
    pub route: Vec<Vec3>,
    kills: Vec<Hot>,
}

impl Course {
    pub fn add_kill(&mut self, frame: &Xform, size: Vec3) {
        self.kills.push(Hot::new(frame, size));
    }

    pub fn kill_count(&self) -> usize {
        self.kills.len()
    }

    /// What every body stands in on `tick`. A trap's parts are placed once, however many bodies there are.
    pub fn watch(&self, bodies: &[Body], tick: i64, presses: Presses) -> Vec<Verdict> {
        let seconds = tick as f64 / presses.hertz();
        let mut lethal: Vec<(i32, Hot)> = Vec::new();
        let mut running: Vec<(i32, (Vec3, Vec3))> = Vec::new();
        for (index, trap) in self.traps.iter().enumerate() {
            let Some(pressed) = presses.pressed(index) else {
                continue;
            };
            // The script's own subtraction: whole ticks here, seconds for the extension.
            if (tick - i64::from(pressed)) as f64 / presses.hertz() < trap.timing.duration() {
                running.push((index as i32, trap.zone));
            }
            let since = presses.since(index, seconds);
            let e = trap.timing.extension(since);
            if e <= 0.0 {
                continue;
            }
            let run = trap.timing.running(since);
            for part in &trap.parts {
                if part.lethal && !(part.switched && e < 0.5) {
                    lethal.push((index as i32, Hot::new(&part.frame(e, run), part.size)));
                }
            }
        }
        bodies
            .iter()
            .map(|body| {
                let top =
                    body.feet + Vec3::new(0.0, (height(body.crouched) - PLAYER_RADIUS) as f32, 0.0);
                let bottom = body.feet + Vec3::new(0.0, PLAYER_RADIUS as f32, 0.0);
                let trap = lethal.iter().find(|(_, hot)| hot.touches(bottom, top));
                let lethal = match trap {
                    Some((index, _)) => *index,
                    None if self.kills.iter().any(|hot| hot.touches(bottom, top)) => {
                        KILLED_BY_COURSE
                    }
                    None => NOTHING,
                };
                let middle = body.feet + Vec3::new(0.0, REACH_LIFT, 0.0);
                let reach = running
                    .iter()
                    .find(|(_, zone)| zone_holds(*zone, middle))
                    .map_or(NOTHING, |(index, _)| *index);
                Verdict { lethal, reach }
            })
            .collect()
    }

    /// How far the running push zones move `body` during `tick`.
    pub fn push(&self, body: Body, tick: i64, presses: Presses) -> Vec3 {
        let dt = 1.0 / presses.hertz();
        let t = tick as f64 * dt;
        let middle = body.feet + Vec3::new(0.0, (height(body.crouched) * 0.5) as f32, 0.0);
        let mut total = ZERO;
        for (index, trap) in self.traps.iter().enumerate() {
            if presses.pressed(index).is_none() {
                continue;
            }
            let since = presses.since(index, t);
            let e = trap.timing.extension(since);
            if e < 0.5 {
                continue;
            }
            let run = trap.timing.running(since);
            for part in trap.parts.iter().filter(|part| part.push != ZERO) {
                if Hot::new(&part.frame(e, run), part.size).holds(middle) {
                    total = total + part.push.scale(dt);
                }
            }
        }
        total
    }

    /// How far a trap's part moves a point standing on it between `tick` and the next.
    pub fn carry_part(
        &self,
        trap: usize,
        part: usize,
        at: Vec3,
        tick: i64,
        presses: Presses,
    ) -> Vec3 {
        let Some((timing, part)) = self
            .traps
            .get(trap)
            .and_then(|t| Some((t.timing, t.parts.get(part)?)))
        else {
            return ZERO;
        };
        let dt = 1.0 / presses.hertz();
        let t = tick as f64 * dt;
        let frame = |seconds: f64| {
            let since = presses.since(trap, seconds);
            part.frame(timing.extension(since), timing.running(since))
        };
        between(&frame(t), &frame(t + dt), at)
    }

    /// How far an always-moving piece moves a point standing on it between `tick` and the next.
    pub fn carry_mover(&self, mover: usize, at: Vec3, tick: i64, rate: i64) -> Vec3 {
        let Some(mover) = self.movers.get(mover) else {
            return ZERO;
        };
        let dt = 1.0 / rate.max(1) as f64;
        let t = tick as f64 * dt;
        between(&mover.frame(t), &mover.frame(t + dt), at)
    }

    /// The route point nearest `point`, height counted double, or [`NOTHING`] without a route.
    pub fn progress(&self, point: Vec3) -> i32 {
        let mut best = NOTHING;
        let mut nearest = f64::INFINITY;
        for (index, at) in self.route.iter().enumerate() {
            // The script subtracts in `f64`, and its Vector2 rounds each side to `f32`.
            let wide = |a: f32, b: f32| f64::from(a) - f64::from(b);
            let (x, z) = (wide(at.x, point.x) as f32, wide(at.z, point.z) as f32);
            let distance = f64::from((x * x + z * z).sqrt()) + 2.0 * wide(at.y, point.y).abs();
            if distance < nearest {
                nearest = distance;
                best = index as i32;
            }
        }
        best
    }
}
