//! `GSSimPoseFrame`: fc-weapons' `AwWeaponPose` as a whole call. It reads the pose's fields, runs `GSSimWeaponPose`'s
//! maths and writes the state back; the script is called only to make the twin and to hand over a changed key table.

use std::rc::Rc;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::global::{is_same, is_zero_approx};
use godot::prelude::*;
use gs_sim_hold::weapon_pose::Motion;
use gs_sim_hold::weapon_pose_row::from_row;

use crate::game_frame::{float, num, obj};
use crate::weapon_pose::GSSimWeaponPose;
use crate::world_hold::gt;

type Obj = Gd<Object>;

/// The state in the row's order: a field and how many numbers it holds.
const STATE: [(&str, u8); 24] = [
    ("_sway", 2),
    ("_roll", 1),
    ("_bob_distance", 1),
    ("_breath_time", 1),
    ("_strafe", 1),
    ("_bob_amount", 1),
    ("_ready_w", 1),
    ("_run_shown", 1),
    ("_kick", 1),
    ("_kick_velocity", 1),
    ("_kick_rotation", 3),
    ("_kick_rotation_velocity", 3),
    ("_extra_pitch", 1),
    ("_extra_pitch_velocity", 1),
    ("_extra_back", 1),
    ("_extra_back_velocity", 1),
    ("_inspect", 1),
    ("_inspect_weight", 1),
    ("_charge", 1),
    ("_strain_time", 1),
    ("_landing", 1),
    ("_action", 1),
    ("_windup_f", 1),
    ("_windup_w", 1),
];
/// The state's last field, then the posture up to the rules.
const POSTURE: [(&str, u8); 18] = [
    ("_windup_hold", 1),
    ("_deploy", 1),
    ("_holstering", 1),
    ("_reload", 1),
    ("_charge_target", 1),
    ("_strain", 1),
    ("_action_seconds", 1),
    ("_aim", 1),
    ("_sprint", 1),
    ("_windup_target", 1),
    ("weight", 1),
    ("fire_interval", 1),
    ("feel", 1),
    ("breathing", 1),
    ("aim_sway_scale", 1),
    ("lens_share", 1),
    ("aim_shift", 3),
    ("pivot", 3),
];
/// A gun's own strafe values and the server's they stand in for.
const STRAFE: [(&str, &str); 4] = [
    ("tilt", "strafe_tilt"),
    ("yaw", "strafe_yaw"),
    ("aimed", "strafe_aimed"),
    ("response", "strafe_response"),
];
const RULES: [&str; 10] = [
    "sway",
    "bob",
    "landing",
    "aim_steadiness",
    "ads_kick",
    "ads_strafe",
    "ads_bob",
    "scope_sway",
    "scope_shake",
    "kick",
];
const ROW: usize = 65;
/// The action's place among the key tables.
const ACTION_TABLE: usize = 5;

thread_local! {
    /// The names of [`STATE`], then of [`POSTURE`].
    static NAMES: Rc<Vec<StringName>> = Rc::new(
        STATE
            .iter()
            .chain(&POSTURE)
            .map(|(name, _)| StringName::from(*name))
            .collect(),
    );
}

fn scalar(v: &Variant) -> f64 {
    v.try_to::<bool>().map_or_else(|_| float(v), f64::from)
}

fn push(row: &mut Vec<f64>, v: &Variant, width: u8) {
    match width {
        2 => {
            let v = v.try_to::<Vector2>().unwrap_or_default();
            row.extend([f64::from(v.x), f64::from(v.y)]);
        }
        3 => {
            let v = v.try_to::<Vector3>().unwrap_or_default();
            row.extend([f64::from(v.x), f64::from(v.y), f64::from(v.z)]);
        }
        _ => row.push(scalar(v)),
    }
}

/// The pose's numbers in `gs_sim_hold::weapon_pose_row`'s order.
fn gather(pose: &Obj) -> Vec<f64> {
    let mut row = Vec::with_capacity(ROW);
    let names = NAMES.with(Rc::clone);
    for (name, (_, width)) in names.iter().zip(STATE.iter().chain(&POSTURE)) {
        push(&mut row, &pose.get(name), *width);
    }
    let Some(rules) = obj(pose, "rules") else {
        row.resize(ROW, 0.0);
        return row;
    };
    let own = pose.get("gun_strafe").try_to::<AnyDictionary>().ok();
    for (key, rule) in STRAFE {
        let set = own.as_ref().and_then(|d| d.get(&key.to_variant()));
        row.push(set.map_or_else(|| num(&rules, rule), |v| scalar(&v)));
    }
    for name in RULES {
        row.push(num(&rules, name));
    }
    row
}

/// Writes the state's numbers back to the pose.
fn scatter(pose: &mut Obj, row: &[f64]) {
    let mut at = 0;
    let names = NAMES.with(Rc::clone);
    for (name, (_, width)) in names.iter().zip(STATE.iter().chain(&POSTURE[..1])) {
        let n = usize::from(*width);
        let Some(v) = row.get(at..at + n) else {
            return;
        };
        at += n;
        let value = match *v {
            [x, y] => Vector2::new(x as f32, y as f32).to_variant(),
            [x, y, z] => Vector3::new(x as f32, y as f32, z as f32).to_variant(),
            [x] => x.to_variant(),
            _ => return,
        };
        pose.set(name, &value);
    }
}

/// The pose's `GSSimWeaponPose` with its tables up to date; the script is called when there is none yet or a table moved.
fn twin(pose: &mut Obj) -> Option<Gd<GSSimWeaponPose>> {
    let kept = pose.get("_native").try_to::<Option<Gd<GSSimWeaponPose>>>();
    let kept = kept.ok().flatten();
    if kept.is_some() && !tables_moved(pose) {
        return kept;
    }
    if kept.is_none() && pose.get("_native_asked").booleanize() {
        return None;
    }
    pose.call("_twin", &[])
        .try_to::<Option<Gd<GSSimWeaponPose>>>()
        .ok()
        .flatten()
}

fn tables_moved(pose: &Obj) -> bool {
    let tunables = pose.get("tunables");
    if !is_same(&tunables, &pose.get("_sent_tunables")) {
        return true;
    }
    let Ok(t) = tunables.try_to::<Obj>() else {
        return false;
    };
    if num(&t, "revision") != num(pose, "_sent_revision") {
        return true;
    }
    let sent = pose.get("_sent_keys").try_to::<AnyArray>().ok();
    let actions = sent.and_then(|keys| keys.iter_shared().nth(ACTION_TABLE));
    !actions.is_some_and(|sent| is_same(&sent, &pose.get("_action_keys")))
}

/// One render frame of `pose`; a frame of no length changes nothing.
pub(crate) fn advance(pose: &mut Obj, delta: f64, motion: &Motion) {
    if !delta.is_finite() || delta <= 0.0 {
        return;
    }
    let Some(twin) = twin(pose) else {
        // Nothing moves it, so what waits for the end of an action must not wait.
        pose.set("_action", &1.0.to_variant());
        pose.set("_inspect", &1.0.to_variant());
        return;
    };
    let Some((mut state, posture)) = from_row(&gather(pose)) else {
        return;
    };
    twin.bind()
        .pose
        .advance(&mut state, &posture, delta, motion);
    scatter(pose, &state.row());
}

/// Everything the pose adds, as one transform.
pub(crate) fn offset(pose: &mut Obj, kicked: bool) -> Transform3D {
    let Some(twin) = twin(pose) else {
        return Transform3D::IDENTITY;
    };
    match from_row(&gather(pose)) {
        Some((state, posture)) => gt(twin.bind().pose.offset(&state, &posture, kicked)),
        None => Transform3D::IDENTITY,
    }
}

/// How the player moves this frame, as the pose takes it.
pub(crate) fn motion(look: Vector2, speed: f64, floor: bool, low: bool, strafe: f64) -> Motion {
    Motion {
        look_x: look.x,
        look_y: look.y,
        speed,
        on_floor: floor,
        crouched: low,
        strafe,
        feet: crate::gait::now(),
    }
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimPoseFrame {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPoseFrame {
    /// `AwWeaponPose.advance`: one render frame.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn advance(
        _this: Gd<Self>,
        mut pose: Obj,
        delta: f64,
        look: Vector2,
        speed: f64,
        on_floor: bool,
        crouched: bool,
        strafe: f64,
    ) {
        crate::calls::hit("GSSimPoseFrame.advance");
        let motion = motion(look, speed, on_floor, crouched, strafe);
        advance(&mut pose, delta, &motion);
    }

    /// `AwWeaponPose.offset`.
    #[func(gd_self)]
    fn offset(_this: Gd<Self>, mut pose: Obj, kicked: bool) -> Transform3D {
        crate::calls::hit("GSSimPoseFrame.offset");
        offset(&mut pose, kicked)
    }

    /// `AwWeaponPose.kick_carry`: the recoil's share of the offset; nothing while no recoil is left.
    #[func(gd_self)]
    fn kick_carry(_this: Gd<Self>, pose: Obj) -> Transform3D {
        kick_carry(pose)
    }

    /// `AwWeaponPose.scope_offset`.
    #[func(gd_self)]
    fn scope_offset(_this: Gd<Self>, pose: Obj) -> Vector2 {
        crate::calls::hit("GSSimPoseFrame.scope_offset");
        scope_offset(pose)
    }
}

pub(crate) fn scope_offset(mut pose: Obj) -> Vector2 {
    let Some(twin) = twin(&mut pose) else {
        return Vector2::ZERO;
    };
    match from_row(&gather(&pose)) {
        Some((state, posture)) => {
            let (x, y) = twin.bind().pose.scope_offset(&state, &posture);
            Vector2::new(x, y)
        }
        None => Vector2::ZERO,
    }
}

pub(crate) fn kick_carry(mut pose: Obj) -> Transform3D {
    crate::calls::hit("GSSimPoseFrame.kick_carry");
    let still = ["_kick", "_extra_back", "_extra_pitch"]
        .iter()
        .all(|name| is_zero_approx(num(&pose, name)));
    let turn = pose.get("_kick_rotation").try_to::<Vector3>();
    if still && turn.unwrap_or_default().is_zero_approx() {
        return Transform3D::IDENTITY;
    }
    let Some(twin) = twin(&mut pose) else {
        return Transform3D::IDENTITY;
    };
    match from_row(&gather(&pose)) {
        Some((state, posture)) => gt(twin.bind().pose.kick_carry(&state, &posture)),
        None => Transform3D::IDENTITY,
    }
}
