//! `GSSimPoseFrame`: fc-weapons' `AwWeaponPose` as a whole call. It reads the pose's fields, runs `GSSimWeaponPose`'s
//! maths and writes the state back, and makes the twin and hands it the tuning and key tables that changed.

use std::rc::Rc;

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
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
/// The pose's own key tables, in `GSSimWeaponPose::set_keys`' order; the action's comes after them.
const TABLES: [&str; ACTION_TABLE] = [
    "draw_keys",
    "holster_keys",
    "inspect_keys",
    "reload_keys",
    "windup_keys",
];
/// `gs_sim_hold::weapon_pose_row::Tunables`' order: the tunables' numbers, then their vectors.
const TUNING: [&str; 36] = [
    "sway_amount",
    "sway_reference",
    "sway_response",
    "sway_roll",
    "strafe_reference",
    "strafe_response",
    "strafe_roll",
    "strafe_yaw",
    "strafe_slide",
    "bob_amount",
    "bob_lateral",
    "bob_reference",
    "bob_walk_curve",
    "bob_pitch",
    "bob_roll",
    "bob_per_metre",
    "bob_max_rate",
    "bob_response",
    "kick_max",
    "kick_response",
    "kick_rate_ref",
    "kick_rate_max",
    "inspect_seconds",
    "inspect_cancel_seconds",
    "sprint_bob",
    "sprint_bob_roll",
    "ready_breath",
    "windup_start",
    "windup_in_seconds",
    "windup_hold_seconds",
    "windup_out_seconds",
    "charge_pull",
    "strain_shake",
    "strain_shake_degrees",
    "charge_release",
    "landing_response",
];
const TUNING_VECTORS: [&str; 5] = [
    "sprint_offset",
    "sprint_rotation",
    "ready_offset",
    "ready_rotation",
    "sprint_pump",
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

/// The pose's `GSSimWeaponPose` with its tables up to date; made on the first ask.
fn twin(pose: &mut Obj) -> Option<Gd<GSSimWeaponPose>> {
    let kept = pose.get("_native").try_to::<Option<Gd<GSSimWeaponPose>>>();
    let kept = kept.ok().flatten();
    let mut twin = match kept {
        Some(twin) if !tables_moved(pose) => return Some(twin),
        Some(twin) => twin,
        None => {
            let made = GSSimWeaponPose::new_gd();
            pose.set("_native", &made.to_variant());
            made
        }
    };
    send_tables(pose, &mut twin);
    Some(twin)
}

/// Hands over the tunables and key tables that changed. A table edited in place is not seen: assign it again.
fn send_tables(pose: &mut Obj, twin: &mut Gd<GSSimWeaponPose>) {
    let Ok(mut sent) = pose.get("_sent_keys").try_to::<VarArray>() else {
        return;
    };
    if let Some(tunables) = obj(pose, "tunables") {
        let revision = tunables.get("revision");
        if !is_same(&tunables.to_variant(), &pose.get("_sent_tunables"))
            || float(&revision) != num(pose, "_sent_revision")
        {
            pose.set("_sent_tunables", &tunables.to_variant());
            pose.set("_sent_revision", &revision);
            let mut row: Vec<f64> = TUNING.iter().map(|name| num(&tunables, name)).collect();
            for name in TUNING_VECTORS {
                push(&mut row, &tunables.get(name), 3);
            }
            twin.bind_mut()
                .set_tunables(PackedFloat64Array::from(row.as_slice()));
            for (table, name) in TABLES.iter().enumerate() {
                send_keys(twin, &mut sent, table, &tunables.get(*name));
            }
        }
    }
    send_keys(twin, &mut sent, ACTION_TABLE, &pose.get("_action_keys"));
}

fn send_keys(twin: &mut Gd<GSSimWeaponPose>, sent: &mut VarArray, table: usize, keys: &Variant) {
    if sent.get(table).is_none_or(|kept| is_same(&kept, keys)) {
        return;
    }
    sent.set(table, keys);
    let rows = key_rows(keys).unwrap_or_default();
    twin.bind_mut()
        .set_keys(table as i64, PackedFloat64Array::from(rows.as_slice()));
}

/// Seven numbers a key; none when a row is not `[time, Vector3, Vector3]`, so the table moves nothing.
fn key_rows(keys: &Variant) -> Option<Vec<f64>> {
    let keys = keys.try_to::<AnyArray>().ok()?;
    let mut rows = Vec::with_capacity(keys.len() * 7);
    for key in keys.iter_shared() {
        let key = key.try_to::<AnyArray>().ok()?;
        let mut parts = key.iter_shared();
        let (at, pos, turn) = (parts.next()?, parts.next()?, parts.next()?);
        if !matches!(at.get_type(), VariantType::FLOAT | VariantType::INT) {
            return None;
        }
        rows.push(float(&at));
        for part in [pos, turn] {
            push(&mut rows, &part.try_to::<Vector3>().ok()?.to_variant(), 3);
        }
    }
    Some(rows)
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
