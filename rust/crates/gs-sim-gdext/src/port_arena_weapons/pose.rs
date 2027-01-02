//! `AwWeaponPose`'s impulses and postures: a shot, a catch, an inspect, a reset, and the shares the view model sets.

use crate::names::{held, names, read, write};
use godot::prelude::*;

type Obj = Gd<Object>;

names!(Keys {
    tunables,
    rules,
    camera_share,
    inspect_keys,
    strain_shake,
    scope_sway,
    feel,
    breathing,
    _kick_rotation,
    _breath_time,
    _strain_time,
    _strain,
    _aim,
    _deploy,
    _reload,
    _sprint,
    _action,
    _charge,
    _charge_target,
    _inspect,
    _inspect_weight,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The fields a reset puts back to nothing; the rest are written by hand below.
const RESTED: [&str; 19] = [
    "_roll",
    "_strafe",
    "_bob_amount",
    "_run_shown",
    "_kick",
    "_kick_velocity",
    "_extra_pitch",
    "_extra_pitch_velocity",
    "_extra_back",
    "_extra_back_velocity",
    "_landing",
    "_charge",
    "_charge_target",
    "_strain",
    "_aim",
    "_inspect_weight",
    "_windup_f",
    "_windup_w",
    "_windup_hold",
];

const TAU: f64 = std::f64::consts::TAU;

fn num(of: &Obj, name: &StringName) -> f64 {
    read(of, name)
}

/// Whether nothing else has the hand: in hand, not reloading, aiming, sprinting or swinging, and no inspect left over.
fn at_rest(pose: &Obj, k: &Keys) -> bool {
    num(pose, &k._deploy) >= 1.0
        && num(pose, &k._reload) <= 0.0
        && num(pose, &k._aim) <= 0.0
        && num(pose, &k._sprint) <= 0.05
        && num(pose, &k._action) >= 1.0
        && num(pose, &k._inspect) >= 1.0
}

/// The idle breath at `time`, each axis in [-1, 1].
fn wave(time: f64) -> (f64, f64) {
    let t = time * TAU * 0.23;
    (
        (t * 0.83 + 1.3).sin() * 0.7 + (t * 1.9).sin() * 0.3,
        t.sin() * 0.75 + (t * 2.3 + 0.6).sin() * 0.25,
    )
}

/// The held charge's shake at `time`, before its size.
fn shake(time: f64) -> (f64, f64) {
    (
        (time * 47.0).sin() + 0.5 * (time * 83.0).sin(),
        (time * 59.0).sin() + 0.5 * (time * 97.0).sin(),
    )
}

/// Everything `AwWeaponPose` does outside its frame step.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAwPose {}

#[godot_api]
impl GSSimAwPose {
    /// `AwWeaponPose.punch`.
    #[func]
    fn punch(mut pose: Obj, recoil: Vector2, signed_yaw: bool) {
        crate::calls::hit("GSSimAwPose.punch");
        crate::gs_weapon::view_shot::punch_pose(&mut pose, recoil, signed_yaw);
    }

    /// `AwWeaponPose.catch`.
    #[func]
    fn catch(mut pose: Obj) {
        crate::gs_weapon::action::catch_stock(&mut pose);
    }

    /// `AwWeaponPose.inspect`: false when the hand is busy.
    #[func]
    fn inspect(mut pose: Obj) -> bool {
        KEYS.with(|k| {
            let keyed = held::<Object>(&pose, &k.tunables)
                .is_some_and(|t| crate::names::read_array(&t, &k.inspect_keys).len() >= 2);
            if !keyed || !at_rest(&pose, k) {
                return false;
            }
            write(&mut pose, &k._inspect, 0.0f64);
            write(&mut pose, &k._inspect_weight, 1.0f64);
            true
        })
    }

    /// `AwWeaponPose.cancel_inspect`.
    #[func]
    fn cancel_inspect(mut pose: Obj) {
        KEYS.with(|k| {
            let at = num(&pose, &k._inspect);
            if at < 1.0 {
                let weight = num(&pose, &k._inspect_weight).min(0.999);
                write(&mut pose, &k._inspect, at.max(0.0));
                write(&mut pose, &k._inspect_weight, weight);
            }
        });
    }

    /// `AwWeaponPose.view_punch`: degrees the camera turns, x pitch up, y yaw.
    #[func]
    fn view_punch(pose: Obj) -> Vector2 {
        KEYS.with(|k| {
            let kick: Vector3 = read(&pose, &k._kick_rotation);
            let share =
                held::<Object>(&pose, &k.tunables).map_or(0.0, |t| num(&t, &k.camera_share));
            Vector2::new(kick.x, kick.y) * share as f32
        })
    }

    /// `AwWeaponPose.set_deploy`.
    #[cfg(feature = "world_hold")]
    #[func]
    fn set_deploy(mut pose: Obj, fraction: f64) {
        crate::weapon_fx::reload_step::set_deploy(&mut pose, fraction);
    }

    /// A share from 0 to 1 into the field `name`; one that is not a number leaves `otherwise`.
    #[func]
    fn share(mut pose: Obj, name: StringName, fraction: f64, otherwise: f64) {
        let value = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            otherwise
        };
        write(&mut pose, &name, value);
    }

    /// `AwWeaponPose.set_charge`: a draw shows at once.
    #[func]
    fn set_charge(mut pose: Obj, fraction: f64) {
        KEYS.with(|k| {
            let target = if fraction.is_finite() {
                fraction.clamp(0.0, 1.0)
            } else {
                num(&pose, &k._charge_target)
            };
            let shown = num(&pose, &k._charge).max(target);
            write(&mut pose, &k._charge_target, target);
            write(&mut pose, &k._charge, shown);
        });
    }

    /// `AwWeaponPose.strain_shake`, in metres.
    #[func]
    fn strain_shake(pose: Obj) -> Vector3 {
        KEYS.with(|k| {
            let Some(t) = held::<Object>(&pose, &k.tunables) else {
                return Vector3::ZERO;
            };
            let aim = num(&pose, &k._aim);
            let amount = num(&pose, &k._strain).powf(1.7)
                * (1.0 + (0.4 - 1.0) * aim)
                * num(&pose, &k.feel).clamp(0.0, 1.0);
            let by = num(&t, &k.strain_shake) * amount / 1.5;
            let (x, y) = shake(num(&pose, &k._strain_time));
            Vector3::new((x * by) as f32, (y * by) as f32, 0.0)
        })
    }

    /// `AwWeaponPose.view_breath`: degrees, x yaw, y pitch.
    #[func]
    fn view_breath(pose: Obj, strength: f64) -> Vector2 {
        KEYS.with(|k| {
            if !read::<bool>(&pose, &k.breathing) {
                return Vector2::ZERO;
            }
            let sway = held::<Object>(&pose, &k.rules).map_or(0.0, |r| num(&r, &k.scope_sway));
            let by = 0.35
                * strength.clamp(0.0, 1.0)
                * sway.clamp(0.0, 2.0)
                * num(&pose, &k.feel).max(0.0);
            let (x, y) = wave(num(&pose, &k._breath_time));
            let out = Vector2::new((x * by) as f32, (y * by) as f32);
            if out.is_finite() { out } else { Vector2::ZERO }
        })
    }

    /// `AwWeaponPose.reset`: every spring at rest.
    #[func]
    fn reset(mut pose: Obj) {
        for name in RESTED {
            pose.set(name, &0.0f64.to_variant());
        }
        for name in ["_action", "_inspect"] {
            pose.set(name, &1.0f64.to_variant());
        }
        pose.set("_windup_target", &(-1.0f64).to_variant());
        pose.set("_sway", &Vector2::ZERO.to_variant());
        pose.set("_kick_rotation", &Vector3::ZERO.to_variant());
        pose.set("_kick_rotation_velocity", &Vector3::ZERO.to_variant());
    }
}
