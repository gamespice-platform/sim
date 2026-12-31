//! Which moving map brushes have anybody to push this tick.
//!
//! A door, lift, spinner or train follows one number, its travel, that is a pure function of the tick: the fraction
//! open, an angle or a distance along a path. A mover whose travel did not change since the tick before pushes nobody,
//! and neither does one with no body within reach of anywhere its box can be. [`Movers::due`] answers both for every
//! mover at once, as GameSpice Map's `GSMapMoverNode` works them out one mover at a time, to the bit.

pub mod pose;

use gs_sim_math::{Vec3, clampf};

/// The numbers a mover's row is written from, in the order [`Mover::from_row`] reads them.
pub const ROW: usize = 17;

/// What a mover's travel is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    /// A slide, hinge or button: the fraction open, moved in a straight line from one to another.
    #[default]
    Fraction,
    /// A spinner's angle in radians, ramping from one speed to another.
    Spin,
    /// A train's distance along its path.
    Path,
}

/// One mover's motion and how far its push box reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mover {
    pub kind: Kind,
    pub from: f64,
    pub to: f64,
    /// The tick the motion started.
    pub start: i64,
    /// Seconds a full travel takes.
    pub seconds: f64,
    /// Angle or distance at the start tick.
    pub at: f64,
    pub speed: f64,
    /// A spinner's speed at the start tick, and the acceleration it ramps with (0 for none).
    pub speed_from: f64,
    pub accel: f64,
    /// A path's length in metres, and whether it closes on itself.
    pub length: f64,
    pub ring: bool,
    /// How far the box centre strays from `centre` over the whole travel; negative when nothing bounds it.
    pub off: f64,
    /// How much the box's frame stretches a vector at most.
    pub stretch: f64,
    /// The box's half diagonal; negative for a mover without a box, which never pushes.
    pub reach: f64,
    pub centre: Vec3,
}

/// The bodies of a tick as columns of the same length.
#[derive(Clone, Copy)]
pub struct Bodies<'a> {
    pub feet: &'a [Vec3],
    pub heights: &'a [f32],
    pub radii: &'a [f32],
}

/// -1, 0 or 1 as Godot's `signf`.
fn signf(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// The remainder with the divisor's sign, as Godot's `fposmod`.
fn fposmod(x: f64, y: f64) -> f64 {
    let mut v = x % y;
    if (v < 0.0 && y > 0.0) || (v > 0.0 && y < 0.0) {
        v += y;
    }
    v + 0.0
}

impl Mover {
    /// The mover of a row of [`ROW`] numbers: kind (0 fraction, 1 spin, 2 path), then the fields in order, the centre
    /// last. `None` for another length or kind.
    pub fn from_row(row: &[f64]) -> Option<Self> {
        let &[
            kind,
            from,
            to,
            start,
            seconds,
            at,
            speed,
            speed_from,
            accel,
            length,
            ring,
            off,
            stretch,
            reach,
            x,
            y,
            z,
        ] = row
        else {
            return None;
        };
        let kind = match kind as i64 {
            0 => Kind::Fraction,
            1 => Kind::Spin,
            2 => Kind::Path,
            _ => return None,
        };
        Some(Self {
            kind,
            from,
            to,
            start: start as i64,
            seconds,
            at,
            speed,
            speed_from,
            accel,
            length,
            ring: ring != 0.0,
            off,
            stretch,
            reach,
            centre: Vec3::new(x as f32, y as f32, z as f32),
        })
    }

    /// The number the pose at `tick` follows.
    pub fn travel(&self, tick: i64, rate: i64) -> f64 {
        let ticks = tick.wrapping_sub(self.start) as f64;
        match self.kind {
            Kind::Fraction => self.fraction(ticks, rate as f64),
            Kind::Spin => self.angle(ticks / rate as f64),
            Kind::Path => self.wrap(self.at + self.speed * ticks / rate as f64),
        }
    }

    fn fraction(&self, ticks: f64, rate: f64) -> f64 {
        if self.to == self.from || self.seconds <= 0.0 {
            return self.to;
        }
        let step = ticks / rate / self.seconds;
        if step >= (self.to - self.from).abs() {
            return self.to;
        }
        self.from + signf(self.to - self.from) * step
    }

    fn angle(&self, dt: f64) -> f64 {
        if self.accel <= 0.0 || self.speed_from == self.speed {
            return self.at + self.speed * dt;
        }
        let dv = self.speed - self.speed_from;
        let ramp = dv.abs() / self.accel;
        if dt >= ramp {
            return self.at + self.speed_from * ramp + dv * 0.5 * ramp + self.speed * (dt - ramp);
        }
        self.at + self.speed_from * dt + signf(dv) * self.accel * dt * dt * 0.5
    }

    pub fn wrap(&self, s: f64) -> f64 {
        if self.length <= 0.0 {
            0.0
        } else if self.ring {
            fposmod(s, self.length)
        } else {
            clampf(s, 0.0, self.length)
        }
    }

    /// Whether any body could ride the box or be pushed by it in some pose of its travel.
    pub fn any_near(&self, bodies: Bodies, ride: f64, pushes: bool) -> bool {
        if self.off < 0.0 {
            return true;
        }
        let columns = bodies.feet.iter().zip(bodies.heights).zip(bodies.radii);
        for ((feet, &height), &radius) in columns {
            let r = f64::from(radius);
            let mut far = 0.0;
            if ride > 0.0 {
                far = self.stretch * (self.reach + r + ride + 0.06);
            }
            if pushes {
                let push =
                    self.stretch * (self.reach + r * 1.415 + 0.01) + f64::from(height) + 0.05;
                far = if far > push { far } else { push };
            }
            far += self.off;
            let away = Vec3::new(
                self.centre.x - feet.x,
                self.centre.y - feet.y,
                self.centre.z - feet.z,
            );
            if f64::from(away.length_squared()) <= far * far {
                return true;
            }
        }
        false
    }
}

/// Every mover of a map, written when its motion changes and asked once a tick.
#[derive(Clone, Debug, Default)]
pub struct Movers {
    pub rows: Vec<Mover>,
}

impl Movers {
    /// The movers that moved since the tick before and have a body within reach, in order.
    pub fn due(
        &self,
        tick: i64,
        rate: i64,
        bodies: Bodies,
        ride: f64,
        pushes: bool,
    ) -> impl Iterator<Item = usize> {
        self.rows.iter().enumerate().filter_map(move |(i, m)| {
            let still = m.travel(tick, rate) == m.travel(tick.wrapping_sub(1), rate);
            (m.reach >= 0.0 && !still && m.any_near(bodies, ride, pushes)).then_some(i)
        })
    }
}

#[cfg(test)]
mod pose_tests;
#[cfg(test)]
mod tests;
