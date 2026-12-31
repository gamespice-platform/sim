//! Replay reads for a body left out of the batch, including headless controllers and custom figures.
use super::{GSSimFcKillcamLog, Obj};
use crate::fc_tick::{global, who};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Engine, Node3D};
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimFcKillcamLog {
    #[func]
    pub(crate) fn body_state(mut player: Obj) -> VarArray {
        let Some(controller) = obj(&player, "controller") else {
            return VarArray::new();
        };
        let Some(state) = obj(&controller, "state") else {
            return VarArray::new();
        };
        let position = state.get("position").to::<Vector3>();
        let eye = obj(&controller, "motor").map_or(1.6, |mut motor| {
            static MOTOR: Stock = Stock::new("gs_fps_motor.gd", &["eye_position"]);
            if !MOTOR.extends(&motor) || MOTOR.own(&motor) != 0 {
                return f64::from(
                    motor
                        .call("eye_position", &vslice![state])
                        .to::<Vector3>()
                        .y
                        - position.y,
                );
            }
            let Some(tune) = obj(&motor, "tunables") else {
                return 1.6;
            };
            crate::killcam_rows::eye_height(
                position.y,
                num(&tune, "stand_height"),
                num(&tune, "crouch_height"),
                num(&tune, "radius"),
                num(&state, "crouch_fraction"),
            )
        });
        let (mut yaw, mut pitch) = (num(&state, "yaw"), num(&state, "pitch"));
        let mut feet = player.get("global_position").to::<Vector3>();
        if !player.get("camera").is_nil()
            && let Some(view) = obj(&player, "view")
        {
            if let Ok(look) = player.get("view_now").try_to::<Vector2>() {
                yaw = f64::from(look.x);
                pitch = f64::from(look.y);
            }
            feet = view.get("global_position").to::<Vector3>() - Vector3::UP * eye as f32;
        } else if !player.get("body_mesh").is_nil()
            && player.get("interpolate_body").booleanize()
            && let Some(mut eye) = obj(&player, "_eye")
        {
            feet = if let Ok(native) = eye.clone().try_cast::<crate::local_eye::GSSimLocalEye>() {
                native.bind().drawn_position(player.clone())
            } else {
                eye.call("drawn_position", &vslice![player]).to()
            };
        }
        let mut row = varray![feet, yaw, pitch, who::living(&mut player), eye];
        if let Some(mut pov) = global("res://game/fc_kill_pov.gd") {
            for value in crate::fc_tick::killview::cached(&mut pov, player, false).as_slice() {
                row.push(&value.to_variant());
            }
        }
        row
    }

    #[func]
    fn pose_unchanged(player: Obj, reads: VarDictionary, keep: bool) -> bool {
        if !keep {
            return false;
        }
        let at = reads
            .get(player.instance_id().to_i64())
            .map_or(-1, |v| v.to::<i64>());
        if at < 0 {
            return false;
        }
        let Some(figure) = visible_figure(&player) else {
            return false;
        };
        let step = crate::figure_direct::step(&figure)
            .unwrap_or_else(|| figure.get("anim_step").to::<i64>());
        Engine::singleton().get_process_frames() as i64 - at < step
    }

    #[func]
    fn body_pose(player: Obj) -> PackedFloat32Array {
        let Some(mut figure) = visible_figure(&player) else {
            return PackedFloat32Array::new();
        };
        if let Some(poses) = super::recorder().and_then(|r| {
            r.get("_poses")
                .try_to::<Gd<crate::killcam_poses::GSSimKillcamPoses>>()
                .ok()
        }) && let Some(row) = poses.bind().read(&figure)
        {
            return row;
        }
        if !figure.has_method("pose_record") {
            return PackedFloat32Array::new();
        }
        figure.call("pose_record", &[]).try_to().unwrap_or_default()
    }

    #[func]
    fn apply_pose(player: Obj, a: PackedFloat32Array, b: PackedFloat32Array, alpha: f64) {
        let Some(mut figure) = obj(&player, "figure") else {
            return;
        };
        if figure.has_method("pose_apply") {
            figure.call("pose_apply", &vslice![a, b, alpha]);
        }
    }
}

fn visible_figure(player: &Obj) -> Option<Obj> {
    let body = obj(player, "body_mesh")?.try_cast::<Node3D>().ok()?;
    if !body.is_visible() {
        return None;
    }
    obj(player, "figure")
}
