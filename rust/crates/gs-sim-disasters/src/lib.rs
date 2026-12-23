//! What a natural disaster gives a loose body or a person at a point: the kinds' `server_tick` maths, pure.
//!
//! The addon's scripts are the spec and the answer is theirs to the bit. A scalar rounds to `f32` as it meets a vector,
//! so every product keeps the script's order; what depends on time or a hash alone (gust, axis, envelope) comes in.

use gs_sim_math::{Vec3, clampf, maxf, minf};

#[cfg(test)]
mod tests;

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// Ground distance, as `GSDisasterEvent.flat_distance`.
fn flat_distance(from: Vec3, at: Vec3) -> f64 {
    f64::from(Vec3::new(at.x - from.x, 0.0, at.z - from.z).length())
}

/// Heavy wind and the blizzard: `GSDisasterWind`.
#[derive(Clone, Copy, Debug)]
pub struct Wind {
    pub origin: Vec3,
    pub radius: f64,
    /// The wind now, before it fades at the rim.
    pub full: Vec3,
    pub gain: f64,
    pub cap: f64,
}

impl Wind {
    /// The wind at a point.
    pub fn at(&self, at: Vec3) -> Vec3 {
        let d = flat_distance(self.origin, at);
        if d >= self.radius {
            return Vec3::default();
        }
        let edge = clampf((self.radius - d) / (self.radius * 0.25), 0.0, 1.0);
        self.full.scale(edge)
    }

    /// The impulse for a body whose own share of the wind is `share`.
    pub fn impulse(&self, wind: Vec3, velocity: Vec3, mass: f64, share: f64, delta: f64) -> Vec3 {
        push_accel(wind, velocity, self.gain * share, self.cap)
            .scale(mass)
            .scale(delta)
    }

    /// The velocity a person gets.
    pub fn shove(wind: Vec3, delta: f64) -> Vec3 {
        wind.scale(0.5).scale(delta)
    }
}

/// `GSDisasterWind.push_accel`: never a pull toward the wind's own velocity.
pub fn push_accel(wind: Vec3, velocity: Vec3, gain: f64, cap: f64) -> Vec3 {
    let speed = f64::from(wind.length());
    if speed < 0.001 {
        return Vec3::default();
    }
    let dir = wind.div_scalar(speed);
    let along = f64::from(Vec3::new(velocity.x, 0.0, velocity.z).dot(dir));
    let room = 1.0 - clampf(along / speed, 0.0, 1.0);
    dir.scale(minf(speed * gain, cap)).scale(room)
}

/// The tornado's funnel: `GSDisasterTornado`.
#[derive(Clone, Copy, Debug)]
pub struct Funnel {
    /// Its axis now.
    pub centre: Vec3,
    pub radius: f64,
    pub intensity: f64,
    pub envelope: f64,
    /// A body faster than this is left alone.
    pub speed_cap: f64,
    /// What a person gets of the flow, and of its rise on top.
    pub strength: f64,
    pub lift: f64,
}

impl Funnel {
    /// The air's velocity at a point.
    pub fn flow(&self, at: Vec3) -> Vec3 {
        let flat = Vec3::new(self.centre.x - at.x, 0.0, self.centre.z - at.z);
        let d = f64::from(flat.length());
        if d >= self.radius {
            return Vec3::default();
        }
        let f = 1.0 - d / self.radius;
        let inward = flat.div_scalar(maxf(d, 0.01));
        let tangent = Vec3::new(-inward.z, 0.0, inward.x);
        let lift = if d < self.radius * 0.7 { 0.4 + f } else { 0.0 };
        (inward.scale(9.0) + tangent.scale(14.0) + UP.scale(14.0).scale(lift))
            .scale(f)
            .scale(self.intensity)
            .scale(self.envelope)
    }

    /// The velocity a person gets.
    pub fn shove(&self, flow: Vec3, delta: f64) -> Vec3 {
        let mut dv = flow.scale(self.strength).scale(delta);
        dv.y = (f64::from(dv.y) * self.lift) as f32;
        dv
    }
}

/// One jolt of an earthquake: `GSDisasterEarthquake`.
#[derive(Clone, Copy, Debug)]
pub struct Quake {
    pub origin: Vec3,
    pub radius: f64,
    pub intensity: f64,
    pub envelope: f64,
}

impl Quake {
    /// Its strength at a point, 0 to 1.
    pub fn falloff(&self, at: Vec3) -> f64 {
        let f = clampf(1.0 - flat_distance(self.origin, at) / self.radius, 0.0, 1.0);
        f * f
    }

    /// The impulse for a body; draws x, y and z from `range`.
    pub fn kick(&self, falloff: f64, mass: f64, mut range: impl FnMut(f32, f32) -> f32) -> Vec3 {
        let x = range(-1.0, 1.0);
        let y = range(0.3, 1.0);
        let z = range(-1.0, 1.0);
        self.fade(Vec3::new(x, y, z).scale(mass).scale(3.2), falloff)
    }

    /// The velocity a person gets; draws x and z from `range`.
    pub fn stumble(&self, falloff: f64, mut range: impl FnMut(f32, f32) -> f32) -> Vec3 {
        let x = range(-1.0, 1.0);
        let z = range(-1.0, 1.0);
        self.fade(Vec3::new(x, 0.0, z).scale(1.1), falloff)
    }

    fn fade(&self, push: Vec3, falloff: f64) -> Vec3 {
        push.scale(self.intensity)
            .scale(falloff)
            .scale(self.envelope)
    }
}

/// The impulse a lightning strike at `strike` gives a body, `None` out of its reach: `GSDisasterThunderstorm.strike`.
pub fn blast(strike: Vec3, reach: f64, intensity: f64, body: Vec3, mass: f64) -> Option<Vec3> {
    let d = f64::from(body.distance_to(strike));
    if d > reach {
        return None;
    }
    let dir = (body - strike + UP.scale(0.5)).normalized();
    Some(
        dir.scale(mass)
            .scale(9.0)
            .scale(intensity)
            .scale(1.0 - d / reach),
    )
}
