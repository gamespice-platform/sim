//! The bot ground driver (`GSVehicleDriver`) and the bot crew's aim (`gs_vehicle_crew.gd`). The scripts are the
//! spec; the arithmetic is rounded as they round it.

use std::f64::consts::{PI, TAU};

use gs_sim_math::{Vec3, Xform, clampf, maxf, minf, orthonormalized};

use crate::deg_to_rad;

/// `GSVehicleDriver.State`.
pub const IDLE: i64 = 0;
pub const DRIVING: i64 = 1;
pub const ARRIVED: i64 = 2;
pub const REVERSING: i64 = 3;

/// The driver script's public fields.
#[derive(Clone, Copy, Debug, Default)]
pub struct Setup {
    pub waypoint_radius: f64,
    pub arrive_radius: f64,
    pub look_ahead: f64,
    pub target_speed: f64,
    pub corner_slowdown: f64,
    pub brake_gain: f64,
    pub arrive_slowdown: f64,
    pub steering_response_deg: f64,
    pub handbrake_angle_deg: f64,
    pub handbrake_min_speed: f64,
    pub stuck_speed: f64,
    pub stuck_time: f64,
    pub reverse_time: f64,
    pub counter_steer: bool,
}

/// What the driver remembers between ticks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drive {
    pub state: i64,
    pub index: i64,
    pub stuck_for: f64,
    pub reversing_for: f64,
}

/// Where the vehicle is and how it is moving.
#[derive(Clone, Copy, Debug, Default)]
pub struct Body {
    pub position: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub velocity: Vec3,
}

/// The command before the script sanitises it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stick {
    pub throttle: f64,
    pub steer: f64,
    pub brake: f64,
    pub handbrake: bool,
}

const BRAKE: Stick = Stick {
    throttle: 0.0,
    steer: 0.0,
    brake: 1.0,
    handbrake: false,
};

fn flat(mut v: Vec3) -> Vec3 {
    v.y = 0.0;
    v
}

impl Setup {
    fn has(route: &[Vec3], index: i64) -> bool {
        index < route.len() as i64
    }

    fn last(route: &[Vec3], index: i64) -> bool {
        index >= route.len() as i64 - 1
    }

    /// `drive_from`: one tick. `asked` is the last command's throttle, or anything at or under 0.2 where there was none.
    pub fn drive(&self, d: &mut Drive, route: &[Vec3], at: &Body, asked: f64, delta: f64) -> Stick {
        if !Self::has(route, d.index) {
            d.state = if route.is_empty() { IDLE } else { ARRIVED };
            return BRAKE;
        }
        let pick = |v: Vec3, or: Vec3| {
            if v.length_squared() > 0.0 {
                v.normalized()
            } else {
                or
            }
        };
        let heading = pick(at.forward, Vec3::new(0.0, 0.0, -1.0));
        let side = pick(at.right, Vec3::new(1.0, 0.0, 0.0));
        let speed = at.velocity.dot(heading) as f64;
        let goal = self.advance(d, route, at.position);
        if !Self::has(route, d.index) {
            d.state = ARRIVED;
            return BRAKE;
        }
        let to_goal = flat(goal - at.position);
        let distance = to_goal.length() as f64;
        if distance <= 0.001 {
            return BRAKE;
        }
        let wanted = to_goal.div_scalar(distance);
        let forward_dot = clampf(wanted.dot(heading) as f64, -1.0, 1.0);
        let side_dot = wanted.dot(side) as f64;
        let angle = forward_dot.acos();
        let signed = if side_dot >= 0.0 { angle } else { -angle };
        self.track_stuck(d, speed, asked, delta);
        let lock = clampf(
            signed / deg_to_rad(maxf(self.steering_response_deg, 1.0)),
            -1.0,
            1.0,
        );
        let mut s = Stick::default();
        if d.state == REVERSING {
            s.throttle = -1.0;
            s.steer = if self.counter_steer { -lock } else { lock };
            return s;
        }
        d.state = DRIVING;
        s.steer = lock;
        let wanted_speed = self.speed_for(angle, distance, Self::last(route, d.index));
        let per = maxf(self.target_speed, 1.0);
        if speed > wanted_speed {
            s.brake = clampf((speed - wanted_speed) * self.brake_gain / per, 0.0, 1.0);
        } else {
            s.throttle = clampf((wanted_speed - speed) / per + 0.25, 0.0, 1.0);
        }
        s.handbrake = self.handbrake_angle_deg > 0.0
            && signed.abs() >= deg_to_rad(self.handbrake_angle_deg)
            && speed >= self.handbrake_min_speed;
        s
    }

    fn speed_for(&self, angle: f64, distance: f64, last: bool) -> f64 {
        let sharpness = clampf(angle / PI, 0.0, 1.0);
        let mut wanted = self.target_speed * (1.0 - sharpness * self.corner_slowdown);
        if last {
            let closing = clampf(distance / maxf(self.arrive_radius * 4.0, 1.0), 0.0, 1.0);
            let eased = self.arrive_slowdown + (1.0 - self.arrive_slowdown) * closing;
            wanted = minf(wanted, self.target_speed * eased);
        }
        maxf(wanted, 0.0)
    }

    fn advance(&self, d: &mut Drive, route: &[Vec3], position: Vec3) -> Vec3 {
        let point = |i: i64| route.get(i as usize).copied().unwrap_or(position);
        while Self::has(route, d.index) {
            let radius = if Self::last(route, d.index) {
                self.arrive_radius
            } else {
                self.waypoint_radius
            };
            if flat(point(d.index) - position).length() as f64 > radius {
                break;
            }
            d.index += 1;
        }
        if !Self::has(route, d.index) {
            return position;
        }
        let mut goal = point(d.index);
        if self.look_ahead > 0.0 && d.index + 1 < route.len() as i64 {
            let leg = point(d.index + 1) - goal;
            let long = leg.length() as f64;
            if long > 0.001 {
                goal = goal + leg.normalized().scale(minf(self.look_ahead, long * 0.5));
            }
        }
        goal
    }

    fn track_stuck(&self, d: &mut Drive, speed: f64, asked: f64, delta: f64) {
        if d.state == REVERSING {
            d.reversing_for += delta;
            if d.reversing_for >= self.reverse_time {
                d.state = DRIVING;
                d.reversing_for = 0.0;
                d.stuck_for = 0.0;
            }
            return;
        }
        if asked > 0.2 && speed.abs() < self.stuck_speed {
            d.stuck_for += delta;
            if self.stuck_time > 0.0 && d.stuck_for >= self.stuck_time {
                d.state = REVERSING;
                d.reversing_for = 0.0;
            }
        } else {
            d.stuck_for = 0.0;
        }
    }
}

/// The crew's `angles`: the yaw and pitch that look from `from` at `to`, as the `Vector2` holds them.
pub fn angles(from: Vec3, to: Vec3) -> (f32, f32) {
    let line = to - from;
    let level = (line.x * line.x + line.z * line.z).sqrt() as f64;
    (
        (-line.x as f64).atan2(-line.z as f64) as f32,
        (line.y as f64).atan2(level) as f32,
    )
}

/// The crew's `_bears` for one mount arc: whether a gun on a body turned as `basis` (its rows) reaches `(yaw, pitch)`.
pub fn bears(basis: &[Vec3; 3], yaw: f32, pitch: f32, center_deg: f64, limit_deg: f64) -> bool {
    let world = Vec3::new(
        -pitch.cos() * yaw.sin(),
        pitch.sin(),
        -pitch.cos() * yaw.cos(),
    );
    let frame = Xform {
        rows: orthonormalized(basis),
        origin: Vec3::default(),
    };
    let local = frame.affine_inverse().basis_xform(world);
    let to = (-local.x as f64).atan2(-local.z as f64);
    let difference = (to - deg_to_rad(center_deg)) % TAU;
    let off = (2.0 * difference) % TAU - difference;
    off.abs() <= deg_to_rad(limit_deg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Setup {
        Setup {
            waypoint_radius: 6.0,
            arrive_radius: 3.0,
            look_ahead: 4.0,
            target_speed: 14.0,
            corner_slowdown: 0.75,
            brake_gain: 1.5,
            arrive_slowdown: 0.35,
            steering_response_deg: 35.0,
            handbrake_angle_deg: 120.0,
            handbrake_min_speed: 12.0,
            stuck_speed: 0.6,
            stuck_time: 1.5,
            reverse_time: 1.2,
            counter_steer: true,
        }
    }

    fn still() -> Body {
        Body {
            forward: Vec3::new(0.0, 0.0, -1.0),
            right: Vec3::new(1.0, 0.0, 0.0),
            ..Body::default()
        }
    }

    #[test]
    fn steers_to_its_goal_and_backs_out_when_stuck() {
        let route = [Vec3::new(20.0, 0.0, -20.0)];
        let mut d = Drive::default();
        let s = setup().drive(&mut d, &route, &still(), 0.0, 0.05);
        assert!(s.steer > 0.1 && s.throttle > 0.0);
        for _ in 0..40 {
            setup().drive(&mut d, &route, &still(), 1.0, 0.05);
        }
        assert_eq!(d.state, REVERSING);
        let s = setup().drive(&mut d, &route, &still(), 1.0, 0.05);
        assert!(s.throttle < 0.0 && s.steer < 0.0);
    }

    #[test]
    fn arrives_and_brakes() {
        let mut d = Drive::default();
        let s = setup().drive(&mut d, &[Vec3::new(0.0, 0.0, -1.0)], &still(), 0.0, 0.05);
        assert_eq!((d.state, s), (ARRIVED, BRAKE));
    }

    #[test]
    fn a_mount_bears_inside_its_arc_only() {
        let level = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let (yaw, pitch) = angles(Vec3::default(), Vec3::new(0.0, 0.0, -10.0));
        assert!(bears(&level, yaw, pitch, 0.0, 30.0));
        assert!(!bears(&level, yaw, pitch, 180.0, 30.0));
    }
}
