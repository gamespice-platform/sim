//! What a carried arm needs before its frame: the bones and finger keys a clip leaves to it, and the body and style handed to
//! the figure's pose when either changes. The body is measured by the script, once a skeleton.

use super::lower::{set, vec};
use super::*;
use crate::figure::GSSimFigurePose;
use godot::classes::Skeleton3D;
use godot::classes::animation::TrackType;

/// The gun arm's bones; the last is the hand, posed whether or not the clip turns it.
const ARM_BONES: [&str; 3] = ["UpperArm.R", "LowerArm.R", "Middle1.R"];
/// How far under the shoulder a reload's grip stays, in body sizes.
const RELOAD_UNDER_SHOULDER: f64 = 0.05;

fn keys(animation: &Gd<Animation>, prefix: &str, bone: &str) -> bool {
    let path = format!("{prefix}:{bone}");
    animation.find_track(&NodePath::from(path.as_str()), TrackType::ROTATION_3D) >= 0
}

/// Writes an entry into a script's own dictionary, typed or not.
fn keep(of: &Script, name: &StringName, key: &Variant, value: Variant) {
    if let Some(all) = field::<AnyDictionary>(of, name) {
        all.to_variant().call("set", &[key.clone(), value]);
    }
}

fn flat(turns: Option<Array<Quaternion>>) -> PackedFloat32Array {
    turns
        .unwrap_or_default()
        .iter_shared()
        .flat_map(|q| [q.x, q.y, q.z, q.w])
        .collect()
}

/// The arm's bones and its finger keys in [param animation], the pose told the body and style if they are news to it.
/// `None` when no arm is drawn.
pub(super) fn ready(
    k: &Kit,
    f: &Script,
    carry: &Script,
    style: &Script,
    animation: &Gd<Animation>,
    skeleton: &Gd<Skeleton3D>,
) -> Option<(PackedInt32Array, PackedByteArray)> {
    let b = &k.b;
    let turns = field::<Array<Quaternion>>(carry, &"_turns".into()).filter(|t| !t.is_empty())?;
    let model = field::<Gd<Node3D>>(f, &b._model)?;
    if field::<i64>(carry, &"_skeleton_id".into()) != Some(skeleton.instance_id().to_i64()) {
        let args = [
            skeleton.to_variant(),
            model.to_variant(),
            f.get(&b._anim),
            pose::space(f).to_variant(),
        ];
        call(carry, &"_measure".into(), &args);
    }
    let key = animation.to_variant();
    let prefix = || model.get_path_to(skeleton).to_string();
    let packed: StringName = "_bones_packed".into();
    let known = field::<AnyDictionary>(carry, &packed)
        .and_then(|all| all.get(&key))
        .and_then(|bones| bones.try_to::<PackedInt32Array>().ok());
    let bones = known.unwrap_or_else(|| {
        let bones = arm_bones(animation, skeleton, &prefix()).unwrap_or_default();
        keep(carry, &packed, &key, bones.to_variant());
        bones
    });
    if bones.is_empty() || field::<i64>(carry, &"_chest".into()).unwrap_or(-1) < 0 {
        return None;
    }
    if !same(carry, &b._native, f, &b._carry_n) || yes(carry, &b._native_stale) {
        tell(k, f, carry, style, skeleton, turns)?;
    }
    let fingers: PackedInt32Array = field(carry, &"_fingers".into()).unwrap_or_default();
    if fingers.is_empty() {
        return Some((bones, PackedByteArray::new()));
    }
    let keyed: StringName = "_finger_keyed".into();
    let known = field::<AnyDictionary>(carry, &keyed)
        .and_then(|all| all.get(&key))
        .and_then(|keyed| keyed.try_to::<PackedByteArray>().ok());
    let fingers = known.unwrap_or_else(|| {
        let prefix = prefix();
        let found: PackedByteArray = fingers
            .as_slice()
            .iter()
            .map(|bone| {
                let name = skeleton.get_bone_name(*bone).to_string();
                u8::from(keys(animation, &prefix, &name))
            })
            .collect();
        keep(carry, &keyed, &key, found.to_variant());
        found
    });
    Some((bones, fingers))
}

/// The arm's bones in [param animation], `None` for a skeleton without them or a clip that leaves the arm at rest.
fn arm_bones(
    animation: &Gd<Animation>,
    skeleton: &Gd<Skeleton3D>,
    prefix: &str,
) -> Option<PackedInt32Array> {
    let mut out = PackedInt32Array::new();
    for (at, name) in ARM_BONES.into_iter().enumerate() {
        let bone = skeleton.find_bone(name);
        if bone < 0 || (at + 1 < ARM_BONES.len() && !keys(animation, prefix, name)) {
            return None;
        }
        out.push(bone);
    }
    Some(out)
}

fn tell(
    k: &Kit,
    f: &Script,
    carry: &Script,
    style: &Script,
    skeleton: &Gd<Skeleton3D>,
    turns: Array<Quaternion>,
) -> Option<()> {
    let b = &k.b;
    let mut native = field::<Gd<GSSimFigurePose>>(f, &b._carry_n)?;
    set(carry, &b._native, native.clone());
    set(carry, &b._native_stale, false);
    let frame = |name: &str| -> Transform3D { field(carry, &name.into()).unwrap_or_default() };
    let bones = |name: &str| -> PackedInt32Array { field(carry, &name.into()).unwrap_or_default() };
    let value = |name: &str| real(style, &name.into());
    let grip = |name: &str| vec(style, &name.into());

    if let Some(mut state) = field::<Gd<GSSimCarryState>>(carry, &b._state) {
        state.bind_mut().set_shot_raise(value("shot_raise"));
        native.bind_mut().set_carry_state(Some(state));
    }
    let hand = field::<i64>(carry, &"_hand_bone".into()).unwrap_or(-1) as i32;
    let hand_rest = if hand >= 0 {
        skeleton.get_bone_rest(hand).basis.get_rotation_quaternion()
    } else {
        Quaternion::default()
    };
    let shoulder = field::<i64>(carry, &"_shoulder".into()).unwrap_or(-1) as i32;
    let size = real(f, &b.height) / 1.8;
    let mut reload = grip("reload_grip");
    let shoulder_y = real(carry, &"_shoulder_y".into());
    reload.y = reload
        .y
        .min((shoulder_y / size - RELOAD_UNDER_SHOULDER) as f32);
    let grips = [
        grip("ready_grip"),
        grip("sprint_grip"),
        grip("aim_grip"),
        reload,
        grip("swap_grip"),
    ];
    let values = [
        "follow",
        "kick",
        "kick_climb",
        "bolt",
        "bolt_back",
        "bolt_roll",
        "body_kick",
        "grip_pitch_up",
        "look_raise",
    ]
    .map(value);
    let mut pose = native.bind_mut();
    pose.carry_body(
        bones("_chest_chain"),
        shoulder,
        frame("_hand_frame"),
        frame("_hand_frame_inv"),
        frame("_chest_ref"),
        hand_rest,
        bones("_fingers"),
        flat(field(carry, &"_finger_rest".into())),
        bones("_grip_bones"),
        flat(field(carry, &"_grip_pose".into())),
    );
    pose.carry_style(
        PackedVector3Array::from(&grips[..]),
        flat(Some(turns)),
        PackedFloat64Array::from(&values[..]),
        grip("walk_sway"),
        grip("run_sway"),
        grip("support"),
    );
    let kind = field::<i64>(style, &"reload_kind".into()).unwrap_or_default();
    if kind != 0 {
        pose.carry_reload(kind);
    }
    Some(())
}
