//! `GSSimAimAssist`: GameSpice Mobile's pull towards the enemy nearest the crosshair, once a frame.
//!
//! The settings are the `GSMobileAimAssist`'s own, read each call. Angles are the sampler's degrees.

pub(crate) mod controls;
use godot::prelude::*;

use crate::names::{names, read, write};

names!(Keys {
    cone_deg,
    rate_deg_s,
    max_range,
    last_target
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAimAssist {}

#[godot_api]
impl GSSimAimAssist {
    /// The target nearest the crosshair inside the cone and range, or -1.
    #[func]
    fn pick(
        &self,
        assist: Gd<Object>,
        eye: Vector3,
        yaw: f64,
        pitch: f64,
        targets: PackedVector3Array,
    ) -> i64 {
        crate::calls::hit("GSSimAimAssist.pick");
        let (cone, range) = KEYS.with(|keys| {
            (
                read::<f64>(&assist, &keys.cone_deg),
                read::<f64>(&assist, &keys.max_range),
            )
        });
        nearest(eye, forward(yaw, pitch), targets.as_slice(), cone, range)
            .map_or(-1, |index| index as i64)
    }

    /// The (yaw, pitch) after `delta` seconds of pull; `last_target` says what pulled.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &self,
        mut assist: Gd<Object>,
        eye: Vector3,
        yaw: f64,
        pitch: f64,
        targets: PackedVector3Array,
        strength: f64,
        delta: f64,
    ) -> Vector2 {
        crate::calls::hit("GSSimAimAssist.step");
        KEYS.with(|keys| {
            let still = Vector2::new(yaw as f32, pitch as f32);
            let cone: f64 = read(&assist, &keys.cone_deg);
            let range: f64 = read(&assist, &keys.max_range);
            let found = if strength <= 0.0 || delta <= 0.0 {
                None
            } else {
                nearest(eye, forward(yaw, pitch), targets.as_slice(), cone, range)
            };
            write(
                &mut assist,
                &keys.last_target,
                found.map_or(-1, |index| index as i64),
            );
            let Some(index) = found else {
                return still;
            };
            let to = targets.as_slice()[index] - eye;
            let want = angles(to);
            let off = Vector2::new(
                wrap(f64::from(want.x) - yaw) as f32,
                (f64::from(want.y) - pitch) as f32,
            );
            let angle = f64::from(off.length());
            if angle < 0.0001 {
                return still;
            }
            let rate: f64 = read(&assist, &keys.rate_deg_s);
            let fade = (1.0 - angle / cone.max(0.01)).clamp(0.0, 1.0);
            let turn = angle.min(strength.clamp(0.0, 1.0) * rate * delta * (0.35 + 0.65 * fade));
            let moved = off / angle as f32 * turn as f32;
            Vector2::new(
                wrap(yaw + f64::from(moved.x)) as f32,
                (pitch + f64::from(moved.y)) as f32,
            )
        })
    }
}

/// The unit forward vector of a view (GSFpsSampler's convention).
fn forward(yaw: f64, pitch: f64) -> Vector3 {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    Vector3::new(
        (-y.sin() * p.cos()) as f32,
        p.sin() as f32,
        (-y.cos() * p.cos()) as f32,
    )
}

/// The (yaw, pitch) in degrees that look along `to`.
fn angles(to: Vector3) -> Vector2 {
    let flat = f64::from(Vector2::new(to.x, to.z).length());
    Vector2::new(
        f64::from(-to.x).atan2(f64::from(-to.z)).to_degrees() as f32,
        f64::from(to.y).atan2(flat).to_degrees() as f32,
    )
}

fn nearest(
    eye: Vector3,
    forward: Vector3,
    targets: &[Vector3],
    cone: f64,
    range: f64,
) -> Option<usize> {
    let mut best = None;
    let mut best_cos = cone.to_radians().cos();
    for (index, target) in targets.iter().enumerate() {
        let to = *target - eye;
        let away = to.length();
        if f64::from(away) < 0.01 || f64::from(away) > range {
            continue;
        }
        let cos = f64::from(forward.dot(to / away));
        if cos > best_cos {
            best_cos = cos;
            best = Some(index);
        }
    }
    best
}

/// An angle in degrees brought into -180 to 180.
fn wrap(angle: f64) -> f64 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}
