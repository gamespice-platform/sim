//! A thrown grenade's and a rocket's tick, as gs-weapon's `GSGrenade.step` and Playlot's projectiles fly them. Vectors
//! are f32 and factors f64, as GDScript holds them.

type V3 = [f32; 3];

/// `GSGrenadeRules`.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub bounce: f64,
    pub friction: f64,
    pub rest_speed: f64,
    /// Bounces before it stops anywhere; below 1 for no limit.
    pub max_bounces: f64,
    pub damping: f64,
}

/// A grenade's moving state.
#[derive(Clone, Copy, Debug)]
pub struct Grenade {
    pub position: V3,
    pub velocity: V3,
    pub fuse: i64,
    pub stuck: bool,
    pub bounces: i64,
}

/// How far off a surface a bounce leaves it.
const LIFT: f32 = 0.02;

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Gravity on the vertical speed.
pub fn fall(velocity: &mut V3, gravity: f64, delta: f64) {
    velocity[1] = (f64::from(velocity[1]) - gravity * delta) as f32;
}

/// Where `velocity` takes `position` in `delta`.
#[must_use]
pub fn step(position: V3, velocity: V3, delta: f64) -> V3 {
    let delta = delta as f32;
    [0, 1, 2].map(|i| position[i] + velocity[i] * delta)
}

impl Grenade {
    /// Burns the fuse and, unless stuck, brings the velocity up to this tick. Returns where to sweep to.
    pub fn begin(&mut self, gravity: f64, damping: f64, dt: f64) -> Option<V3> {
        self.fuse -= 1;
        if self.stuck {
            return None;
        }
        fall(&mut self.velocity, gravity, dt);
        let keep = (-damping * dt).exp() as f32;
        self.velocity = self.velocity.map(|v| v * keep);
        Some(step(self.position, self.velocity, dt))
    }

    /// Stops on what it met.
    pub fn stick(&mut self) {
        self.stuck = true;
        self.velocity = [0.0; 3];
    }

    /// Comes off the surface with `normal`, and stops once slow or once it has bounced enough.
    pub fn bounce(&mut self, normal: V3, rules: &Rules) {
        let into = dot(self.velocity, normal);
        let along = normal.map(|n| n * into);
        let (friction, bounce) = (rules.friction as f32, rules.bounce as f32);
        self.velocity = [0, 1, 2]
            .map(|i| (self.velocity[i] - along[i]) * friction - along[i] * bounce);
        self.position = [0, 1, 2].map(|i| self.position[i] + normal[i] * LIFT);
        let slow = f64::from(dot(self.velocity, self.velocity).sqrt()) < rules.rest_speed;
        if slow || (rules.max_bounces >= 1.0 && self.bounces >= rules.max_bounces as i64) {
            self.velocity = [0.0; 3];
        }
    }
}
