//! `GSSimAnimAim` and `GSSimAnimFoot`: the smoothed aim offset and foot offset of `GSAnimationAim` and
//! `GSAnimationFoot`. The config is the script's `GSAnimationConfig`, read as it is now.

use std::f64::consts::PI;

use godot::prelude::*;
use gs_sim_math::wrapf;

use crate::names::{names, read};

names!(AimKeys {
    aim_max_yaw,
    aim_max_pitch,
    ik_half_life,
});

names!(FootKeys {
    foot_max_reach,
    ik_half_life,
});

/// Within [param most] either way; 0 is no limit.
fn limit(v: f64, most: f64) -> f64 {
    if most > 0.0 { v.clamp(-most, most) } else { v }
}

/// How far to go toward the wanted value in [param delta] seconds.
fn share(half_life: f64, delta: f64) -> f64 {
    if half_life > 0.0 {
        1.0 - 0.5_f64.powf(delta.max(0.0) / half_life)
    } else {
        1.0
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimAim {
    #[var]
    yaw: f64,
    #[var]
    pitch: f64,
    k: AimKeys,
}

#[godot_api]
impl GSSimAnimAim {
    /// Yaw and pitch of [param dir] seen from [param forward]; zero vectors give zero.
    #[func]
    fn angles_to(forward: Vector3, dir: Vector3) -> Vector2 {
        crate::calls::hit("GSSimAnimAim.angles_to");
        if forward.is_zero_approx() || dir.is_zero_approx() {
            return Vector2::ZERO;
        }
        let (f, d) = (forward.normalized(), dir.normalized());
        let yaw = |v: Vector3| f64::from(v.x).atan2(f64::from(v.z));
        let pitch = |v: Vector3| f64::from(v.y).clamp(-1.0, 1.0).asin();
        Vector2::new(
            wrapf(yaw(d) - yaw(f), -PI, PI) as f32,
            (pitch(d) - pitch(f)) as f32,
        )
    }

    /// Moves toward [param target] (yaw, pitch in radians) within the config's limits; the smoothed aim.
    #[func]
    fn step(&mut self, config: Gd<Object>, target: Vector2, delta: f64) -> Vector2 {
        crate::calls::hit("GSSimAnimAim.step");
        let k = &self.k;
        let yaw = limit(
            f64::from(target.x),
            read::<f64>(&config, &k.aim_max_yaw).to_radians(),
        );
        let pitch = limit(
            f64::from(target.y),
            read::<f64>(&config, &k.aim_max_pitch).to_radians(),
        );
        let t = share(read(&config, &k.ik_half_life), delta);
        self.yaw += (yaw - self.yaw) * t;
        self.pitch += (pitch - self.pitch) * t;
        Vector2::new(self.yaw as f32, self.pitch as f32)
    }

    /// Each bone's share of the aim, by relative weight.
    #[func]
    fn spread(&self, weights: PackedFloat32Array) -> PackedVector2Array {
        crate::calls::hit("GSSimAnimAim.spread");
        let total: f64 = weights.as_slice().iter().map(|w| f64::from(*w)).sum();
        let aim = Vector2::new(self.yaw as f32, self.pitch as f32);
        let part = |w: &f32| {
            if total > 0.0 {
                (f64::from(*w) / total) as f32
            } else {
                0.0
            }
        };
        weights.as_slice().iter().map(|w| aim * part(w)).collect()
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimFoot {
    #[var]
    offset: f64,
    k: FootKeys,
}

#[godot_api]
impl GSSimAnimFoot {
    /// Moves the foot's offset toward the ground a ray found, or back to the animation without a [param hit].
    #[func]
    fn step(
        &mut self,
        config: Gd<Object>,
        rest_y: f64,
        ground_y: f64,
        hit: bool,
        delta: f64,
    ) -> f64 {
        crate::calls::hit("GSSimAnimFoot.step");
        let want = if hit {
            limit(ground_y - rest_y, read(&config, &self.k.foot_max_reach))
        } else {
            0.0
        };
        self.offset += (want - self.offset) * share(read(&config, &self.k.ik_half_life), delta);
        self.offset
    }

    /// How far the hips drop so the lower foot still reaches.
    #[func]
    fn hip_drop(left: f64, right: f64) -> f64 {
        crate::calls::hit("GSSimAnimFoot.hip_drop");
        left.min(right).min(0.0)
    }
}
