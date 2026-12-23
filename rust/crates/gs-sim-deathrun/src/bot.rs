//! A stand-in runner: along the route and over every gap of it. A `jump` point is where the jump lands; the take-off is
//! wherever no floor is found ahead.

use gs_sim_math::{Vec3, clampf, maxf, rad_to_deg};
use std::collections::HashMap;

/// A step in from the edge, and the two probes that see a gap before it.
const EDGE: f64 = 0.35;
const GAP_NEAR: f64 = 0.7;
const GAP_FAR: f64 = 1.4;
/// A bot this many metres below a landing is still on the foot of its step.
const BELOW: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: Vec3,
    pub reach: f64,
    pub walk: bool,
    pub crouch: bool,
    pub jump: bool,
}

/// What every runner of a tick shares.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub tick: i64,
    pub tick_rate: i64,
    pub run_speed: f64,
    pub gravity: f64,
    pub jump_height: f64,
    pub air_accelerate: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Runner {
    pub id: i64,
    pub at: Vec3,
    pub velocity: Vec3,
    pub grounded: bool,
    /// The route point it is heading for.
    pub goal: i64,
}

/// One runner's command for the tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub yaw: f64,
    /// Forward, -1 to 1.
    pub forward: f64,
    pub walk: bool,
    pub crouch: bool,
    /// Got nowhere for a second: jump.
    pub unstick: bool,
    /// At a take-off for the point it was heading for: jump, unless the game says it fumbles.
    pub take_off: bool,
    pub goal: i64,
}

/// `Vector2(x, z)` of two components read as `f64`.
fn flat(x: f64, z: f64) -> (f32, f32) {
    (x as f32, z as f32)
}

fn long((x, y): (f32, f32)) -> f64 {
    f64::from((x * x + y * y).sqrt())
}

fn unit((x, y): (f32, f32)) -> (f32, f32) {
    let l = x * x + y * y;
    if l == 0.0 {
        return (x, y);
    }
    let l = l.sqrt();
    (x / l, y / l)
}

fn wide(a: f32, b: f32) -> f64 {
    f64::from(a) - f64::from(b)
}

fn level(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// The yaw that faces along `v`, in degrees.
fn facing(v: Vec3) -> f64 {
    rad_to_deg((-f64::from(v.x)).atan2(-f64::from(v.z)))
}

fn speed(runner: &Runner) -> f64 {
    long((runner.velocity.x, runner.velocity.z))
}

/// The route and what each runner remembers between ticks.
#[derive(Clone, Debug, Default)]
pub struct Bots {
    pub route: Vec<Point>,
    /// The middle of what a bot just landed on, while it steps back to it before the next jump.
    settle: HashMap<i64, Vec3>,
    /// Where a bot was a second ago, and when that was.
    marks: HashMap<i64, (Vec3, i64)>,
}

impl Bots {
    pub fn forget(&mut self, id: i64) {
        self.settle.remove(&id);
        self.marks.remove(&id);
    }

    /// What `runner` does this tick. `floor` says whether there is something to stand on under a point. `None`
    /// without a route.
    pub fn steer(
        &mut self,
        runner: &Runner,
        rules: &Rules,
        floor: &mut impl FnMut(Vec3) -> bool,
    ) -> Option<Step> {
        let last = self.route.len().checked_sub(1)?;
        let index = usize::try_from(runner.goal).unwrap_or(0).min(last);
        let point = self.route[index];
        let jumps_next = self.route.get(index + 1).is_some_and(|next| next.jump);
        let toward = level(point.at - runner.at);
        let away = f64::from(toward.length());
        let mut step = Step {
            yaw: facing(toward),
            forward: 1.0,
            walk: point.walk,
            crouch: point.crouch,
            unstick: false,
            take_off: false,
            goal: runner.goal,
        };

        if !point.jump && jumps_next && away > 1.0 && away < 6.0 {
            cancel_drift(runner, rules, toward, &mut step);
        }
        if runner.grounded && self.settles(runner, &mut step) {
            return Some(step);
        }
        let below = f64::from(runner.at.y) < f64::from(point.at.y) - BELOW;
        if point.jump {
            if !runner.grounded {
                land_on(runner, rules, point.at, &mut step);
            } else if away > point.reach + 0.5 || below {
                step.take_off = takes_off(runner, rules, toward, floor);
            }
        }
        step.unstick = self.is_stuck(runner, rules, &step);

        // A landing is reached on its own level, on both feet.
        if away > point.reach || (point.jump && (!runner.grounded || below)) {
            return Some(step);
        }
        if point.jump && jumps_next {
            self.settle.insert(runner.id, point.at);
        }
        step.goal = index as i64 + 1;
        Some(step)
    }

    /// Just landed: brakes, then goes back to the middle for a run-up. True while it is doing so.
    fn settles(&mut self, runner: &Runner, step: &mut Step) -> bool {
        let Some(middle) = self.settle.get(&runner.id).copied() else {
            return false;
        };
        if speed(runner) > 1.2 {
            step.yaw = facing(runner.velocity);
            step.forward = -1.0;
            return true;
        }
        let (x, z) = flat(wide(middle.x, runner.at.x), wide(middle.z, runner.at.z));
        let back = Vec3::new(x, 0.0, z);
        if f64::from(back.length()) > 0.35 {
            step.yaw = facing(back);
            step.walk = true;
            return true;
        }
        self.settle.remove(&runner.id);
        false
    }

    /// Whether the bot has been running for a second and got nowhere. Marks where it is once a second.
    fn is_stuck(&mut self, runner: &Runner, rules: &Rules, step: &Step) -> bool {
        let mark = self.marks.get(&runner.id).copied();
        if mark.is_some_and(|(_, tick)| rules.tick - tick < rules.tick_rate) {
            return false;
        }
        self.marks.insert(runner.id, (runner.at, rules.tick));
        mark.is_some_and(|(from, _)| {
            runner.grounded
                && step.forward != 0.0
                && long(flat(wide(runner.at.x, from.x), wide(runner.at.z, from.z))) < 0.4
        })
    }
}

/// Steers against sideways momentum carried down a staircase, which sails past a small stone at the bottom.
fn cancel_drift(runner: &Runner, rules: &Rules, toward: Vec3, step: &mut Step) {
    let heading = toward.normalized();
    let mut drift = level(runner.velocity);
    drift = drift - heading.scale(f64::from(drift.dot(heading)));
    if f64::from(drift.length()) > 0.5 {
        step.yaw = facing(heading.scale(rules.run_speed) - drift.scale(1.5));
    }
}

fn takes_off(
    runner: &Runner,
    rules: &Rules,
    toward: Vec3,
    floor: &mut impl FnMut(Vec3) -> bool,
) -> bool {
    let heading = toward.normalized();
    let airtime = 2.0 * (2.0 * rules.jump_height / maxf(rules.gravity, 0.1)).sqrt();
    let fast_enough = speed(runner) * airtime >= f64::from(toward.length()) - 0.3;
    let mut stands = |ahead: f64| floor(runner.at + heading.scale(ahead));
    // Two probes for the gap, because a seam between floor pieces misses for one tick.
    !stands(EDGE) || (fast_enough && !stands(GAP_NEAR) && !stands(GAP_FAR))
}

/// Brakes a bot in the air that would carry past `target`: the constant `2 * over / t^2` that removes the overshoot in
/// the time left.
fn land_on(runner: &Runner, rules: &Rules, target: Vec3, step: &mut Step) {
    let velocity = level(runner.velocity);
    let to_target = flat(wide(target.x, runner.at.x), wide(target.z, runner.at.z));
    if f64::from(velocity.length()) < 0.3 || long(to_target) > 7.0 {
        return;
    }
    // Not going at the target: a drift, not a jump that can carry past it.
    let (going, wanted) = (unit((velocity.x, velocity.z)), unit(to_target));
    if f64::from(going.0 * wanted.0 + going.1 * wanted.1) < 0.5 {
        return;
    }
    let up = f64::from(runner.velocity.y);
    let root = up * up - 2.0 * rules.gravity * wide(target.y, runner.at.y);
    if root < 0.0 {
        return;
    }
    let falls_in = (up + root.sqrt()) / rules.gravity;
    if falls_in <= 0.02 {
        step.forward = 0.0;
        return;
    }
    let heading = velocity.normalized();
    let landing = runner.at + velocity.scale(falls_in);
    let (x, z) = flat(wide(landing.x, target.x), wide(landing.z, target.z));
    let over = f64::from(Vec3::new(x, 0.0, z).dot(heading));
    step.yaw = facing(heading);
    if over <= 0.2 {
        step.forward = 0.0;
        return;
    }
    let brake = 2.0 * over / (falls_in * falls_in);
    let full = rules.air_accelerate * rules.run_speed;
    step.forward = -clampf(brake / maxf(full, 0.01), 0.05, 1.0);
}

/// A trap a stand-in activator could go and press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Button {
    pub trap: i32,
    /// The middle of the trap's reach, and its near side along -Z.
    pub centre: Vec3,
    pub from_z: f32,
    /// How far along the route the trap is, or negative on a course without one.
    pub along: i32,
    /// Seconds until the activator is at its button.
    pub arrive: f64,
}

/// The button reached in time with a runner closest to its trap, else the least late; -1 with no runner before any.
/// `runners` are positions and how far along the route each is.
pub fn choose_button(buttons: &[Button], runners: &[(Vec3, i32)], run_speed: f64) -> i32 {
    let mut best = -1;
    let mut best_score = f64::INFINITY;
    for button in buttons {
        for (at, along) in runners {
            let passed = if button.along >= 0 {
                button.along < *along
            } else {
                f64::from(button.from_z) > f64::from(at.z) + 0.5
            };
            if passed {
                continue;
            }
            let distance = f64::from(at.distance_to(button.centre));
            let late = maxf(button.arrive - distance / maxf(run_speed, 0.1) - 1.0, 0.0);
            let score = late * 100.0 + distance * 0.001;
            if score < best_score {
                best_score = score;
                best = button.trap;
            }
        }
    }
    best
}
