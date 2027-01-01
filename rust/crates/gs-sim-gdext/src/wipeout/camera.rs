//! The spectator's view selects which body is hidden before the round's interpolation.
use super::map::{child, flag, num, real};
use super::view::GSSimWipeoutView;
use crate::stock::Stock;
use godot::builtin::EulerOrder;
use godot::classes::{Camera3D, Input, InputMap, Node3D, input::MouseMode};
use godot::prelude::*;

type Obj = Gd<Object>;
static HOST: Stock = Stock::new(
    "gs_spectator_host.gd",
    &["camera_for", "is_spectating", "mode_of", "watching"],
);
static MANAGER: Stock = Stock::new("gs_spectator_manager.gd", &["camera_of"]);
static CLIENT: Stock = Stock::new(
    "wo_client.gd",
    &["is_spectating", "is_roaming", "_fly_free_camera"],
);

fn viewer(client: &Obj) -> Option<(Obj, Obj, GString)> {
    let game = child(client, "game")?;
    let player = child(client, "player")?;
    let host = child(&game, "spectate")?;
    let manager = child(&host, "manager")?;
    Some((
        host,
        manager,
        GString::from(&player.get("player_id").to_string()),
    ))
}

fn view(manager: &Obj, key: &GString) -> Option<Obj> {
    manager
        .get("_views")
        .to::<VarDictionary>()
        .get(key)?
        .try_to()
        .ok()
}
pub(super) fn mode(client: &mut Obj) -> i64 {
    let Some((mut host, manager, key)) = viewer(client) else {
        return 0;
    };
    if CLIENT.own(client) & 1 != 0 && !client.call("is_spectating", &[]).booleanize() {
        return 0;
    }
    if CLIENT.own(client) & 2 != 0 && client.call("is_roaming", &[]).booleanize() {
        return 6;
    }
    if !HOST.extends(&host) || HOST.own(&host) & 6 != 0 {
        return if host.call("is_spectating", vslice![key]).booleanize() {
            host.call("mode_of", vslice![key]).to::<i64>()
        } else {
            0
        };
    }
    view(&manager, &key).map_or(0, |view| num(&view, "mode"))
}

pub(super) fn watched(client: &Obj, mode: i64) -> Option<Obj> {
    if mode != 2 && mode != 4 {
        return None;
    }
    let (mut host, manager, key) = viewer(client)?;
    let target = if HOST.own(&host) & 8 != 0 {
        host.call("watching", vslice![key])
    } else {
        view(&manager, &key)?.get("target")
    };
    let players = child(client, "game")?.get("players").to::<VarDictionary>();
    players
        .get(&StringName::from(&target.to_string()))?
        .try_to()
        .ok()
}

fn line(client: &mut Obj, host: &mut Obj, key: &GString) {
    let Some(mut hud) = child(client, "hud") else {
        return;
    };
    let text = crate::spectate_camera::host::line_for(host, &key.to_variant());
    hud.call("set_watching", &[text]);
}

fn fly(
    client: &mut Obj,
    manager: &Obj,
    key: &GString,
    pose: Transform3D,
    delta: f64,
) -> Transform3D {
    if CLIENT.own(client) & 4 != 0 {
        return client
            .call("_fly_free_camera", &[])
            .try_to()
            .unwrap_or(pose);
    }
    let Some(game) = child(client, "game") else {
        return pose;
    };
    let Some(rules) = child(&game, "spectate_rules") else {
        return pose;
    };
    let Some(mut watch) = view(manager, key) else {
        return pose;
    };
    let initial = child(client, "_free_cam").is_none();
    if initial {
        let Some(mut class) = child(client, "_free_cam_type") else {
            return pose;
        };
        let Ok(mut free) = class.call("new", &[]).try_to::<Obj>() else {
            return pose;
        };
        free.set("rules", &rules.to_variant());
        client.set("_free_cam", &free.to_variant());
    }
    let Some(mut look) = child(client, "_free_cam").and_then(|free| child(&free, "_look")) else {
        return pose;
    };
    let limit = 89f64.to_radians();
    let start = if initial {
        pose.basis.orthonormalized().get_euler()
    } else {
        Vector3::new(real(&look, "pitch") as f32, real(&look, "yaw") as f32, 0.)
    };
    let from = if initial {
        pose.origin
    } else {
        look.get("position").to::<Vector3>()
    };
    let sensitivity = child(client, "_sampler")
        .and_then(|sampler| child(&sampler, "tunables"))
        .map_or(0.0025, |t| real(&t, "mouse_sensitivity").to_radians());
    let movement = client.get("_roam_look").to::<Vector2>();
    client.set("_roam_look", &Vector2::ZERO.to_variant());
    let yaw = (f64::from(start.y) - f64::from(movement.x) * sensitivity + std::f64::consts::PI)
        .rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    let pitch = (f64::from(start.x).clamp(-limit, limit) - f64::from(movement.y) * sensitivity)
        .clamp(-limit, limit);
    let basis = Basis::from_euler(EulerOrder::YXZ, Vector3::new(pitch as f32, yaw as f32, 0.));
    let input = Input::singleton();
    let map = InputMap::singleton();
    let strength = |name: &str| {
        if map.has_action(name) {
            input.get_action_strength(name)
        } else {
            0.
        }
    };
    let pressed = |name: &str| map.has_action(name) && input.is_action_pressed(name);
    let mut position = from;
    if input.get_mouse_mode() == MouseMode::CAPTURED && !super::client::covered(client) {
        let speed = real(&rules, "roam_speed")
            * if pressed("gs_fps_sprint") {
                real(&rules, "roam_fast_scale")
            } else if pressed("gs_fps_walk") {
                real(&rules, "roam_slow_scale")
            } else {
                1.
            };
        let mut wish = basis.col_a() * (strength("gs_fps_right") - strength("gs_fps_left"))
            + Vector3::UP * (strength("gs_fps_jump") - strength("gs_fps_crouch"))
            - basis.col_c() * (strength("gs_fps_forward") - strength("gs_fps_back"));
        if wish.length_squared() > 1. {
            wish = wish.normalized()
        }
        position += wish * (speed * delta) as f32;
    }
    look.set("position", &position.to_variant());
    look.set("yaw", &yaw.to_variant());
    look.set("pitch", &pitch.to_variant());
    watch.set("free_position", &position.to_variant());
    watch.set("free_basis", &basis.to_variant());
    Transform3D::new(basis, position)
}

fn spectator(client: &mut Obj, mut camera: Gd<Camera3D>, mode: i64, delta: f64) -> bool {
    let Some(mut owner) = client.clone().try_cast::<Node>().ok() else {
        return false;
    };
    let mut model = client.get("view_model").try_to::<Gd<Node3D>>().ok();
    if mode == 0 {
        if camera
            .get_parent()
            .is_some_and(|parent| parent.instance_id() == owner.instance_id())
        {
            client.call("_place_camera", &[]);
            if let Some(model) = &mut model {
                model.set_visible(true)
            }
        }
        if let Some(mut hud) = child(client, "hud") {
            hud.call("set_watching", vslice![GString::new()]);
        }
        return false;
    }
    let Some((mut host, mut manager, key)) = viewer(client) else {
        return false;
    };
    if let Some(mut old) = camera
        .get_parent()
        .filter(|parent| parent.instance_id() != owner.instance_id())
    {
        old.remove_child(&camera);
        owner.add_child(&camera);
        camera.set_current(true);
        if let Ok(mut arm) = client.get("_arm").try_to::<Gd<Node3D>>() {
            arm.queue_free();
            client.set("_arm", &Variant::nil());
        }
    }
    if let Some(model) = &mut model {
        model.set_visible(false)
    }
    if child(&manager, "camera_world").is_none()
        && child(client, "game")
            .and_then(|game| child(&game, "physics"))
            .is_some()
    {
        manager.set("camera_world", &camera.get_world_3d().to_variant());
        let mask = child(client, "game")
            .and_then(|game| child(&game, "physics"))
            .map_or(1, |physics| super::listen::mask(physics, true))
            .to_variant();
        manager.set("camera_mask", &mask);
    }
    let native = manager
        .get("_camera")
        .try_to::<Gd<crate::spectate_camera::GSSimSpectateCamera>>();
    let mut pose = if HOST.extends(&host)
        && HOST.own(&host) & 1 == 0
        && MANAGER.extends(&manager)
        && MANAGER.own(&manager) == 0
        && let Ok(native) = native
    {
        if mode == 3 {
            let fixed = host.get("fixed_index_fn").to::<Callable>();
            let fixed = if fixed.is_valid() {
                Some(fixed.call(vslice![key]))
            } else {
                crate::spectate_camera::host::overview(&host)
            };
            if let Some(fixed) = fixed
                && let Some(mut view) = view(&manager, &key)
            {
                view.set("fixed_index", &fixed);
            }
        }
        crate::spectate_camera::GSSimSpectateCamera::camera(native, manager.clone(), key.clone())
    } else {
        host.call("camera_for", vslice![key])
            .try_to()
            .unwrap_or(Transform3D::IDENTITY)
    };
    if mode == 6 {
        pose = fly(client, &manager, &key, camera.get_global_transform(), delta);
    } else if child(client, "_free_cam").is_some() {
        client.set("_free_cam", &Variant::nil());
    }
    if pose != Transform3D::IDENTITY {
        camera.set_global_transform(pose)
    }
    line(client, &mut host, &key);
    true
}

impl GSSimWipeoutView {
    pub(super) fn camera(
        &self,
        client: &mut Obj,
        player: Obj,
        camera: Gd<Camera3D>,
        mode: i64,
        delta: f64,
    ) {
        if spectator(client, camera.clone(), mode, delta) {
            return;
        }
        let rig = client
            .get("_arm")
            .try_to::<Gd<Node3D>>()
            .unwrap_or_else(|_| camera.upcast());
        let weapons = child(client, "weapons");
        let punch = weapons
            .as_ref()
            .map_or(Vector2::ZERO, crate::gs_weapon::aw_view::punch);
        let eye = self.eye(rig, player, punch, real(client, "_rig_height"));
        let eye = eye.as_slice();
        if let Some(weapons) = weapons
            && eye.len() == 5
        {
            crate::gs_weapon::aw_view::drive_rig(
                weapons,
                Vector2::new(eye[0] as f32, eye[1] as f32),
                eye[2],
                eye[3] > 0.,
                eye[4] > 0.,
                0.,
            );
        }
    }
}
