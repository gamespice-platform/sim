//! What one physics step of a gs-vehicle vehicle comes to, as its scripts work it out: `GSVehicleChassis` steering and
//! engine, `GSVehicleWheeled` brakes, `GSVehicleHover` springs and `GSVehicleBreakage` hits and tyre forces.
//! Script floats are `f64` and vectors `f32`, in the script's order, so the answers are the script's to the bit.

use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

pub mod anim;
pub mod craft;
pub mod driver;
pub mod fleet;
pub mod haul;
pub mod people;
pub mod pilot;
pub mod ride;

const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const DOWN: Vec3 = Vec3::new(0.0, -1.0, 0.0);

/// What a driver asks for this step, already sanitised.
#[derive(Clone, Copy, Debug, Default)]
pub struct Command {
    pub throttle: f64,
    pub steer: f64,
    pub brake: f64,
    pub handbrake: bool,
}

/// The `GSVehicleTunables` every chassis reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Handling {
    pub engine_force: f64,
    pub top_speed: f64,
    pub reverse_fraction: f64,
    pub brake_force: f64,
    pub handbrake_force: f64,
    pub limit_deg: f64,
    pub rate_deg: f64,
    pub falloff: f64,
    pub return_deg: f64,
}

/// The script's `deg_to_rad`.
pub fn deg_to_rad(d: f64) -> f64 {
    d * (std::f64::consts::PI / 180.0)
}

/// The script's `signf`: 0 for zero and NaN.
fn signf(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// The script's `move_toward`.
fn move_toward(from: f64, to: f64, delta: f64) -> f64 {
    if (to - from).abs() <= delta {
        to
    } else {
        from + signf(to - from) * delta
    }
}

/// `-basis.z`: a vehicle's forward.
pub fn forward_of(t: &Xform) -> Vec3 {
    -Vec3::new(t.rows[0].z, t.rows[1].z, t.rows[2].z)
}

/// `basis.x`: a vehicle's right.
pub fn right_of(t: &Xform) -> Vec3 {
    Vec3::new(t.rows[0].x, t.rows[1].x, t.rows[2].x)
}

/// `basis.y`: a vehicle's up.
pub fn up_of(t: &Xform) -> Vec3 {
    Vec3::new(t.rows[0].y, t.rows[1].y, t.rows[2].y)
}

impl Handling {
    /// `GSVehicleTunables.steering_limit_at`.
    pub fn limit_at(&self, speed: f64) -> f64 {
        let limit = deg_to_rad(self.limit_deg);
        if self.top_speed <= 0.0 {
            return limit;
        }
        let t = clampf(speed.abs() / self.top_speed, 0.0, 1.0);
        limit * (1.0 + (self.falloff - 1.0) * t)
    }

    /// `GSVehicleChassis._advance_steering`: the steering after this step.
    pub fn steer(&self, steering: f64, wanted: f64, forward_speed: f64, delta: f64) -> f64 {
        let limit = self.limit_at(forward_speed);
        if wanted.abs() < 0.01 {
            return move_toward(steering, 0.0, deg_to_rad(self.return_deg) * delta);
        }
        let moved = move_toward(steering, wanted * limit, deg_to_rad(self.rate_deg) * delta);
        clampf(moved, -limit, limit)
    }

    /// `GSVehicleChassis.engine_force_for`.
    pub fn engine(&self, throttle: f64, forward_speed: f64) -> f64 {
        if throttle > 0.0 {
            if forward_speed >= self.top_speed {
                return 0.0;
            }
            return self.engine_force * throttle;
        }
        if throttle < 0.0 {
            if -forward_speed >= self.top_speed * self.reverse_fraction {
                return 0.0;
            }
            return self.engine_force * self.reverse_fraction * throttle;
        }
        0.0
    }

    /// `GSVehicleWheeled._drive`'s brakes: what every wheel gets, and what a handbrake wheel gets on top.
    pub fn brakes(&self, cmd: &Command, step: f64, wheels: usize, held: usize) -> (f64, f64) {
        let foot = self.brake_force * cmd.brake * step / wheels.max(1) as f64;
        let hand = if cmd.handbrake {
            self.handbrake_force * step / held.max(1) as f64
        } else {
            0.0
        };
        (foot, hand)
    }
}

/// How a hovercraft's body moves now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    pub at: Xform,
    pub linear: Vec3,
    pub angular: Vec3,
}

impl Motion {
    /// `velocity().dot(-basis.z)`, as `GSVehicleInstance.forward_speed`.
    pub fn forward_speed(&self) -> f64 {
        f64::from(self.linear.dot(forward_of(&self.at)))
    }
}

/// The hover chassis' own numbers and the tunables only it reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hover {
    pub ride_height: f64,
    pub lateral_damping: f64,
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
}

/// The central forces, in the order the script applies them, and the steering torque.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thrust {
    pub engine: Vec3,
    pub braking: Option<Vec3>,
    pub torque: Vec3,
    pub lateral: Vec3,
}

impl Hover {
    /// A mount's ray, from and to.
    pub fn ray(&self, at: &Xform, mount: Vec3) -> (Vec3, Vec3) {
        let from = at.xform(mount);
        (from, from + DOWN.scale(self.ride_height * 2.0))
    }

    /// The spring's force and where it pushes (from the body's origin), for a ray from `from` that met `ground`.
    pub fn spring(&self, body: &Motion, from: Vec3, ground: Vec3) -> (Vec3, Vec3) {
        let distance = f64::from(from.distance_to(ground));
        let compression = clampf(1.0 - distance / self.ride_height, 0.0, 1.0);
        let arm = from - body.at.origin;
        let closing = f64::from((body.linear + body.angular.cross(arm)).dot(UP));
        let force = compression * self.stiffness * self.mass - closing * self.damping * self.mass;
        (UP.scale(maxf(force, 0.0)), arm)
    }

    /// Everything but the springs, for a craft with ground under it.
    pub fn thrust(
        &self,
        h: &Handling,
        body: &Motion,
        cmd: &Command,
        steering: f64,
        delta: f64,
    ) -> Thrust {
        let speed = body.forward_speed();
        self.thrust_by(
            h,
            body,
            cmd,
            steering,
            h.engine(cmd.throttle, speed),
            speed,
            delta,
        )
    }

    /// [`Hover::thrust`] with the `engine` force and the forward `speed` the chassis' own script answered.
    #[allow(clippy::too_many_arguments)]
    pub fn thrust_by(
        &self,
        h: &Handling,
        body: &Motion,
        cmd: &Command,
        steering: f64,
        engine: f64,
        forward_speed: f64,
        delta: f64,
    ) -> Thrust {
        let forward = forward_of(&body.at);
        let speed = body.forward_speed();
        let braking = (cmd.brake > 0.0 || cmd.handbrake).then(|| {
            let (force, least) = if cmd.handbrake {
                (h.handbrake_force, 1.0)
            } else {
                (h.brake_force, 0.0)
            };
            (-forward)
                .scale(signf(speed))
                .scale(force)
                .scale(maxf(cmd.brake, least))
        });
        let authority = clampf(forward_speed.abs() / maxf(h.top_speed, 0.001), 0.1, 1.0);
        let right = right_of(&body.at);
        let sideways = f64::from(body.linear.dot(right));
        Thrust {
            engine: forward.scale(engine),
            braking,
            torque: UP
                .scale(-steering)
                .scale(h.engine_force)
                .scale(authority)
                .scale(0.5),
            lateral: (-right)
                .scale(sideways)
                .scale(self.lateral_damping)
                .scale(self.mass)
                .scale(delta)
                .scale(60.0),
        }
    }
}

/// One contact of a body, as its direct state reports it.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub impulse: Vec3,
    pub at: Vec3,
    pub normal: Vec3,
}

/// `GSVehicleBreakage._feel`'s hit: the world position and the change of speed, or none under `threshold`.
pub fn felt(
    contacts: impl IntoIterator<Item = Contact>,
    lost_v: Vec3,
    mass: f64,
    threshold: f64,
) -> Option<(Vec3, f64)> {
    let (mut total, mut at, mut faced_at) = (Vec3::default(), Vec3::default(), Vec3::default());
    let (mut weight, mut faced) = (0.0f64, 0.0f64);
    let mut any = false;
    let facing = lost_v.normalized();
    for c in contacts {
        any = true;
        let size = f64::from(c.impulse.length());
        total = total + c.impulse;
        at = at + c.at.scale(size);
        weight += size;
        let face = f64::from(c.normal.dot(facing)).abs() + 0.01;
        faced += face;
        faced_at = faced_at + c.at.scale(face);
    }
    let mut dv = f64::from(total.length()) / maxf(mass, 1.0);
    let mut place = if weight > 0.0 {
        at.div_scalar(weight)
    } else {
        Vec3::default()
    };
    let lost = f64::from(lost_v.length());
    if any && lost > dv {
        dv = lost;
        if faced > 0.0 {
            place = faced_at.div_scalar(faced);
            weight = faced;
        }
    }
    (weight > 0.0 && dv >= threshold).then_some((place, dv))
}

/// The `GSVehicleDamage` numbers a damaged wheel's forces come from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rub {
    pub popped_drag: f64,
    pub hub_drag: f64,
    pub popped_wobble: f64,
    pub worn_wobble: f64,
}

/// What is left of a wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wheel {
    Intact,
    Popped,
    Lost,
}

/// A damaged wheel on the road this step.
#[derive(Clone, Copy, Debug)]
pub struct Rolling {
    pub state: Wheel,
    pub worn: f64,
    pub radius: f64,
    /// The body's velocity at the wheel.
    pub point_v: Vec3,
    /// The body's right.
    pub right: Vec3,
    pub mass: f64,
    /// The body's share of weight on this wheel.
    pub load: f64,
}

/// The forces a damaged wheel puts on the body at its mount, in order, and its speed over the road.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rubbed {
    pub drag: Option<Vec3>,
    pub shake: Option<Vec3>,
    pub speed: f64,
}

impl Rub {
    /// `GSVehicleBreakage._drive_wheels` for one wheel in contact; `phase` is its turn so far.
    pub fn step(&self, wheel: &Rolling, phase: &mut f64, delta: f64) -> Rubbed {
        let flat = wheel.point_v - UP.scale(f64::from(wheel.point_v.y));
        let speed = f64::from(flat.length());
        let mut out = Rubbed {
            speed,
            ..Rubbed::default()
        };
        let mut turn = || {
            *phase += speed / maxf(wheel.radius, 0.05) * delta;
            phase.sin()
        };
        if wheel.state == Wheel::Intact {
            let shake = turn() * self.worn_wobble * wheel.worn * wheel.worn * wheel.load;
            out.shake = Some(UP.scale(shake));
            return out;
        }
        let share = if wheel.state == Wheel::Popped {
            self.popped_drag
        } else {
            self.hub_drag
        };
        if speed > 0.2 {
            let most = wheel.mass * speed / maxf(delta, 0.001) * 0.25;
            out.drag = Some(
                (-flat)
                    .div_scalar(speed)
                    .scale(minf(share * wheel.load, most)),
            );
        }
        if wheel.state == Wheel::Popped {
            let thump = turn() * self.popped_wobble * wheel.load;
            out.shake = Some(UP.scale(thump) + wheel.right.scale(thump).scale(0.3));
        }
        out
    }
}

#[cfg(test)]
mod tests;
