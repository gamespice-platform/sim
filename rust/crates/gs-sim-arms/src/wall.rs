//! What a held gun does against a wall (fc-weapons' `AwWallSlam`): how deep the muzzle is, which surfaces count,
//! and the barrel's settled turn. The rays are the caller's; this is the arithmetic between them, to the bit.

use gs_sim_math::{Vec3, Xform, clampf, maxf, minf, rad_to_deg};

/// `AwWallSlam.FLOOR_NEAR`, `TILT_DEG_PER_M` and `MAX_TILT_DEG`.
const FLOOR_NEAR: f64 = 0.8;
const TILT_DEG_PER_M: f64 = 120.0;
const MAX_TILT_DEG: f64 = 20.0;

fn deg_to_rad(d: f64) -> f64 {
    d * (std::f64::consts::PI / 180.0)
}

/// `AwWallSlam.obstruction`: metres the muzzle at `reach` is past a surface at `hit` (infinite for none).
pub fn obstruction(reach: f64, hit: f64, margin: f64, cap: f64) -> f64 {
    if !hit.is_finite() || !reach.is_finite() {
        return 0.0;
    }
    clampf(reach + margin - hit, 0.0, cap)
}

/// `AwWallSlam.reach_of`.
pub fn reach_of(muzzle_distance: f64, view_scale: f64, share: f64) -> f64 {
    muzzle_distance / maxf(view_scale, 0.1) * maxf(share, 0.0)
}

/// Degrees `forward` looks below level.
pub fn pitch_down(forward: Vec3) -> f64 {
    rad_to_deg(clampf(-f64::from(forward.y), -1.0, 1.0).asin())
}

/// `AwWallSlam._ignored_surface`: a floor or ceiling the gun is not meant to react to.
pub fn ignored_surface(n: Vec3, rise: f64, pitch_down: f64, floor_look: f64) -> bool {
    let up = f64::from(n.y);
    if up > 0.7 {
        return pitch_down < floor_look && rise < -FLOOR_NEAR;
    }
    up < -0.7 && -pitch_down < floor_look
}

/// The four side rays' offsets in `AwWallSlam.probe_sides`' order: up, down, left, right.
pub fn side_offsets(eye: &Xform) -> [Vec3; 4] {
    let col = |f: fn(Vec3) -> f32| Vec3::new(f(eye.rows[0]), f(eye.rows[1]), f(eye.rows[2]));
    let (x, y) = (col(|r| r.x), col(|r| r.y));
    [y, -y, -x, x]
}

/// The speed (m/s) at which a closing or sideways push has its whole effect.
const FAST_SPEED: f64 = 5.0;

/// What the probe found, and the numbers `AwWallSlam.barrel_turn` turns it with.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turn {
    pub depth: f64,
    /// Up, down, left, right.
    pub sides: [f64; 4],
    pub muzzle: Vec3,
    pub speed: f64,
    pub aim: f64,
    pub retract: f64,
    pub tilt: f64,
    pub impulse: f64,
    pub cap: f64,
    pub lean: f64,
    /// Speed into the wall: a fast approach tips the barrel less. 0 for a gun that does not report it.
    pub closing: f64,
    /// Speed along the wall, right positive. 0 for a gun that does not report it.
    pub lateral: f64,
}

/// The rotation the settled spring holds.
pub fn barrel(t: &Turn) -> Xform {
    let amount = minf(
        t.depth + clampf(t.speed * 0.012, 0.0, 0.1) * t.impulse,
        t.cap,
    );
    let [up, down, left, right] = t.sides;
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
    let over = maxf(-f64::from(t.muzzle.z), 0.05) as f32;
    let (gx, gy) = (f64::from(t.muzzle.x / over), f64::from(t.muzzle.y / over));
    let base_v = 0.3 + clampf(-gy / 0.15, -1.0, 1.0) * 0.6;
    let base_h = clampf(gx / 0.15, -1.0, 1.0) * 0.5;
    let lean_x = f64::from(clampf(h + base_h, -1.0, 1.0) as f32);
    let lean_y = f64::from(clampf(v + base_v, -1.0, 1.0) as f32);
    let gain = maxf(t.lean, 0.0);
    let depth = amount * maxf(t.retract, 0.0) * (1.0 - clampf(t.aim, 0.0, 1.0));
    let tip = 1.0 + (lean_y - 1.0) * gain;
    let turn = lean_x * gain;
    let most = deg_to_rad(MAX_TILT_DEG);
    let tilt = depth * TILT_DEG_PER_M * maxf(t.tilt, 0.0);
    let fast = clampf(t.closing / FAST_SPEED, 0.0, 1.0);
    let shove = clampf(t.lateral / FAST_SPEED, -1.0, 1.0) * clampf(t.impulse, 0.0, 4.0);
    let pitch = clampf(
        deg_to_rad(tilt * (1.0 + (0.5 - 1.0) * fast) * tip),
        -most,
        most,
    );
    let yaw = clampf(
        deg_to_rad(tilt * 0.5 * (turn + shove * 0.6)),
        -most,
        most,
    );
    Xform::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), yaw as f32).mul(&Xform::from_axis_angle(
        Vec3::new(1.0, 0.0, 0.0),
        pitch as f32,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_is_zero_in_the_open_and_capped_in_the_wall() {
        assert_eq!(obstruction(1.0, f64::INFINITY, 0.03, 0.34), 0.0);
        assert_eq!(obstruction(1.0, 2.0, 0.03, 0.34), 0.0);
        assert_eq!(obstruction(1.0, 0.1, 0.03, 0.34), 0.34);
    }

    #[test]
    fn a_floor_counts_when_near_or_looked_at() {
        let floor = Vec3::new(0.0, 1.0, 0.0);
        assert!(ignored_surface(floor, -1.6, 0.0, 40.0));
        assert!(!ignored_surface(floor, -0.5, 0.0, 40.0));
        assert!(!ignored_surface(floor, -1.6, 50.0, 40.0));
        assert!(ignored_surface(-floor, 1.0, 0.0, 40.0));
        assert!(!ignored_surface(Vec3::new(1.0, 0.0, 0.0), 0.0, 0.0, 40.0));
    }

    #[test]
    fn aiming_holds_the_barrel_still_and_hip_tips_it_up() {
        let mut t = Turn {
            depth: 0.2,
            muzzle: Vec3::new(0.12, -0.1, -0.55),
            retract: 1.0,
            tilt: 1.0,
            impulse: 1.0,
            cap: 0.34,
            lean: 1.0,
            ..Default::default()
        };
        let up = barrel(&t).basis_xform(Vec3::new(0.0, 0.0, -1.0));
        assert!(up.y > 0.1, "{up:?}");
        t.aim = 1.0;
        let held = barrel(&t).basis_xform(Vec3::new(0.0, 0.0, -1.0));
        assert_eq!(held, Vec3::new(0.0, 0.0, -1.0));
    }
}
