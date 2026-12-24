//! gs-vehicle's `gs_vehicle_physics.gd`: the tracked, bike, boat and jet chassis and turret traverse over flat arrays.
//! The script is the spec; the operation order here is its, so the answers are its to the bit.

use gs_sim_math::{Vec3, clampf, maxf, minf, wrapf};

use crate::move_toward;

const RIGHT: usize = 0;
const UP: usize = 3;
const BACK: usize = 6;
const ORIGIN: usize = 9;
const LINEAR: usize = 12;
const ANGULAR: usize = 15;
const MASS: usize = 18;
const DT: usize = 19;
const INERTIA: usize = 20;
const GRAVITY: usize = 23;
const COM: usize = 24;
const THROTTLE: usize = 27;
const STEER: usize = 28;
const BRAKE: usize = 29;
const HANDBRAKE: usize = 30;
const PITCH: usize = 31;
const ROLL: usize = 32;
const YAW: usize = 33;
const BOOST: usize = 34;
const STUNT: usize = 35;
pub const PARAMS: usize = 36;
pub const ROWS: usize = 52;
pub const ROW: usize = 9;
pub const HEAD: usize = 7;
pub const MOUNT_ROW: usize = 11;

const WORLD_UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const PI: f64 = std::f64::consts::PI;

fn vec(a: &[f64], i: usize) -> Vec3 {
    Vec3::new(a[i] as f32, a[i + 1] as f32, a[i + 2] as f32)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    f64::from(a.dot(b))
}

fn force(out: &mut Vec<f64>, f: Vec3, arm: Vec3) {
    out.extend([f.x, f.y, f.z, arm.x, arm.y, arm.z].map(f64::from));
}

fn torque(out: &mut [f64], t: Vec3) {
    out[4] = f64::from(t.x);
    out[5] = f64::from(t.y);
    out[6] = f64::from(t.z);
}

fn rows(input: &[f64]) -> std::slice::Iter<'_, [f64; ROW]> {
    input[ROWS..].as_chunks::<ROW>().0.iter()
}

/// What every chassis reads of the body.
struct Body {
    right: Vec3,
    up: Vec3,
    back: Vec3,
    origin: Vec3,
    v: Vec3,
    w: Vec3,
    com: Vec3,
    mass: f64,
    dt: f64,
    g: f64,
}

impl Body {
    fn new(input: &[f64]) -> Self {
        Self {
            right: vec(input, RIGHT),
            up: vec(input, UP),
            back: vec(input, BACK),
            origin: vec(input, ORIGIN),
            v: vec(input, LINEAR),
            w: vec(input, ANGULAR),
            com: vec(input, COM),
            mass: input[MASS],
            dt: input[DT],
            g: input[GRAVITY],
        }
    }

    fn velocity_at(&self, point: Vec3) -> Vec3 {
        self.v + self.w.cross(point - self.com)
    }
}

fn load(b: &Body, row: &[f64], point_v: Vec3, normal: Vec3, length: f64, k: f64, c: f64) -> f64 {
    let closing = -dot(point_v, normal);
    let f = k * maxf(length - row[4], 0.0) + c * closing;
    let most = 6.0 * b.mass * b.g;
    clampf(f, 0.0, most)
}

/// The script's `_tyre`.
#[allow(clippy::too_many_arguments)]
fn tyre(
    point_v: Vec3,
    normal: Vec3,
    heading: Vec3,
    load_n: f64,
    mu: (f64, f64),
    target: f64,
    servo: f64,
    push: f64,
    brake: f64,
    share: f64,
    dt: f64,
) -> (Vec3, Vec3) {
    let along = (heading - normal.scale(dot(heading, normal))).normalized();
    let across = along.cross(normal);
    let u = dot(point_v, along);
    let v = dot(point_v, across);
    let mut fx = push
        + clampf((target - u) * share / dt * 0.25, -servo, servo)
        + clampf(-u * share / dt * 0.5, -brake, brake);
    let mut fy = -v * share / dt * 0.5;
    let ex = fx / maxf(mu.0 * load_n, 0.001);
    let ey = fy / maxf(mu.1 * load_n, 0.001);
    let over = (ex * ex + ey * ey).sqrt();
    if over > 1.0 {
        fx /= over;
        fy /= over;
    }
    (along.scale(fx), across.scale(fy))
}

/// `gs_vehicle_physics.gd::tracked`. `input` is at least [`ROWS`] long.
pub fn tracked(input: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; HEAD];
    let p = &input[PARAMS..ROWS];
    let b = Body::new(input);
    let forward = -b.back;
    let n = rows(input).count();
    let share = b.mass / n.max(1) as f64;
    let k = b.mass * b.g / (n.max(1) as f64 * maxf(p[7], 0.01));
    let c = 1.2 * (k * share).sqrt();
    let throttle = input[THROTTLE];
    let steer = input[STEER];
    let engaged = throttle.abs() > 0.01 || steer.abs() > 0.01;
    let wanted = -steer * p[5];
    let half = p[0];
    let top = p[1];
    let mut trim = 0.0;
    if engaged {
        trim = clampf(
            p[10] + (wanted - dot(b.w, b.up)) * half * 2.0 * b.dt,
            -top * 0.5,
            top * 0.5,
        );
    }
    out[0] = trim;
    let base = if throttle >= 0.0 {
        throttle * top
    } else {
        throttle * top * p[2]
    };
    let turn = -(wanted * half + trim);
    let mut left = 0usize;
    let mut right = 0usize;
    for row in rows(input) {
        if row[3] != 0.0 {
            if row[8] < 0.0 {
                left += 1;
            } else {
                right += 1;
            }
        }
    }
    let stop = maxf(
        input[BRAKE],
        if input[HANDBRAKE] != 0.0 { 1.0 } else { 0.0 },
    );
    for row in rows(input) {
        if row[3] == 0.0 {
            continue;
        }
        let point = vec(row, 0) - b.up.scale(row[4]);
        let normal = vec(row, 5);
        let point_v = b.velocity_at(point);
        let load_n = load(&b, row, point_v, normal, p[6], k, c);
        let side = row[8];
        let target = if side < 0.0 { base + turn } else { base - turn };
        let mut servo = 0.0;
        let mut brake = 0.0;
        if stop > 0.0 {
            brake = p[4] * stop / (left + right).max(1) as f64;
        } else if engaged {
            servo = p[3] * 0.5 / (if side < 0.0 { left } else { right }).max(1) as f64;
        } else {
            brake = 0.15 * b.mass * b.g / (left + right).max(1) as f64;
        }
        let (fx, fy) = tyre(
            point_v,
            normal,
            forward,
            load_n,
            (p[8], p[9]),
            target,
            servo,
            0.0,
            brake,
            share,
            b.dt,
        );
        force(&mut out, normal.scale(load_n) + fx + fy, point - b.origin);
    }
    out
}

/// `gs_vehicle_physics.gd::bike`.
pub fn bike(input: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; HEAD];
    let p = &input[PARAMS..ROWS];
    let b = Body::new(input);
    let forward = -b.back;
    let n = rows(input).count();
    let share = b.mass / n.max(1) as f64;
    let k = b.mass * b.g / (n.max(1) as f64 * maxf(p[5], 0.01));
    let c = 1.2 * (k * share).sqrt();
    let steering = p[2];
    let stop = maxf(
        input[BRAKE],
        if input[HANDBRAKE] != 0.0 { 1.0 } else { 0.0 },
    );
    let mut grounded = false;
    let mut rear = false;
    let mut tipping = 0.0;
    for row in rows(input) {
        if row[3] == 0.0 {
            continue;
        }
        grounded = true;
        let front = row[8] > 0.0;
        rear = rear || !front;
        let point = vec(row, 0) - b.up.scale(row[4]);
        let normal = vec(row, 5);
        let point_v = b.velocity_at(point);
        let load_n = load(&b, row, point_v, normal, p[4], k, c);
        let heading = if front {
            forward.scale(steering.cos()) + b.right.scale(steering.sin())
        } else {
            forward
        };
        let (fx, fy) = tyre(
            point_v,
            normal,
            heading,
            load_n,
            (p[6], p[6]),
            0.0,
            0.0,
            if front { 0.0 } else { p[0] },
            p[1] * stop / n.max(1) as f64,
            share,
            b.dt,
        );
        let arm = point - b.origin;
        let push = normal.scale(load_n) + fx;
        force(&mut out, push, arm);
        force(&mut out, fy, arm - b.up.scale(dot(point - b.com, b.up)));
        tipping += dot((point - b.com).cross(push), forward);
    }
    if f64::from(b.up.y) <= 0.25 {
        return out;
    }
    let inertia = vec(input, INERTIA);
    let roll = f64::from(-b.right.y).atan2(f64::from(b.up.y));
    let mut t = Vec3::default();
    if grounded {
        let u = dot(b.v, forward);
        let yaw_rate = u * steering.tan() / maxf(p[3], 0.1);
        let target = clampf((u * yaw_rate).atan2(b.g), -p[8], p[8]);
        let lean =
            f64::from(inertia.z) * (40.0 * (target - roll) - 12.0 * dot(b.w, forward)) - tipping;
        t = t + forward.scale(lean);
    } else {
        let level = f64::from(inertia.z) * (-10.0 * roll - 5.0 * dot(b.w, forward));
        t = t + forward.scale(level);
        let air = f64::from(inertia.x) * 4.0 * (input[PITCH] * p[9] - dot(b.w, b.right));
        t = t + b.right.scale(air);
    }
    if input[STUNT] != 0.0 && rear {
        let nose = clampf(f64::from(forward.y), -1.0, 1.0).asin();
        let lift = f64::from(inertia.x) * (30.0 * (p[7] - nose) - 10.0 * dot(b.w, b.right))
            + b.mass * b.g * p[10] * nose.cos();
        t = t + b.right.scale(lift);
    }
    torque(&mut out, t);
    out
}

/// `gs_vehicle_physics.gd::boat`.
pub fn boat(input: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; HEAD];
    let p = &input[PARAMS..ROWS];
    let b = Body::new(input);
    let n = rows(input).count();
    let share = b.mass / n.max(1) as f64;
    let draft = maxf(p[1], 0.05);
    let heave = 2.0 * p[6] * (share * share * b.g / draft).sqrt();
    let ahead = -b.back;
    let f = (ahead - WORLD_UP.scale(dot(ahead, WORLD_UP))).normalized();
    let s = f.cross(WORLD_UP);
    let mut wet = 0usize;
    let mut stern = 0usize;
    let mut sterns = 0usize;
    for row in rows(input) {
        let aft = row[8] > 0.0;
        if aft {
            sterns += 1;
        }
        if row[3] == 0.0 {
            continue;
        }
        let point = vec(row, 0);
        let depth = row[4] - f64::from(point.y);
        let sub = clampf(depth / (2.0 * draft), 0.0, 1.0);
        if sub <= 0.0 {
            continue;
        }
        wet += 1;
        if aft {
            stern += 1;
        }
        let point_v = b.velocity_at(point);
        let lift = share * b.g * 2.0 * sub - f64::from(point_v.y) * heave * minf(sub * 4.0, 1.0);
        let arm = point - b.origin;
        force(&mut out, WORLD_UP.scale(maxf(lift, 0.0)), arm);
        let u = dot(point_v, f);
        let across = dot(point_v, s);
        let drag = f.scale(-u * u.abs() * p[3] * share) + s.scale(-across * p[2] * share);
        force(
            &mut out,
            drag,
            arm - WORLD_UP.scale(dot(point - b.com, WORLD_UP)),
        );
    }
    let inertia = vec(input, INERTIA);
    if wet == 0 {
        if f64::from(b.v.y).abs() < 0.5 {
            let mut hold = (b.v - WORLD_UP.scale(f64::from(b.v.y))).scale(-b.mass / b.dt * 0.2);
            let most = 0.8 * b.mass * b.g;
            if f64::from(hold.length()) > most {
                hold = hold.normalized().scale(most);
            }
            force(&mut out, hold, b.com - b.origin);
            torque(&mut out, b.w.scale(-f64::from(inertia.y) / b.dt * 0.1));
        }
        return out;
    }
    let wetted = wet as f64 / n.max(1) as f64;
    let screw = stern as f64 / sterns.max(1) as f64;
    if stern > 0 {
        let u = dot(b.v, f);
        let thrust = p[0] * screw;
        let side = -p[4].sin() * (thrust + b.mass * p[5] * u * screw);
        let mut arm = b.back.scale(p[7]);
        arm = arm - WORLD_UP.scale(dot(b.origin + arm - b.com, WORLD_UP));
        force(&mut out, f.scale(thrust) + s.scale(side), arm);
    }
    let spin = WORLD_UP.scale(f64::from(b.w.y));
    let t = spin.scale(-f64::from(inertia.y) * 1.5 * wetted)
        + (b.w - spin).scale(-f64::from(inertia.x) * wetted);
    torque(&mut out, t);
    out
}

/// `gs_vehicle_physics.gd::jet`.
pub fn jet(input: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; HEAD];
    let p = &input[PARAMS..ROWS];
    let b = Body::new(input);
    let forward = -b.back;
    let n = rows(input).count();
    let share = b.mass / n.max(1) as f64;
    let k = b.mass * b.g / (n.max(1) as f64 * maxf(p[10], 0.01));
    let c = 1.6 * (k * share).sqrt();
    let lever = clampf(p[0] + input[THROTTLE] * p[14] * b.dt, 0.0, 1.0);
    out[0] = lever;
    let speed = f64::from(b.v.length());
    let nose = clampf(input[YAW] + input[STEER], -1.0, 1.0)
        * p[12]
        * (1.0 - 0.8 * minf(speed / 50.0, 1.0));
    let held_brake = input[HANDBRAKE] != 0.0 || (input[THROTTLE] < 0.0 && lever <= 0.0);
    let stop = maxf(input[BRAKE], if held_brake { 1.0 } else { 0.0 });
    let mut grounded = false;
    for row in rows(input) {
        if row[3] == 0.0 {
            continue;
        }
        grounded = true;
        let point = vec(row, 0) - b.up.scale(row[4]);
        let normal = vec(row, 5);
        let point_v = b.velocity_at(point);
        let load_n = load(&b, row, point_v, normal, p[9], k, c);
        let heading = if row[8] > 0.0 {
            forward.scale(nose.cos()) + b.right.scale(nose.sin())
        } else {
            forward
        };
        let brake = (p[11] * stop + 0.02 * b.mass * b.g) / n.max(1) as f64;
        let (fx, fy) = tyre(
            point_v,
            normal,
            heading,
            load_n,
            (0.8, 0.8),
            0.0,
            0.0,
            0.0,
            brake,
            share,
            b.dt,
        );
        let arm = point - b.origin;
        force(&mut out, normal.scale(load_n) + fx, arm);
        force(&mut out, fy, arm - b.up.scale(dot(point - b.com, b.up)));
    }
    let centre = b.com - b.origin;
    let mut thrust = p[1] * lever;
    if input[BOOST] != 0.0 {
        thrust = p[1] * p[2] * maxf(lever, 0.5);
    }
    force(&mut out, forward.scale(thrust), centre);
    let area = p[3];
    let stall = p[8];
    let mut alpha = 0.0f64;
    let mut beta = 0.0f64;
    if speed > 1.0 {
        let along = dot(b.v, forward);
        alpha = (-dot(b.v, b.up)).atan2(along);
        beta = dot(b.v, b.right).atan2(along.abs());
        let q = 0.6125 * speed * speed;
        let a = alpha.abs();
        let turn_sign = if alpha >= 0.0 { 1.0 } else { -1.0 };
        let mut cl = 0.15 + 4.5 * alpha;
        if a > stall {
            let peak = 0.15 + 4.5 * turn_sign * stall;
            let after = (2.0 * a).sin() * 0.7 * turn_sign;
            let t = clampf((a - stall) / 0.17, 0.0, 1.0);
            cl = peak + (after - peak) * t;
        }
        let hat = b.v.normalized();
        let across = alpha.sin();
        let cd = p[13] + 0.07 * cl * cl + across * across;
        let lift = b.right.cross(hat).normalized().scale(q * area * cl);
        let drag = hat.scale(-q * area * cd);
        let side = b.right.scale(-q * area * 1.5 * clampf(beta, -0.5, 0.5));
        force(&mut out, lift + drag + side, centre);
    }
    let mut authority = clampf(speed / maxf(p[7], 1.0), 0.0, 1.0);
    let stall_speed = (b.mass * b.g / maxf(0.6125 * area * (0.15 + 4.5 * stall), 0.001)).sqrt();
    let stalled = !grounded && (alpha.abs() > stall || speed < stall_speed * 0.95);
    if stalled {
        authority *= 0.4;
    }
    let mut pull = input[PITCH];
    if pull > 0.0 && alpha > stall * 0.9 {
        pull = 0.0;
    }
    let mut wanted = b.right.scale(pull * p[4] * authority);
    wanted = wanted + forward.scale(input[ROLL] * p[5] * authority);
    wanted = wanted + b.up.scale(-input[YAW] * p[6] * authority);
    let d = wanted - b.w;
    let inertia = vec(input, INERTIA);
    let mut t = Vec3::default();
    if grounded {
        if input[PITCH] != 0.0 {
            t = b
                .right
                .scale(dot(d, b.right) * f64::from(inertia.x) * 5.0 * authority);
        }
    } else {
        let held = maxf(authority, 0.05) * 5.0;
        t = b.right.scale(dot(d, b.right) * f64::from(inertia.x) * held);
        t = t + forward.scale(dot(d, forward) * f64::from(inertia.z) * held);
        t = t + b.up.scale(dot(d, b.up) * f64::from(inertia.y) * held);
        t = t + b.up.scale(-beta * f64::from(inertia.y) * 2.0 * authority);
        if stalled {
            t = t + b.right.scale(-f64::from(inertia.x) * 0.8);
        }
    }
    torque(&mut out, t);
    out
}

/// `gs_vehicle_physics.gd::mounts`, in place.
pub fn mounts(out: &mut [f64], delta: f64) {
    for row in out.as_chunks_mut::<MOUNT_ROW>().0 {
        let most = row[4] * delta;
        let limit = row[5];
        if limit >= PI {
            let diff = wrapf(row[2] - row[0], -PI, PI);
            row[0] = wrapf(row[0] + clampf(diff, -most, most), -PI, PI);
        } else {
            row[0] = move_toward(row[0], clampf(wrapf(row[2], -PI, PI), -limit, limit), most);
        }
        row[1] = move_toward(row[1], clampf(row[3], row[6], row[7]), most);
        row[8] = maxf(row[8] - delta, 0.0);
        row[10] = 0.0;
        if row[9] > 0.0 {
            row[9] = maxf(row[9] - delta, 0.0);
            if row[9] == 0.0 {
                row[10] = 1.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level body facing -Z, 1000 kg, at rest.
    fn level(rows: usize) -> Vec<f64> {
        let mut input = vec![0.0; ROWS + rows * ROW];
        input[RIGHT] = 1.0;
        input[UP + 1] = 1.0;
        input[BACK + 2] = 1.0;
        input[MASS] = 1000.0;
        input[DT] = 1.0 / 60.0;
        input[INERTIA..INERTIA + 3].fill(1000.0);
        input[GRAVITY] = 9.8;
        input
    }

    #[test]
    fn a_jet_pulls_rolls_and_yaws_the_way_it_is_asked() {
        let mut input = level(0);
        input[LINEAR + 2] = -200.0;
        input[PARAMS + 1] = 10000.0;
        input[PARAMS + 3] = 5.0;
        input[PARAMS + 4..PARAMS + 7].fill(1.0);
        input[PARAMS + 7] = 100.0;
        input[PARAMS + 8] = 0.3;
        input[PITCH] = 1.0;
        assert!(jet(&input)[4] > 0.0, "nose up is about right");
        input[PITCH] = 0.0;
        input[ROLL] = 1.0;
        assert!(jet(&input)[6] < 0.0, "right wing down is about forward");
        input[ROLL] = 0.0;
        input[YAW] = 1.0;
        assert!(jet(&input)[5] < 0.0, "nose right is about down");
    }

    #[test]
    fn a_turret_takes_the_short_way_and_stops_at_its_limit() {
        let mut row = [3.0, 0.0, -3.0, 2.0, 0.1, PI, -0.5, 0.5, 0.0, 0.0, 0.0];
        mounts(&mut row, 1.0);
        assert!(row[0] > 3.0 && row[1] == 0.1, "{row:?}");
        let mut row = [0.0, 0.0, 3.0, 0.0, 10.0, 1.0, -0.5, 0.5, 0.0, 0.5, 0.0];
        mounts(&mut row, 1.0);
        assert_eq!((row[0], row[10]), (1.0, 1.0));
    }
}
