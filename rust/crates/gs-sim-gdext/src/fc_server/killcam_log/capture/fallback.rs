//! Replay reads for a body left out of the batch, including headless controllers and custom figures.
use super::{GSSimFcKillcamLog, Obj};
use crate::fc_tick::{global, who};
use crate::game_frame::{num, obj};
use crate::port_gs_player_char::replay_pose;
use crate::stock::Stock;
use godot::classes::{CollisionObject3D, Engine, Node3D, PhysicsRayQueryParameters3D};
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
    fn over_ground(player: Obj, feet: Vector3) -> bool {
        let Some(tune) = obj(&player, "controller").and_then(|c| obj(&c, "tunables")) else {
            return true;
        };
        let Ok(body) = player.clone().try_cast::<Node3D>() else {
            return true;
        };
        if !body.is_inside_tree() {
            return true;
        }
        let Some(mut query) = PhysicsRayQueryParameters3D::create(
            feet + Vector3::UP * 0.4,
            feet + Vector3::DOWN * 0.35,
        ) else {
            return true;
        };
        query.set_collision_mask(tune.get("collision_mask").to::<i64>() as u32);
        if let Ok(owner) = player.try_cast::<CollisionObject3D>() {
            query.set_exclude(&Array::from(&[owner.get_rid()][..]));
        }
        let Some(mut space) = body.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
            return true;
        };
        !space.intersect_ray(&query).is_empty()
    }

    #[func]
    fn place_body(
        mut player: Obj,
        feet: Vector3,
        yaw: f64,
        shown: bool,
        pitch: f64,
        speed: f64,
        mut touched: VarDictionary,
        mut placed: VarDictionary,
    ) {
        let attached = player.get("body_mesh").is_nil();
        if attached {
            if !shown {
                return;
            }
            let avatar = player.get("avatar");
            player.call("attach_body_mesh", &vslice![Color::WHITE, avatar]);
        }
        let Some(mut body) = obj(&player, "body_mesh").and_then(|b| b.try_cast::<Node3D>().ok())
        else {
            return;
        };
        if !touched.contains_key(&player) {
            let attached =
                attached || (player.has_meta("killcam_body_prewarmed") && !body.is_visible());
            let mut saved = varray![body.get_transform(), !attached && body.is_visible()];
            if attached {
                saved.push(&true.to_variant());
            }
            touched.set(&player, &saved);
        }
        body.set_visible(shown);
        let id = player.instance_id().to_i64();
        if !shown {
            placed.remove(id);
            return;
        }
        let same = placed
            .get(id)
            .and_then(|v| v.try_to::<VarArray>().ok())
            .is_some_and(|row| {
                row.len() == 2
                    && row.at(0).to::<Vector3>() == feet
                    && row.at(1).to::<f64>() == yaw
                    && body.get_global_position() == feet
            });
        if !same {
            body.set_global_position(feet);
            body.set_global_basis(Basis::from_axis_angle(Vector3::UP, yaw.to_radians() as f32));
            placed.set(id, &varray![feet, yaw]);
        }
        let Some(mut figure) = obj(&player, "figure") else {
            return;
        };
        if !same {
            figure.set("hide_head", &false.to_variant());
            figure.set("position", &Vector3::ZERO.to_variant());
        }
        if touched.at(&player).to::<VarArray>().at(1).booleanize() {
            return;
        }
        let state = obj(&player, "controller").and_then(|c| obj(&c, "state"));
        let crouch = state.as_ref().map_or(0.0, |s| num(s, "crouch_fraction"));
        static STATE: Stock = Stock::new("gs_fps_state.gd", &["is_sliding"]);
        let sliding = state.is_some_and(|mut s| {
            if !STATE.extends(&s) || STATE.own(&s) != 0 {
                return s.call("is_sliding", &[]).booleanize();
            }
            s.get("_f")
                .try_to::<PackedFloat64Array>()
                .is_ok_and(|v| v.as_slice().get(17).is_some_and(|&n| n >= 0.0))
        });
        let motion = vdict! {"on_floor"=>Self::over_ground(player,feet),"alive"=>true,"aim"=>pitch.to_radians(),
        "crouched"=>crouch > 0.5,"crouch"=>crouch,"sliding"=>sliding};
        crate::fc_client::figure::replay(&mut figure, &motion, speed);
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
        // A game's own figure that is no `GSHumanoidFigure` may say its pose itself.
        if figure.has_method("pose_record") {
            return figure.call("pose_record", &[]).try_to().unwrap_or_default();
        }
        replay_pose::read(&figure)
    }

    #[func]
    fn apply_pose(player: Obj, a: PackedFloat32Array, b: PackedFloat32Array, alpha: f64) {
        let Some(mut figure) = obj(&player, "figure") else {
            return;
        };
        if figure.has_method("pose_apply") {
            figure.call("pose_apply", &vslice![a, b, alpha]);
        } else if let Ok(mut figure) = figure.try_cast::<Node3D>() {
            replay_pose::draw(&mut figure, a, b, alpha);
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
