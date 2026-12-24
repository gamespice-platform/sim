//! The spring that holds a gun off a wall (fc-weapons' `AwWallSlam` `aim_at`, `set_lean`, `step` and `offset`), and
//! the move it gives the drawn gun. `f32` where the script stored a `Vector2` or `Vector3`, `f64` elsewhere.

use gs_sim_math::{Vec3, Xform, clampf, lerp_f32, maxf, minf};

/// Floats [`Spring::read`] takes and [`Spring::write`] gives.
pub const STATE: usize = 15;
/// Floats [`Push::read`] takes.
pub const PUSH: usize = 10;

const MAX_TILT_DEG: f64 = 20.0;
const TILT_DEG_PER_M: f64 = 120.0;
const MAX_BACK: f64 = 0.3;
const FAST_SPEED: f64 = 5.0;
const CLOSING_RATE: f64 = 10.0;
const LONGEST: f64 = 0.25;
const TICK: f64 = 1.0 / 120.0;

/// `AwWallSlam`'s fields, in the order they are packed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub lateral: f64,
    pub amount: f64,
    pub velocity: f64,
    pub normal: Vec3,
    pub facing: f64,
    pub closing: f64,
    pub closing_target: f64,
    pub lateral_target: f64,
    pub lean: [f32; 2],
    pub lean_target: [f32; 2],
    pub lean_gain: f64,
}

/// One frame's numbers: how fast the player goes, and the gun's `wall_*` row.
#[derive(Clone, Copy, Debug, Default)]
pub struct Push {
    pub seen: bool,
    pub speed: f64,
    pub strafe: f64,
    pub impulse: f64,
    pub cap: f64,
    pub lean: f64,
    pub stiffness: f64,
    pub damping: f64,
    pub lean_rate: f64,
    pub delta: f64,
}

/// How the drawn gun answers the spring: `AwWallSlam.offset`'s arguments.
#[derive(Clone, Copy, Debug, Default)]
pub struct Give {
    pub retract: f64,
    pub tilt: f64,
    pub push: f64,
    pub nudge: f64,
    pub guard: f64,
    pub impulse: f64,
    pub lens_share: f64,
}

fn deg_to_rad(d: f64) -> f64 {
    d * (std::f64::consts::PI / 180.0)
}

fn lerpf(from: f64, to: f64, weight: f64) -> f64 {
    from + (to - from) * weight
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

/// `AwWeaponPose.lens_turn`.
fn lens_turn(angle: f64, share: f64) -> f64 {
    if share >= 1.0 {
        angle
    } else {
        clampf(angle.sin() * share, -1.0, 1.0).asin()
    }
}

impl Default for Spring {
    fn default() -> Self {
        Self {
            lateral: 0.0,
            amount: 0.0,
            velocity: 0.0,
            normal: Vec3::default(),
            facing: 1.0,
            closing: 0.0,
            closing_target: 0.0,
            lateral_target: 0.0,
            lean: [0.0, 1.0],
            lean_target: [0.0, 1.0],
            lean_gain: 1.0,
        }
    }
}

impl Push {
    /// `seen, speed, strafe, impulse, max, lean, stiffness, damping, lean_rate, delta`.
    pub fn read(row: &[f64]) -> Option<Self> {
        let row: &[f64; PUSH] = row.try_into().ok()?;
        Some(Self {
            seen: row[0] != 0.0,
            speed: row[1],
            strafe: row[2],
            impulse: row[3],
            cap: row[4],
            lean: row[5],
            stiffness: row[6],
            damping: row[7],
            lean_rate: row[8],
            delta: row[9],
        })
    }
}

impl Give {
    pub fn read(row: &[f64]) -> Option<Self> {
        let &[retract, tilt, push, nudge, guard, impulse, lens_share] = row else {
            return None;
        };
        Some(Self {
            retract,
            tilt,
            push,
            nudge,
            guard,
            impulse,
            lens_share,
        })
    }
}

impl Spring {
    pub fn read(row: &[f64]) -> Option<Self> {
        let r: &[f64; STATE] = row.try_into().ok()?;
        Some(Self {
            lateral: r[0],
            amount: r[1],
            velocity: r[2],
            normal: Vec3::new(r[3] as f32, r[4] as f32, r[5] as f32),
            facing: r[6],
            closing: r[7],
            closing_target: r[8],
            lateral_target: r[9],
            lean: [r[10] as f32, r[11] as f32],
            lean_target: [r[12] as f32, r[13] as f32],
            lean_gain: r[14],
        })
    }

    pub fn write(&self) -> [f64; STATE] {
        [
            self.lateral,
            self.amount,
            self.velocity,
            f64::from(self.normal.x),
            f64::from(self.normal.y),
            f64::from(self.normal.z),
            self.facing,
            self.closing,
            self.closing_target,
            self.lateral_target,
            f64::from(self.lean[0]),
            f64::from(self.lean[1]),
            f64::from(self.lean_target[0]),
            f64::from(self.lean_target[1]),
            self.lean_gain,
        ]
    }

    /// One frame of `AwViewModel._advance_wall`: `hit` is the probe's row, `to_muzzle` the way from the eye.
    pub fn settle(&mut self, hit: &[f64; 8], eye: &Xform, to_muzzle: Vec3, p: &Push) {
        let mut target = 0.0;
        if p.seen {
            target = hit[0];
            if target > 0.0 {
                target = minf(
                    target + clampf(p.speed * 0.012, 0.0, 0.1) * p.impulse,
                    p.cap,
                );
            }
            let normal = Vec3::new(hit[1] as f32, hit[2] as f32, hit[3] as f32);
            self.aim_at(normal, p.speed, p.strafe);
            self.set_lean(
                [hit[4], hit[5], hit[6], hit[7]],
                screen_offset(eye, to_muzzle),
                p.lean,
            );
        }
        self.step(target, p);
    }

    fn aim_at(&mut self, normal: Vec3, speed: f64, strafe: f64) {
        self.lateral_target = strafe;
        self.normal = normal;
        self.facing = if normal == Vec3::default() {
            1.0
        } else {
            clampf(f64::from(normal.z), 0.0, 1.0)
        };
        self.closing_target = speed * self.facing;
    }

    fn set_lean(&mut self, [up, down, left, right]: [f64; 4], gun: [f32; 2], gain: f64) {
        let (vsum, hsum) = (up + down, left + right);
        let v = if vsum > 0.002 {
            (down - up) / vsum
        } else {
            0.0
        };
        let h = if hsum > 0.002 {
            (right - left) / hsum
        } else {
            0.0
        };
        let base_v = 0.3 + clampf(-f64::from(gun[1]) / 0.15, -1.0, 1.0) * 0.6;
        let base_h = clampf(f64::from(gun[0]) / 0.15, -1.0, 1.0) * 0.5;
        self.lean_target = [
            clampf(h + base_h, -1.0, 1.0) as f32,
            clampf(v + base_v, -1.0, 1.0) as f32,
        ];
        self.lean_gain = maxf(gain, 0.0);
    }

    fn step(&mut self, target: f64, p: &Push) {
        let whole = clampf(p.delta, 0.0, LONGEST);
        let ease = (1.0 - (-maxf(p.lean_rate, 0.0) * whole).exp()) as f32;
        for i in 0..2 {
            self.lean[i] = lerp_f32(self.lean[i], self.lean_target[i], ease);
        }
        let follow = 1.0 - (-CLOSING_RATE * whole).exp();
        self.closing = lerpf(self.closing, self.closing_target, follow);
        self.lateral = lerpf(self.lateral, self.lateral_target, follow);
        let mut left = whole;
        while left > 0.0 {
            let h = minf(left, TICK);
            self.velocity += (p.stiffness * (target - self.amount) - p.damping * self.velocity) * h;
            self.amount += self.velocity * h;
            left -= h;
        }
        if self.amount < 0.0 {
            self.amount = 0.0;
            self.velocity = maxf(self.velocity, 0.0);
        }
        if target == 0.0 && self.amount < 0.0005 && self.velocity.abs() < 0.005 {
            self.amount = 0.0;
            self.velocity = 0.0;
        }
    }

    /// `AwWallSlam.offset`.
    pub fn offset(&self, g: &Give) -> Xform {
        let keep = 1.0 - clampf(g.guard, 0.0, 1.0);
        let fast = clampf(self.closing / FAST_SPEED, 0.0, 1.0);
        let depth = self.amount * maxf(g.retract, 0.0) * keep;
        let back = minf(depth * g.push * lerpf(0.7, 1.4, fast), MAX_BACK);
        let gain = self.lean_gain;
        let tip = 1.0 + (f64::from(self.lean[1]) - 1.0) * gain;
        let turn = f64::from(self.lean[0]) * gain;
        let up = depth * g.nudge * (1.0 - fast) * 0.5 * tip;
        let shove = clampf(self.lateral / FAST_SPEED, -1.0, 1.0) * clampf(g.impulse, 0.0, 4.0);
        let side = -signf(f64::from(self.normal.x)) * depth * g.nudge * (1.0 - self.facing) * 0.8
            - turn * depth * g.nudge * 0.5
            - shove * depth * 0.3;
        let most = deg_to_rad(MAX_TILT_DEG);
        let tilt = depth * TILT_DEG_PER_M * maxf(g.tilt, 0.0);
        let pitch = clampf(deg_to_rad(tilt * lerpf(1.0, 0.5, fast) * tip), -most, most);
        let yaw = clampf(deg_to_rad(tilt * 0.5 * (turn + shove * 0.6)), -most, most);
        let share = g.lens_share;
        let mut out = turn_about(Vec3::new(0.0, 1.0, 0.0), lens_turn(yaw, share)).mul(&turn_about(
            Vec3::new(1.0, 0.0, 0.0),
            lens_turn(pitch, share),
        ));
        out.origin = Vec3::new((side * share) as f32, (up * share) as f32, back as f32);
        out
    }

    /// The gun's transform with the spring's move on it, turned about its `grip`.
    pub fn carry(&self, g: &Give, animated: &Xform, grip: Vec3) -> Xform {
        let slam = self.offset(g);
        let mut turn = slam;
        turn.origin = Vec3::default();
        shifted(grip + slam.origin)
            .mul(&turn)
            .mul(&shifted(-grip))
            .mul(animated)
    }
}

fn turn_about(axis: Vec3, angle: f64) -> Xform {
    Xform::from_axis_angle(axis, angle as f32)
}

fn shifted(origin: Vec3) -> Xform {
    Xform {
        origin,
        ..Xform::IDENTITY
    }
}

/// `AwViewModel._screen_offset`: where the muzzle is on screen, per metre of depth.
fn screen_offset(eye: &Xform, to_muzzle: Vec3) -> [f32; 2] {
    let local = eye.affine_inverse().basis_xform(to_muzzle);
    let depth = maxf(-f64::from(local.z), 0.05) as f32;
    [local.x / depth, local.y / depth]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALL: [f64; 8] = [0.2, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];

    fn push(seen: bool, delta: f64) -> Push {
        Push {
            seen,
            speed: 2.0,
            impulse: 1.0,
            cap: 0.34,
            lean: 1.0,
            stiffness: 260.0,
            damping: 30.0,
            lean_rate: 8.0,
            delta,
            ..Push::default()
        }
    }

    fn run(s: &mut Spring, hit: &[f64; 8], seen: bool, frames: usize) {
        for _ in 0..frames {
            let at = Vec3::new(0.05, -0.1, -0.6);
            s.settle(hit, &Xform::IDENTITY, at, &push(seen, 1.0 / 60.0));
        }
    }

    #[test]
    fn it_comes_to_rest_at_the_depth_and_back_at_zero() {
        let mut s = Spring::default();
        run(&mut s, &WALL, true, 300);
        assert!((s.amount - 0.224).abs() < 1e-6, "{}", s.amount);
        assert_eq!(s.facing, 1.0);
        run(&mut s, &WALL, false, 300);
        assert_eq!((s.amount, s.velocity), (0.0, 0.0));
    }

    #[test]
    fn the_row_is_the_state() {
        let mut s = Spring::default();
        run(&mut s, &WALL, true, 7);
        assert_eq!(Spring::read(&s.write()), Some(s));
        assert_eq!(Spring::read(&[0.0; 3]), None);
    }

    #[test]
    fn no_depth_leaves_the_gun_where_it_is() {
        let at = shifted(Vec3::new(0.1, -0.2, -0.3));
        let g = Give {
            retract: 1.0,
            tilt: 1.0,
            push: 1.0,
            lens_share: 1.0,
            ..Give::default()
        };
        let still = Spring::default().carry(&g, &at, Vec3::default());
        assert!((still.origin - at.origin).length() < 1e-6);
        let mut s = Spring::default();
        run(&mut s, &WALL, true, 300);
        assert!(s.carry(&g, &at, at.origin).origin.z > at.origin.z + 0.1);
    }
}
