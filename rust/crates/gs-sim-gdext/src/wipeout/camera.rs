//! The spectator's view selects which body is hidden before the round's interpolation.
use super::map::{child, flag, num, real};
use super::view::GSSimWipeoutView;
use crate::stock::Stock;
use godot::classes::{Camera3D, Node3D};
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
        .get(StringName::from(&target.to_string()))?
        .try_to()
        .ok()
}

fn line(client: &mut Obj, host: &mut Obj, key: &GString) {
    let Some(mut hud) = child(client, "hud") else {
        return;
    };
    let roam = client.get("_roam_binding");
    let binding = client.call("_key", &[roam]);
    host.set("roam_key", &binding);
    let text = host.call("line_for", vslice![key]);
    hud.call("set_watching", &[text]);
}

fn spectator(client: &mut Obj, mut camera: Gd<Camera3D>, mode: i64) -> bool {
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
        let mask = client.call("_level_mask", &[]);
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
            if fixed.is_valid()
                && let Some(mut view) = view(&manager, &key)
            {
                view.set("fixed_index", &fixed.call(vslice![key]));
            }
        }
        crate::spectate_camera::GSSimSpectateCamera::camera(native, manager, key.clone())
    } else {
        host.call("camera_for", vslice![key])
            .try_to()
            .unwrap_or(Transform3D::IDENTITY)
    };
    if mode == 6 {
        pose = client
            .call("_fly_free_camera", &[])
            .try_to()
            .unwrap_or(pose);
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
    pub(super) fn camera(&self, client: &mut Obj, player: Obj, camera: Gd<Camera3D>, mode: i64) {
        if spectator(client, camera.clone(), mode) {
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
