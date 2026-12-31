//! Prop Hunt camera routing and its free-flight controller.
use super::{Obj, flag, obj};
use crate::gs_net::spectate::client as views;
use crate::spectate_camera::{free, host as spectator};
use crate::stock::Stock;
use godot::classes::{Camera3D, Input, Node, Node3D};
use godot::global::Key;
use godot::prelude::*;
static CLIENT: Stock = Stock::new(
    "ph_client.gd",
    &[
        "_drive_spectator_camera",
        "_watching_line",
        "_drive_free_camera",
        "_covered",
    ],
);
fn line(host: &mut Obj) -> GString {
    if CLIENT.own(host) & 2 != 0 {
        return host.call("_watching_line", &[]).to();
    }
    let Some(mut spec) = obj(host, "game").and_then(|g| obj(&g, "spectate")) else {
        return GString::new();
    };
    let Some(player) = obj(host, "player") else {
        return GString::new();
    };
    let key = host.call("_key", vslice![StringName::from("ph_roam")]);
    spec.set("roam_key", &key);
    spectator::line_for(&mut spec, &player.get("player_id")).stringify()
}
pub(super) fn refresh(host: &mut Obj) {
    let Some(mut hud) = obj(host, "hud") else {
        return;
    };
    let label = if views::status(host, false) {
        line(host)
    } else {
        GString::new()
    };
    hud.call("set_watching", vslice![label]);
}
pub(super) fn fly(host: &mut Obj) {
    if CLIENT.own(host) & 4 != 0 {
        host.call("_drive_free_camera", &[]);
        return;
    }
    let Some(mut camera) = obj(host, "camera").and_then(|c| c.try_cast::<Camera3D>().ok()) else {
        return;
    };
    let Some(manager) = obj(host, "game")
        .and_then(|game| obj(&game, "spectate"))
        .and_then(|s| obj(&s, "manager"))
    else {
        return;
    };
    let Some(mut cam) = obj(host, "_free_cam").or_else(|| {
        let mut script = obj(host, "_free_cam_script")?;
        let cam = script.call("new", &[]).try_to::<Obj>().ok()?;
        host.set("_free_cam", &cam.to_variant());
        Some(cam)
    }) else {
        return;
    };
    cam.set("rules", &manager.get("rules"));
    if !flag(host, "_roam_seeded") {
        free::start(&mut cam, camera.get_global_transform());
        host.set("_roam_seeded", &true.to_variant());
        host.set("_roam_look", &Vector2::ZERO.to_variant());
    }
    free::rotate(&mut cam, host.get("_roam_look").to());
    host.set("_roam_look", &Vector2::ZERO.to_variant());
    let covered = if CLIENT.own(host) & 8 != 0 {
        host.call("_covered", &[]).booleanize()
    } else {
        super::client_frame::covered(host)
    };
    let blocked =
        obj(host, "platform").is_some_and(|mut p| p.call("is_input_blocked", &[]).booleanize());
    let input = Input::singleton();
    let axis = |a: &str, b: &str| input.get_axis(a, b) as f32;
    let wish = if covered || blocked {
        Vector3::ZERO
    } else {
        Vector3::new(
            axis("gs_fps_left", "gs_fps_right"),
            axis("gs_fps_crouch", "gs_fps_jump"),
            axis("gs_fps_back", "gs_fps_forward"),
        )
    };
    let shift = input.is_physical_key_pressed(Key::SHIFT);
    let alt = input.is_physical_key_pressed(Key::ALT);
    let delta = host.clone().cast::<Node>().get_process_delta_time();
    camera.set_global_transform(free::step(&mut cam, wish, shift, alt && !shift, delta));
}
pub(super) fn drive(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 1 != 0 {
        return host.call("_drive_spectator_camera", &[]).booleanize();
    }
    let Some(mut camera) = obj(host, "camera").and_then(|c| c.try_cast::<Camera3D>().ok()) else {
        return false;
    };
    let parent = camera.get_parent();
    let client = host.clone().cast::<Node>();
    let ours = parent.as_ref() == Some(&client);
    if !views::status(host, false) {
        if ours {
            host.call("_place_camera", &[]);
        }
        refresh(host);
        return false;
    }
    if !ours {
        if let Some(mut parent) = parent {
            parent.remove_child(&camera);
        }
        client.clone().add_child(&camera);
        camera.set_current(true);
        if let Some(mut arm) = obj(host, "_arm").and_then(|n| n.try_cast::<Node>().ok()) {
            arm.queue_free();
            host.set("_arm", &Variant::nil());
        }
    }
    if let Some(mut model) = obj(host, "view_model").and_then(|n| n.try_cast::<Node3D>().ok()) {
        model.set_visible(false);
    }
    if views::status(host, true) {
        fly(host);
        refresh(host);
        return true;
    }
    host.set("_roam_seeded", &false.to_variant());
    let Some(game) = obj(host, "game") else {
        return true;
    };
    let Some(mut spec) = obj(&game, "spectate") else {
        return true;
    };
    if let Some(mut manager) = obj(&spec, "manager")
        && obj(&manager, "camera_world").is_none()
        && let Some(mut physics) = obj(&game, "physics")
    {
        manager.set("camera_world", &camera.get_world_3d().to_variant());
        let mut mask = |layer: &str| {
            physics
                .call("layer_mask", vslice![StringName::from(layer)])
                .to::<i64>()
        };
        manager.set("camera_mask", &(mask("world") | mask("prop")).to_variant());
    }
    if let Some(player) = obj(host, "player") {
        let pose = spectator::camera_for(&mut spec, &player.get("player_id"));
        if pose != Transform3D::IDENTITY {
            camera.set_global_transform(pose);
        }
    }
    refresh(host);
    true
}
