//! The cameras of a frame: a spectator's, a free one, and third person.

use crate::spectate_camera::free;
use godot::builtin::EulerOrder;
use godot::classes::input::MouseMode;
use godot::classes::{Camera3D, Input, Marker3D, Node, Node3D};
use godot::global::Key;
use godot::prelude::*;

use super::input::{pressed, truth};
use super::{GSSimClientFrame, new_of};
use crate::gs_net::match_link::{held, object};

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

fn strength(action: &str) -> real {
    let action = StringName::from(action);
    if godot::classes::InputMap::singleton().has_action(&action) {
        Input::singleton().get_action_strength(&action) as real
    } else {
        0.0
    }
}

fn camera_of(host: &Gd<Object>) -> Option<Gd<Camera3D>> {
    held(host, "camera").and_then(|c| c.try_cast::<Camera3D>().ok())
}

/// `game.spectate` and the host player's id.
fn spectator_of(host: &Gd<Object>) -> Option<(Gd<Object>, Gd<Object>, Variant)> {
    let game = held(host, "game")?;
    let spectate = held(&game, "spectate")?;
    let id = held(host, "player")?.get("player_id");
    Some((game, spectate, id))
}

pub(super) fn spectator(frame: &GSSimClientFrame, host: Gd<Node>, roam_action: StringName) -> bool {
    let mut host_object = host.clone().upcast::<Object>();
    let Some(mut camera) = camera_of(&host_object) else {
        return false;
    };
    let parent = camera.get_parent();
    let ours = parent.as_ref() == Some(&host);
    let mut view_model = held(&host_object, "view_model").and_then(|v| v.try_cast::<Node3D>().ok());
    if !truth(&mut host_object, "is_spectating") {
        frame.key_told.set(None);
        if ours {
            host_object.call("_place_camera", &[]);
            if let Some(model) = view_model.as_mut() {
                model.set_visible(true);
            }
        }
        if let Some(mut hud) = held(&host_object, "hud") {
            hud.call("set_watching", &["".to_variant()]);
        }
        return false;
    }
    // The camera leaves the player's node while they watch: an arm or a body above it would move it again.
    if !ours {
        if let Some(mut parent) = parent {
            parent.remove_child(&camera);
        }
        host.clone().add_child(&camera);
        camera.set_current(true);
        if let Some(arm) = held(&host_object, "_arm")
            && let Ok(mut arm) = arm.try_cast::<Node>()
        {
            arm.queue_free();
            host_object.set("_arm", &Variant::nil());
        }
    }
    // A view model left on is somebody else's gun drawn in front of the camera.
    if let Some(model) = view_model.as_mut() {
        model.set_visible(false);
    }
    let Some((game, mut spectate, id)) = spectator_of(&host_object) else {
        return true;
    };
    // Chase and death cameras pulled out of the level by gs-spectate, given it.
    if let (Some(mut manager), Some(mut physics)) =
        (held(&spectate, "manager"), held(&game, "physics"))
        && held(&manager, "camera_world").is_none()
    {
        let world = camera
            .get_world_3d()
            .map_or(Variant::nil(), |w| w.to_variant());
        manager.set("camera_world", &world);
        let mask = if host_object.has_method("_level_mask") {
            host_object.call("_level_mask", &[])
        } else {
            let mut of = |name: &str| {
                physics
                    .call("layer_mask", &[StringName::from(name).to_variant()])
                    .try_to_relaxed::<i64>()
                    .unwrap_or(0)
            };
            (of("world") | of("prop")).to_variant()
        };
        manager.set("camera_mask", &mask);
    }
    let mut pose = crate::spectate_camera::host::camera_for(&mut spectate, &id);
    if crate::spectate_camera::host::roaming(&spectate, &id.stringify()) {
        pose = fly(frame, host_object.clone());
    } else {
        host_object.set("_free_cam", &Variant::nil());
    }
    // Identity is gs-spectate's "no answer"; the last frame is better than the world's origin.
    if pose != Transform3D::IDENTITY {
        camera.set_global_transform(pose);
    }
    if let Some(mut hud) = held(&host_object, "hud") {
        // A key is only rebound under a menu, so its name is asked for when the view opens and
        // while the pointer is free, never on an ordinary watched frame.
        let told = Some(spectate.instance_id());
        if frame.key_told.get() != told
            || Input::singleton().get_mouse_mode() != MouseMode::CAPTURED
        {
            frame.key_told.set(told);
            let key = host_object.call("_key", &[roam_action.to_variant()]);
            spectate.set("roam_key", &key);
        }
        let line = crate::spectate_camera::host::line_for(&mut spectate, &id);
        hud.call("set_watching", &[line]);
    }
    true
}

/// The host's `_free_cam`, made on the first use; `true` when it was.
fn free_cam(frame: &GSSimClientFrame, host: &mut Gd<Object>) -> Option<(Gd<Object>, bool)> {
    if let Some(cam) = held(host, "_free_cam") {
        return Some((cam, false));
    }
    let cam = new_of(&frame.free_cam, &[])?;
    host.set("_free_cam", &cam.to_variant());
    Some((cam, true))
}

fn delta_of(host: &mut Gd<Object>) -> Variant {
    host.clone()
        .cast::<Node>()
        .get_process_delta_time()
        .to_variant()
}

fn roam_look(host: &Gd<Object>) -> Vector2 {
    host.get("_roam_look").try_to().unwrap_or(Vector2::ZERO)
}

pub(super) fn fly(frame: &GSSimClientFrame, mut host: Gd<Object>) -> Transform3D {
    let Some(camera) = camera_of(&host) else {
        return Transform3D::IDENTITY;
    };
    let Some((game, spectate, id)) = spectator_of(&host) else {
        return Transform3D::IDENTITY;
    };
    let Some((mut cam, fresh)) = free_cam(frame, &mut host) else {
        return Transform3D::IDENTITY;
    };
    if fresh {
        cam.set("rules", &game.get("spectate_rules"));
        free::start(&mut cam, camera.get_global_transform());
    }
    let sensitivity = held(&host, "_sampler")
        .and_then(|s| held(&s, "tunables"))
        .and_then(|t| t.get("mouse_sensitivity").try_to_relaxed::<f64>().ok())
        .map_or(0.0025, f64::to_radians) as real;
    let look = -roam_look(&host) * sensitivity;
    free::rotate(&mut cam, look);
    host.set("_roam_look", &Vector2::ZERO.to_variant());

    let mut wish = Vector3::ZERO;
    if truth(&mut host, "_pointer_ours") && !truth(&mut host, "_covered") {
        wish = Vector3::new(
            strength("gs_fps_right") - strength("gs_fps_left"),
            strength("gs_fps_jump") - strength("gs_fps_crouch"),
            strength("gs_fps_forward") - strength("gs_fps_back"),
        );
    }
    let delta = delta_of(&mut host)
        .try_to_relaxed::<f64>()
        .unwrap_or_default();
    let pose = free::step(
        &mut cam,
        wish,
        pressed(&StringName::from("gs_fps_sprint")),
        pressed(&StringName::from("gs_fps_walk")),
        delta,
    );
    // Kept in the manager too, so a later hand-over starts from it.
    if let Some(mut manager) = held(&spectate, "manager") {
        crate::spectate_camera::host::free_pose(&mut manager, &id.stringify(), pose);
    }
    pose
}

pub(super) fn buses_spectator(
    game: Option<Gd<Object>>,
    own: Option<Gd<Object>>,
    eye: Option<Gd<Object>>,
) -> bool {
    let (Some(game), Some(own), Some(eye)) = (game, own, eye) else {
        return false;
    };
    let Ok(mut eye) = eye.try_cast::<Camera3D>() else {
        return false;
    };
    let Some(mut spectate) = held(&game, "spectate") else {
        return false;
    };
    let id = own.get("player_id");
    static HOST: crate::stock::Stock =
        crate::stock::Stock::new("gs_spectator_host.gd", &["is_spectating", "camera_for"]);
    let own = HOST.own(&spectate);
    let watching = if HOST.extends(&spectate) && own & 1 == 0 {
        crate::spectate_camera::host::watching(&spectate, &id.stringify()).0 != 0
    } else {
        spectate
            .call("is_spectating", std::slice::from_ref(&id))
            .booleanize()
    };
    if !watching {
        return false;
    }
    // The chase and death cameras pulled out of the bowl by gs-spectate, given the level.
    if let Some(mut manager) = held(&spectate, "manager")
        && held(&manager, "camera_world").is_none()
    {
        let world = eye
            .get_world_3d()
            .map_or(Variant::nil(), |w| w.to_variant());
        manager.set("camera_world", &world);
        manager.set("camera_mask", &1i64.to_variant());
    }
    let pose = if HOST.extends(&spectate) && own & 2 == 0 {
        crate::spectate_camera::host::camera(&spectate, id.stringify())
    } else {
        spectate
            .call("camera_for", &[id])
            .try_to()
            .unwrap_or(Transform3D::IDENTITY)
    };
    // Identity is "no pose to give" (a target not drawn yet): the last frame's is a better picture.
    if pose != Transform3D::IDENTITY {
        eye.set_global_transform(pose);
    }
    true
}

pub(super) fn buses_free(frame: &GSSimClientFrame, mut host: Gd<Object>) {
    let Some(mut camera) = camera_of(&host) else {
        return;
    };
    let Some((mut cam, _)) = free_cam(frame, &mut host) else {
        return;
    };
    let rules = held(&host, "game")
        .and_then(|g| held(&g, "spectate"))
        .and_then(|s| held(&s, "manager"))
        .map_or(Variant::nil(), |m| m.get("rules"));
    cam.set("rules", &rules);
    let seed = !flag(&host, "_roam_seeded");
    if seed {
        // The camera still holds last frame's pose: where this spectator was looking.
        free::start(&mut cam, camera.get_global_transform());
        host.set("_roam_seeded", &true.to_variant());
        host.set("_roam_look", &Vector2::ZERO.to_variant());
    }
    let movement = roam_look(&host);
    free::rotate(&mut cam, movement);
    host.set("_roam_look", &Vector2::ZERO.to_variant());

    let mut wish = Vector3::ZERO;
    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    let covered = crate::buses_port::net::covered(&mut host);
    #[cfg(not(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    )))]
    let covered = truth(&mut host, "_covered");
    static POINTER: crate::stock::Stock =
        crate::stock::Stock::new("bfh_client.gd", &["_pointer_ours"]);
    let pointer = if POINTER.extends(&host) && POINTER.own(&host) == 0 {
        Input::singleton().get_mouse_mode() == godot::classes::input::MouseMode::CAPTURED
    } else {
        truth(&mut host, "_pointer_ours")
    };
    if !covered && (held(&host, "settings").is_none() || pointer) {
        let input = Input::singleton();
        let axis = |from: &str, to: &str| input.get_axis(from, to) as real;
        wish = Vector3::new(
            axis("gs_fps_left", "gs_fps_right"),
            axis("gs_fps_crouch", "gs_fps_jump"),
            axis("gs_fps_back", "gs_fps_forward"),
        );
    }
    let input = Input::singleton();
    let shift = input.is_physical_key_pressed(Key::SHIFT);
    let alt = input.is_physical_key_pressed(Key::ALT);
    let delta = host
        .clone()
        .try_cast::<Node>()
        .ok()
        .map_or(0.0, |node| node.get_process_delta_time());
    let pose = free::step(&mut cam, wish, shift, alt && !shift, delta);
    camera.set_global_transform(pose);
}

pub(super) fn buses_third(
    frame: &GSSimClientFrame,
    mut host: Gd<Object>,
    delta: f64,
    offset: Vector3,
    bus_offset: Vector3,
    bus_rise: real,
) {
    static PROBE: crate::stock::Stock =
        crate::stock::Stock::new("gs_camera_probe.gd", &["reset", "resolve"]);
    if !flag(&host, "third_person") {
        if let Some(mut probe) = held(&host, "_probe") {
            if PROBE.extends(&probe) && PROBE.own(&probe) & 1 == 0 {
                probe.set("_last_usec", &0i64.to_variant());
                if let Ok(mut native) = probe
                    .get("_native")
                    .try_to::<Gd<crate::camera_probe::GSSimCameraProbe>>()
                {
                    native.bind_mut().reset()
                }
            } else {
                probe.call("reset", &[]);
            }
        }
        if let Some(mut fade) = held(&host, "_fade") {
            fade.set("focus", &Variant::nil());
        }
        return;
    }
    let (Some(mut camera), Some(mut player)) = (camera_of(&host), held(&host, "player")) else {
        return;
    };
    let probe = held(&host, "_probe").or_else(|| {
        let world = camera.get_world_3d()?;
        let mut probe = new_of(&frame.probe, &[world.to_variant(), 1i64.to_variant()])?;
        let rid = player.call("get_rid", &[]);
        probe.call("add_excluded_object", &[rid]);
        host.set("_probe", &probe.to_variant());
        Some(probe)
    });
    let Some(mut probe) = probe else {
        return;
    };
    let riding = flag(&player, "riding");
    let transform = camera.get_global_transform();
    let pivot = transform.origin
        + if riding {
            Vector3::UP * bus_rise
        } else {
            Vector3::ZERO
        };
    let wanted = pivot + transform.basis * if riding { bus_offset } else { offset };
    let at = if PROBE.extends(&probe) && PROBE.own(&probe) & 2 == 0 {
        probe
            .get("_native")
            .try_to::<Gd<crate::camera_probe::GSSimCameraProbe>>()
            .ok()
            .map_or(wanted, |mut native| {
                native
                    .bind_mut()
                    .resolve(probe.clone().cast::<RefCounted>(), pivot, wanted, delta)
            })
    } else {
        probe
            .call("resolve", vslice![pivot, wanted, delta])
            .try_to()
            .unwrap_or(wanted)
    };
    camera.set_global_position(at);
    if let Some(mut fade) = held(&host, "_fade") {
        fade.set("focus", &player.to_variant());
    }
}

pub(super) fn look_at_me(frame: &GSSimClientFrame, host: Gd<Node>, world_mask: i64) {
    let mut host = host.upcast::<Object>();
    let (Some(game), Some(mut player), Some(mut camera)) =
        (held(&host, "game"), held(&host, "player"), camera_of(&host))
    else {
        return;
    };
    let mut third = flag(&host, "third_person");
    if let Some(mut rules) = held(&game, "view_rules") {
        static VIEW: crate::stock::Stock =
            crate::stock::Stock::new("gs_player_view_rules.gd", &["resolve"]);
        third = if !VIEW.extends(&rules) || VIEW.own(&rules) != 0 {
            rules.call("resolve", &[third.to_variant()]).booleanize()
        } else {
            // `FIRST_ONLY` and `THIRD_ONLY`; any other value leaves the player's choice.
            match rules.get("force_view").try_to::<i64>().unwrap_or_default() {
                1 => false,
                2 => true,
                _ => third,
            }
        };
        host.set("third_person", &third.to_variant());
    }
    let Some(controller) = held(&player, "controller") else {
        return;
    };
    let Some(state) = held(&controller, "state") else {
        return;
    };
    static EYE: crate::stock::Stock =
        crate::stock::Stock::new("lm_player.gd", &["drawn_eye_position"]);
    let eye = if EYE.own(&player) != 0 {
        player
            .call("drawn_eye_position", &[])
            .try_to::<Vector3>()
            .unwrap_or_default()
    } else {
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        let drawn = crate::player_controller::controller_draw::render_state(controller);
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        let drawn = controller.clone().call("render_state", &[]);
        let Some(drawn) = object(&drawn) else {
            return;
        };
        let height = if drawn.get("crouch_fraction").to::<f64>() > 0.5 {
            0.96
        } else {
            1.6
        };
        drawn.get("position").to::<Vector3>() + Vector3::UP * height
    };
    let angle = |name: &str| {
        state
            .get(name)
            .try_to_relaxed::<f64>()
            .unwrap_or(0.0)
            .to_radians() as real
    };
    let basis = Basis::from_euler(
        EulerOrder::YXZ,
        Vector3::new(angle("pitch"), angle("yaw"), 0.0),
    );

    let fade = held(&host, "_fade").or_else(|| {
        // The host's script builds it: its class and the bodies it fades are the script's.
        object(&host.call("_make_fade", &[]))
    });
    if third {
        let probe = held(&host, "_probe").or_else(|| {
            let world = camera.get_world_3d()?;
            let probe = new_of(&frame.probe, &[world.to_variant(), world_mask.to_variant()])?;
            host.set("_probe", &probe.to_variant());
            Some(probe)
        });
        let back = basis.col_c() * 3.2 + Vector3::new(0.0, 0.6, 0.0);
        let mut at = eye + back;
        if let Some(mut probe) = probe {
            let delta = delta_of(&mut host);
            let resolved = probe.call("resolve", &[eye.to_variant(), at.to_variant(), delta]);
            at = resolved.try_to().unwrap_or(eye);
        }
        camera.set_global_transform(Transform3D::new(basis, at));
        let body = player.clone().try_cast::<Node>().ok();
        let focus = held(&host, "_focus")
            .and_then(|f| f.try_cast::<Marker3D>().ok())
            .filter(|f| f.get_parent() == body);
        let focus = focus.or_else(|| {
            let mut body = body?;
            let mut focus = Marker3D::new_alloc();
            focus.set_name("CameraFocus");
            focus.set_position(Vector3::new(0.0, 1.5, 0.0));
            body.add_child(&focus);
            host.set("_focus", &focus.to_variant());
            Some(focus)
        });
        if let (Some(mut fade), Some(focus)) = (fade, focus) {
            fade.set("focus", &focus.to_variant());
        }
    } else {
        if let Some(mut probe) = held(&host, "_probe") {
            probe.call("reset", &[]);
        }
        camera.set_global_transform(Transform3D::new(basis, eye));
        if let Some(mut fade) = fade {
            fade.set("focus", &Variant::nil());
        }
    }
}
