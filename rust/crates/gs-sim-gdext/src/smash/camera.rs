//! A spectator sees a remote body from the interpolated frame, or owns the camera's free pose.
use super::game::{Obj, flag, int, players};
use super::input::{CLIENT, allowed, covered, pointer};
use crate::game_frame::{num, obj};
use crate::gs_weapon::{aw_view, zee::aim};
use crate::spectate_camera::host;
use crate::stock::Stock;
use godot::builtin::EulerOrder;
use godot::classes::{Camera3D, Input, InputMap, Node, Node3D};
use godot::prelude::*;

static HOST: Stock = Stock::new(
    "gs_spectator_host.gd",
    &[
        "is_spectating",
        "mode_of",
        "watching",
        "camera_for",
        "line_for",
    ],
);
fn viewer(client: &Obj) -> Option<(Obj, GString)> {
    Some((
        obj(&obj(client, "game")?, "spectate")?,
        obj(client, "player")?.get("player_id").stringify(),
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
    let Some((mut host, key)) = viewer(client) else {
        return 0;
    };
    let own = CLIENT.own(client);
    if own & (1 << 10) != 0 && !client.call("is_spectating", &[]).booleanize() {
        return 0;
    }
    if own & (1 << 11) != 0 && client.call("is_roaming", &[]).booleanize() {
        return 6;
    }
    if !HOST.extends(&host) || HOST.own(&host) & 3 != 0 {
        return if host.call("is_spectating", vslice![key]).booleanize() {
            host.call("mode_of", vslice![key]).to()
        } else {
            0
        };
    }
    host::watching(&host, &key).0
}

pub(super) fn watched(client: &mut Obj, mode: i64) -> Option<Obj> {
    if CLIENT.own(client) & (1 << 18) != 0 {
        return client.call("_watched_through_eyes", &[]).try_to().ok();
    }
    if !matches!(mode, 2 | 4) {
        return None;
    }
    let (mut host, key) = viewer(client)?;
    let target = if HOST.own(&host) & 4 != 0 {
        host.call("watching", vslice![key]).stringify()
    } else {
        host::watching(&host, &key).1
    };
    players(&obj(client, "game")?)
        .get(&StringName::from(&target))?
        .try_to()
        .ok()
}

fn mask(client: &mut Obj, physics: &Obj) -> i64 {
    if CLIENT.own(client) & (1 << 21) != 0 {
        return client.call("_level_mask", &[]).to();
    }
    let layers = physics.get("_by_id").to::<VarDictionary>();
    ["world", "prop"]
        .into_iter()
        .filter_map(|name| layers.get(&StringName::from(name))?.try_to::<Obj>().ok())
        .map(|layer| int(&layer, "bit"))
        .filter(|bit| (0..63).contains(bit))
        .fold(0, |mask, bit| mask | 1 << bit)
}

fn fly(
    client: &mut Obj,
    manager: &Obj,
    key: &GString,
    pose: Transform3D,
    delta: f64,
) -> Option<Transform3D> {
    if CLIENT.own(client) & (1 << 19) != 0 {
        return client.call("_fly_free_camera", &[]).try_to().ok();
    }
    let rules = obj(&obj(client, "game")?, "spectate_rules")?;
    let mut watch = view(manager, key)?;
    let initial = obj(client, "_free_cam").is_none();
    if initial {
        let mut class = obj(client, "_free_cam_type")?;
        let mut free = class.call("new", &[]).try_to::<Obj>().ok()?;
        free.set("rules", &rules.to_variant());
        client.set("_free_cam", &free.to_variant());
    }
    let mut look = obj(&obj(client, "_free_cam")?, "_look")?;
    let limit = 89f64.to_radians();
    let start = if initial {
        pose.basis.orthonormalized().get_euler()
    } else {
        Vector3::new(num(&look, "pitch") as f32, num(&look, "yaw") as f32, 0.)
    };
    let mut position = if initial {
        pose.origin
    } else {
        look.get("position").to()
    };
    let sensitivity = obj(client, "_sampler")
        .and_then(|s| obj(&s, "tunables"))
        .map_or(0.0025, |t| num(&t, "mouse_sensitivity").to_radians());
    let movement = client.get("_roam_look").to::<Vector2>();
    client.set("_roam_look", &Vector2::ZERO.to_variant());
    let yaw = (f64::from(start.y) - f64::from(movement.x) * sensitivity + std::f64::consts::PI)
        .rem_euclid(std::f64::consts::TAU)
        - std::f64::consts::PI;
    let pitch = (f64::from(start.x).clamp(-limit, limit) - f64::from(movement.y) * sensitivity)
        .clamp(-limit, limit);
    let basis = Basis::from_euler(EulerOrder::YXZ, Vector3::new(pitch as f32, yaw as f32, 0.));
    if pointer(client) && !covered(client) {
        let input = Input::singleton();
        let map = InputMap::singleton();
        let strength = |name: &str| {
            if map.has_action(name) {
                input.get_action_strength(name)
            } else {
                0.
            }
        };
        let slow = map.has_action("gs_fps_walk") && input.is_action_pressed("gs_fps_walk");
        let speed = num(&rules, "roam_speed")
            * if slow {
                num(&rules, "roam_slow_scale")
            } else {
                1.0
            };
        let mut wish = basis.col_a() * (strength("gs_fps_right") - strength("gs_fps_left"))
            + Vector3::UP * (strength("gs_fps_jump") - strength("gs_fps_crouch"))
            - basis.col_c() * (strength("gs_fps_forward") - strength("gs_fps_back"));
        if wish.length_squared() > 1.0 {
            wish = wish.normalized()
        }
        position += wish * (speed * delta) as f32;
    }
    look.set("position", &position.to_variant());
    look.set("yaw", &yaw.to_variant());
    look.set("pitch", &pitch.to_variant());
    watch.set("free_position", &position.to_variant());
    watch.set("free_basis", &basis.to_variant());
    Some(Transform3D::new(basis, position))
}

/// The line over a watched player, written to the HUD only when it changes.
fn watching(client: &mut Obj, hud: &mut Obj, line: GString) {
    if client.get("_watching_line").stringify() != line {
        client.set("_watching_line", &line.to_variant());
        hud.call("set_watching", vslice![line]);
    }
}

fn spectator(
    client: &mut Obj,
    player: &Obj,
    camera: &mut Gd<Camera3D>,
    mode: i64,
    delta: f64,
) -> bool {
    if CLIENT.own(client) & (1 << 13) != 0 {
        return client.call("_drive_spectator_camera", &[]).booleanize();
    }
    let Ok(mut owner) = client.clone().try_cast::<Node>() else {
        return false;
    };
    let mut model = client.get("view_model").try_to::<Gd<Node3D>>().ok();
    if mode == 0 {
        if camera
            .get_parent()
            .is_some_and(|parent| parent.instance_id() == owner.instance_id())
        {
            client.call("_place_camera", &[player.get("riding")]);
            if let Some(model) = model.as_mut() {
                model.set_visible(true);
            }
        }
        if let Some(mut hud) = obj(client, "hud") {
            watching(client, &mut hud, GString::new());
        }
        return false;
    }
    let Some((mut host, key)) = viewer(client) else {
        return false;
    };
    let Some(mut manager) = obj(&host, "manager") else {
        return false;
    };
    if let Some(mut old) = camera
        .get_parent()
        .filter(|p| p.instance_id() != owner.instance_id())
    {
        old.remove_child(&*camera);
        owner.add_child(&*camera);
        camera.set_current(true);
        if let Ok(mut arm) = client.get("_arm").try_to::<Gd<Node3D>>() {
            arm.queue_free();
            client.set("_arm", &Variant::nil());
        }
    }
    if let Some(model) = model.as_mut() {
        model.set_visible(false);
    }
    if manager.get("camera_world").is_nil()
        && let Some(physics) = obj(client, "game").and_then(|g| obj(&g, "physics"))
    {
        manager.set("camera_world", &camera.get_world_3d().to_variant());
        manager.set("camera_mask", &mask(client, &physics).to_variant());
    }
    let mut pose = if HOST.own(&host) & 8 != 0 {
        host.call("camera_for", vslice![key]).to()
    } else {
        host::camera(&host, key.clone())
    };
    if mode == 6 {
        if let Some(free) = fly(client, &manager, &key, camera.get_global_transform(), delta) {
            pose = free;
        }
    } else if !client.get("_free_cam").is_nil() {
        client.set("_free_cam", &Variant::nil());
    }
    if pose != Transform3D::IDENTITY {
        camera.set_global_transform(pose);
    }
    if let Some(mut hud) = obj(client, "hud") {
        // A key is only rebound under a menu, so its name is asked for when the view opens and
        // while the pointer is free, never on an ordinary watched frame.
        if client.get("_watching_line").stringify().is_empty() || !pointer(client) {
            let binding = client.get("_roam_binding");
            let text = client.call("_key", &[binding]);
            if text != host.get("roam_key") {
                host.set("roam_key", &text);
            }
        }
        let line = if HOST.own(&host) & 16 != 0 {
            host.call("line_for", vslice![key]).stringify()
        } else {
            host::line(&host, &key)
        };
        watching(client, &mut hud, line);
    }
    true
}

fn sights(client: &mut Obj, camera: &mut Gd<Camera3D>, mode: i64) {
    if CLIENT.own(client) & (1 << 12) != 0 {
        client.call("_present_aim", &[]);
        return;
    }
    let mut hands = obj(client, "view_model");
    if let Some(view) = hands.as_mut() {
        aim::aim_input(view, flag(client, "_aiming") && allowed(client));
    }
    if mode != 0 {
        hands = None
    }
    let zoom = hands.as_ref().map_or(1.0, aim::aim_fov_scale);
    camera.set_fov((num(client, "base_fov") * zoom) as f32);
    if let Some(mut hud) = obj(client, "hud") {
        super::hud::hands(&mut hud, hands);
    }
}

pub(super) fn draw(
    client: &mut Obj,
    player: &Obj,
    mut camera: Gd<Camera3D>,
    mode: i64,
    delta: f64,
) {
    sights(client, &mut camera, mode);
    if spectator(client, player, &mut camera, mode, delta) {
        return;
    }
    let Some(controller) = obj(player, "controller") else {
        return;
    };
    let Some(state) = obj(&controller, "state") else {
        return;
    };
    let mut rig = client
        .get("_arm")
        .try_to::<Gd<Node3D>>()
        .unwrap_or_else(|_| camera.upcast());
    let weapon = obj(client, "weapons");
    let punch = weapon.as_ref().map_or(Vector2::ZERO, aw_view::punch);
    let yaw = crate::fps_state::value::<f64>(&state, "yaw") as f32;
    let pitch = num(&state, "pitch") as f32;
    rig.set_rotation(Vector3::new(
        (pitch + punch.x).to_radians(),
        (yaw + punch.y).to_radians(),
        0.,
    ));
    let at = Vector3::UP * num(client, "_rig_height") as f32;
    if flag(player, "riding") {
        rig.set_position(at)
    } else {
        rig.set_global_position(
            crate::player_controller::controller_draw::render_position(controller) + at,
        )
    }
    if let Some(weapon) = weapon {
        let speed = crate::fps_state::get(&state, "velocity").to::<Vector3>();
        aw_view::drive_rig(
            weapon,
            Vector2::new(yaw, pitch),
            f64::from(Vector2::new(speed.x, speed.z).length()),
            crate::fps_state::value::<i64>(&state, "mode") != 1,
            crate::fps_state::value::<f64>(&state, "crouch_fraction") > 0.5,
            0.,
        );
    }
}
