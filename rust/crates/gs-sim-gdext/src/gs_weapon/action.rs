//! Start a swing or launch a throw from the hand's current pose.
use super::rig_hooks::GSSimRigHooks;
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
static POSE: Stock = Stock::new(
    "aw_weapon_pose.gd",
    &[
        "swing",
        "throw",
        "_start_action",
        "_windup_sample",
        "_windup_shown",
        "_tap_keys",
        "catch",
    ],
);

fn sample(keys: &VarArray, time: f64, field: usize) -> Vector3 {
    if keys.len() < 2 || !time.is_finite() {
        return Vector3::ZERO;
    }
    let t = time.clamp(0.0, 1.0);
    let row = |i| keys.at(i).to::<VarArray>();
    let mut i = 0;
    while i < keys.len() - 2 && t > row(i + 1).at(0).to::<f64>() {
        i += 1
    }
    let a = row(i);
    let b = row(i + 1);
    let t1 = a.at(0).to::<f64>();
    let t2 = b.at(0).to::<f64>();
    let span = t2 - t1;
    let p1 = a.at(field).to::<Vector3>();
    let p2 = b.at(field).to::<Vector3>();
    if span <= 0.0001 {
        return p2;
    }
    let u = ((t - t1) / span).clamp(0.0, 1.0) as f32;
    let mut m1 = Vector3::ZERO;
    let mut m2 = Vector3::ZERO;
    if i > 0 {
        let first = row(i - 1);
        m1 = (p2 - first.at(field).to::<Vector3>())
            / (t2 - first.at(0).to::<f64>()).max(0.0001) as f32
            * span as f32;
    }
    if i + 2 < keys.len() {
        let last = row(i + 2);
        m2 = (last.at(field).to::<Vector3>() - p1)
            / (last.at(0).to::<f64>() - t1).max(0.0001) as f32
            * span as f32;
    }
    let u2 = u * u;
    let u3 = u2 * u;
    let result = p1 * (2.0 * u3 - 3.0 * u2 + 1.0)
        + m1 * (u3 - 2.0 * u2 + u)
        + p2 * (-2.0 * u3 + 3.0 * u2)
        + m2 * (u3 - u2);
    if result.is_finite() {
        result
    } else {
        Vector3::ZERO
    }
}

fn start(pose: &mut Obj, keys: VarArray, seconds: f64, window: Vector2) {
    if keys.len() < 2 {
        return;
    }
    let seconds = if seconds.is_finite() && seconds > 0.0 {
        seconds
    } else {
        0.36
    };
    pose.set("_action_keys", &keys.to_variant());
    pose.set("_throw_out", &window.to_variant());
    pose.set("_action_seconds", &seconds.to_variant());
    pose.set("_action", &0.0f64.to_variant());
}

pub(crate) fn swing(pose: &mut Obj) {
    if !POSE.extends(pose) || POSE.own(pose) & 5 != 0 {
        pose.call("swing", &[]);
        return;
    }
    swing_stock(pose)
}

fn swing_stock(pose: &mut Obj) {
    let tuning = pose.get("tunables").to::<Obj>();
    start(
        pose,
        tuning.get("swing_keys").to(),
        tuning.get("swing_seconds").to(),
        Vector2::ZERO,
    )
}

pub(super) fn catch(pose: &mut Obj) {
    if !POSE.extends(pose) || POSE.own(pose) & 68 != 0 {
        pose.call("catch", &[]);
        return;
    }
    catch_stock(pose)
}

pub(crate) fn catch_stock(pose: &mut Obj) {
    pose.set("_windup_target", &(-1.0f64).to_variant());
    for key in ["_windup_w", "_windup_f", "_windup_hold"] {
        pose.set(key, &0.0f64.to_variant())
    }
    let tuning = pose.get("tunables").to::<Obj>();
    start(
        pose,
        tuning.get("catch_keys").to(),
        tuning.get("catch_seconds").to(),
        Vector2::ZERO,
    );
}

pub(super) fn throw(pose: &mut Obj) {
    if !POSE.extends(pose) || POSE.own(pose) & 62 != 0 {
        pose.call("throw", &[]);
        return;
    }
    throw_stock(pose)
}

fn throw_stock(pose: &mut Obj) {
    let tuning = pose.get("tunables").to::<Obj>();
    let w = pose.get("_windup_w").to::<f64>().clamp(0.0, 1.0);
    let shown = w * w * (3.0 - 2.0 * w);
    let start_at = tuning.get("windup_start").to::<f64>();
    let fraction = pose.get("_windup_f").to::<f64>().clamp(0.0, 1.0);
    let t = start_at + (1.0 - start_at) * fraction;
    let windup = tuning.get("windup_keys").to::<VarArray>();
    let mut from = [Vector3::ZERO; 2];
    if shown > 0.0 {
        from = [
            sample(&windup, t, 1) * shown as f32,
            sample(&windup, t, 2) * shown as f32,
        ];
    }
    let mut held = pose.get("_windup_out").to::<Array<Vector3>>();
    held.set(0, from[0]);
    held.set(1, from[1]);
    let action = pose.get("_action").to::<f64>();
    if action < 1.0 {
        let keys = pose.get("_action_keys").to::<VarArray>();
        from[0] += sample(&keys, action, 1);
        from[1] += sample(&keys, action, 2);
    }
    pose.set("_windup_target", &(-1.0f64).to_variant());
    for key in ["_windup_w", "_windup_f", "_windup_hold"] {
        pose.set(key, &0.0f64.to_variant())
    }
    let release = tuning.get("throw_release_keys").to::<VarArray>();
    let first = varray![0.0, from[0], from[1]];
    if shown > 0.05 && !release.is_empty() {
        let mut keys = varray![&first];
        for row in release.iter_shared() {
            keys.push(&row)
        }
        start(
            pose,
            keys,
            tuning.get("throw_release_seconds").to(),
            Vector2::new(0.05, 0.55),
        );
        return;
    }
    let mut keys = tuning.get("throw_keys").to::<VarArray>();
    if keys.len() >= 2 && from != [Vector3::ZERO; 2] {
        keys = keys.duplicate_shallow();
        keys.set(0, &first.to_variant());
    }
    start(
        pose,
        keys,
        tuning.get("throw_seconds").to(),
        Vector2::new(0.12, 0.56),
    )
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn swing_action(mut pose: Obj) {
        swing_stock(&mut pose)
    }
    #[func]
    fn throw_action(mut pose: Obj) {
        throw_stock(&mut pose)
    }
}
