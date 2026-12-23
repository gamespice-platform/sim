//! GameSpice 2D's motor as pure functions: `GS2DMotor.simulate` in its three modes, over a `GS2DBodyFlat` or nothing.
//!
//! The scripts are the spec and the answer is theirs to the bit, because a client replays its prediction with either.
//! The vector, bounds and mass maths are `gs-sim-hunger`'s; that crate's own blob motor is its game's whole tick.

#[cfg(test)]
mod tests;

use gs_sim_hunger::{Bounds, FREEZE, NOCLIP, Rules, V2, admin_speed, clampf, near};
use std::f64::consts::PI;

/// `GS2DCommand`'s buttons.
pub const ACTION: i64 = 1 << 0;
pub const BOOST: i64 = 1 << 2;

/// `GS2DTunables.Mode`. Any other number is the top-down motor, as the script's `match` has it.
pub const THRUST: i64 = 1;
pub const BLOB: i64 = 2;

/// `GS2DTunables`, with its mass rules when it has any.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tunables {
    pub mode: i64,
    pub max_speed: f64,
    pub acceleration: f64,
    pub friction: f64,
    pub turn_authority: f64,
    pub follow_aim: bool,
    pub full_speed_reach: f64,
    pub dead_reach: f64,
    pub turn_rate: f64,
    pub face_velocity: bool,
    pub face_min_speed: f64,
    pub boost_multiplier: f64,
    pub boost_mass_cost: f64,
    pub bounce_off_walls: bool,
    pub restitution: f64,
    /// Only the mass functions of these are used; the blob numbers in them are the fields above.
    pub mass: Option<Rules>,
}

/// `GS2DCommand`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Command {
    pub shove: V2,
    pub aim: V2,
    pub reach: f64,
    pub buttons: i64,
}

/// The part of `GS2DState` a tick reads or writes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub at: V2,
    pub velocity: V2,
    pub facing: f64,
    pub radius: f64,
    pub mass: f64,
    pub admin: i64,
}

/// `GS2DBodyFlat`: `None` bounds for a rectangle without a size.
#[derive(Clone, Debug, Default)]
pub struct Flat {
    pub bounds: Option<Bounds>,
    /// Centre and radius.
    pub obstacles: Vec<(V2, f32)>,
}

/// `GS2DBody.Hit`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub at: V2,
    pub normal: V2,
    pub blocked: bool,
}

impl Flat {
    fn hold(&self, at: V2, radius: f64) -> V2 {
        self.bounds.map_or(at, |b| b.hold(at, radius))
    }

    /// `GS2DBodyFlat.move`: out of each obstacle in turn, then back inside the bounds.
    pub fn travel(&self, from: V2, motion: V2, radius: f64) -> Hit {
        let mut hit = Hit {
            at: from.plus(motion),
            normal: V2::ZERO,
            blocked: false,
        };
        for &(centre, size) in &self.obstacles {
            let combined = f64::from(size) + radius;
            let offset = hit.at.minus(centre);
            let distance = f64::from(offset.length());
            if distance >= combined {
                continue;
            }
            let mut away = if distance > 0.0001 {
                offset.over(distance)
            } else {
                from.minus(centre).normalized()
            };
            if away.dot(away) < 0.5 {
                away = V2::RIGHT;
            }
            hit = Hit {
                at: centre.plus(away.times(combined)),
                normal: away,
                blocked: true,
            };
        }
        if let Some(bounds) = &self.bounds {
            let held = bounds.hold(hit.at, radius);
            if !held.near(hit.at) {
                hit = Hit {
                    at: held,
                    normal: bounds.normal(hit.at, radius),
                    blocked: true,
                };
            }
        }
        hit
    }
}

/// The engine's `Vector2.limit_length`.
fn limited(v: V2, most: f64) -> V2 {
    let length = v.length();
    if length > 0.0 && (most as f32) < length {
        v.over(f64::from(length)).times(most)
    } else {
        v
    }
}

/// The engine's `Vector2.bounce`.
fn bounced(v: V2, normal: V2) -> V2 {
    let into = v.dot(normal);
    V2::new(
        -(2.0 * normal.x * into - v.x),
        -(2.0 * normal.y * into - v.y),
    )
}

/// The script's `wrapf(value, -PI, PI)`.
fn wrapped(value: f64) -> f64 {
    let range = PI - -PI;
    let result = value - range * ((value - -PI) / range).floor();
    if near(result, PI) { -PI } else { result }
}

impl Tunables {
    fn uses_aim(&self) -> bool {
        self.follow_aim || self.mode == BLOB
    }

    fn speed_limit(&self, state: &State, command: &Command) -> f64 {
        let mut limit = self.max_speed;
        if let Some(rules) = &self.mass {
            limit *= rules.speed_scale(state.mass);
        }
        if command.buttons & BOOST != 0 {
            limit *= self.boost_multiplier;
        }
        limit * admin_speed(state.admin)
    }

    fn wish(&self, command: &Command) -> V2 {
        if !self.uses_aim() {
            return limited(command.shove, 1.0);
        }
        if command.aim == V2::ZERO || command.reach <= self.dead_reach {
            return V2::ZERO;
        }
        let strength = clampf(
            (command.reach - self.dead_reach)
                / (self.full_speed_reach - self.dead_reach).max(0.001),
            0.0,
            1.0,
        );
        command.aim.normalized().times(strength)
    }

    fn brake(&self, state: &mut State, delta: f64) {
        let speed = f64::from(state.velocity.length());
        let drop = self.friction * delta;
        state.velocity = if speed <= 0.0001 || drop >= speed {
            V2::ZERO
        } else {
            state.velocity.times((speed - drop) / speed)
        };
    }

    fn topdown(&self, state: &mut State, command: &Command, delta: f64) {
        let wish = self.wish(command);
        let limit = self.speed_limit(state, command);
        if wish == V2::ZERO {
            self.brake(state, delta);
            return;
        }
        let target = wish.times(limit);
        let difference = target.minus(state.velocity);
        let mut rate = self.acceleration * admin_speed(state.admin);
        if self.turn_authority < 1.0 && f64::from(state.velocity.dot(state.velocity)) > 0.001 {
            let along = f64::from(state.velocity.normalized().dot(wish.normalized()));
            rate *= self.turn_authority + (1.0 - self.turn_authority) * clampf(along, 0.0, 1.0);
        }
        let step = rate * delta;
        let velocity = if f64::from(difference.length()) <= step {
            target
        } else {
            state.velocity.plus(difference.normalized().times(step))
        };
        state.velocity = limited(velocity, limit);
    }

    fn thrust(&self, state: &mut State, command: &Command, delta: f64) {
        if self.uses_aim() && command.aim != V2::ZERO {
            let difference = wrapped(f64::from(command.aim.angle()) - state.facing);
            let step = self.turn_rate * delta;
            state.facing += clampf(difference, -step, step);
        } else {
            state.facing += f64::from(command.shove.x) * self.turn_rate * delta;
        }
        state.facing = wrapped(state.facing);
        let throttle = if command.buttons & ACTION != 0 {
            1.0
        } else {
            f64::from(command.shove.y).max(0.0)
        };
        if throttle > 0.0 {
            let push = V2::from_angle(state.facing)
                .times(self.acceleration)
                .times(admin_speed(state.admin))
                .times(throttle)
                .times(delta);
            state.velocity = state.velocity.plus(push);
        } else {
            self.brake(state, delta);
        }
        state.velocity = limited(state.velocity, self.speed_limit(state, command));
    }

    fn blob(&self, state: &mut State, command: &Command, delta: f64) {
        let wish = self.wish(command);
        if wish == V2::ZERO {
            self.brake(state, delta);
            return;
        }
        state.velocity = wish.times(self.speed_limit(state, command));
        if let Some(rules) = &self.mass
            && command.buttons & BOOST != 0
            && self.boost_mass_cost > 0.0
        {
            state.mass = (state.mass - self.boost_mass_cost * delta).max(1.0);
            state.radius = rules.radius_for(state.mass);
        }
    }

    /// Whether the body was blocked, for the script's `bounce` and `restitution` on it.
    fn integrate(&self, state: &mut State, flat: Option<&Flat>, delta: f64) -> bool {
        let motion = state.velocity.times(delta);
        if motion == V2::ZERO {
            return false;
        }
        let Some(flat) = flat else {
            state.at = state.at.plus(motion);
            return false;
        };
        if state.admin & NOCLIP != 0 {
            state.at = flat.hold(state.at.plus(motion), state.radius);
            return false;
        }
        let hit = flat.travel(state.at, motion, state.radius);
        state.at = hit.at;
        if hit.blocked && hit.normal != V2::ZERO {
            state.velocity = if self.bounce_off_walls {
                bounced(state.velocity, hit.normal).times(self.restitution)
            } else {
                state.velocity.slide(hit.normal)
            };
        }
        hit.blocked
    }

    fn face(&self, state: &mut State, command: &Command) {
        if self.mode == THRUST {
            return;
        }
        if self.uses_aim() && command.aim != V2::ZERO {
            state.facing = f64::from(command.aim.angle());
        } else if self.face_velocity && f64::from(state.velocity.length()) >= self.face_min_speed {
            state.facing = f64::from(state.velocity.angle());
        }
    }

    /// `GS2DMotor.simulate` for an active state. Answers whether `flat` blocked it.
    pub fn simulate(
        &self,
        state: &mut State,
        command: &Command,
        flat: Option<&Flat>,
        delta: f64,
    ) -> bool {
        if let Some(rules) = &self.mass {
            state.mass = rules.decay(state.mass, delta);
            state.radius = rules.radius_for(state.mass);
        }
        if state.admin & FREEZE != 0 {
            state.velocity = V2::ZERO;
            return false;
        }
        match self.mode {
            THRUST => self.thrust(state, command, delta),
            BLOB => self.blob(state, command, delta),
            _ => self.topdown(state, command, delta),
        }
        let blocked = self.integrate(state, flat, delta);
        self.face(state, command);
        blocked
    }
}
