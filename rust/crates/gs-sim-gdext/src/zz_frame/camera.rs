//! Camera reparenting, the server's view rule, and the hands and lamps
//! that follow the camera when the player leaves spectator mode.
use super::{GSSimZzFrame, Obj, flag, floor, int, node3d, notices, obj, pins};
use crate::stock::Stock;
use godot::classes::{CollisionObject3D, Node, Node3D, Script};
use godot::prelude::*;

static CLIENT: Stock = Stock::new(
    "zz_client.gd",
    &[
        "_place_camera",
        "toggle_view",
        "_make_flash",
        "_make_flash_crowd",
        "_make_defib_hands",
        "_make_box_hands",
        "_flash_audio_ref",
        "spectate_step",
    ],
);
static RULES: Stock = Stock::new(
    "gs_player_view_rules.gd",
    &["resolve", "toggled", "may_toggle", "refusal"],
);
static GAME: Stock = Stock::new("zz_game.gd", &["flashlight_conf"]);

fn new(path: &str) -> Option<Obj> {
    godot::tools::try_load::<Script>(path)
        .ok()?
        .call("new", &[])
        .try_to()
        .ok()
}

fn place_camera(client: &mut Obj) {
    let (Some(mut camera), Some(player)) = (node3d(client, "camera"), node3d(client, "player"))
    else {
        return;
    };
    let Some(state) = obj(&player.clone().upcast(), "controller").and_then(|c| obj(&c, "state")) else {
        return;
    };
    if let Some(mut parent) = camera.get_parent() {
        parent.remove_child(&camera);
    }
    if let Some(mut arm) = node3d(client, "_arm") {
        arm.queue_free();
        client.set("_arm", &Variant::nil());
    }
    let eye = crate::zz_own::eye_position(&player.clone().upcast(), &state)
        - state.get("position").to::<Vector3>();
    client.set("_rig_height", &eye.y.to_variant());
    let third = flag(client, "third_person");
    let mut parent = player.clone();
    let mut focus = Variant::nil();
    if third
        && let Some(mut arm) = new("res://addons/gs_core/camera/gs_camera_boom.gd")
            .and_then(|v| v.try_cast::<Node3D>().ok())
    {
        arm.set_name("Chase");
        arm.set("spring_length", &2.6f64.to_variant());
        let mask = obj(client, "game").map_or(1, |game| crate::zz_asks::world_mask(&game));
        arm.set("collision_mask", &mask.to_variant());
        if let Ok(body) = player.try_cast::<CollisionObject3D>()
            && let Some(probe) = obj(&arm.clone().upcast(), "probe")
        {
            let rid = body.get_rid();
            let mut excluded = probe.get("_excluded").to::<Array<Rid>>();
            if rid.is_valid() && !excluded.contains(rid) {
                excluded.push(rid);
            }
        }
        arm.set("margin", &0.15f64.to_variant());
        arm.set("lift", &0.6f64.to_variant());
        parent.add_child(&arm);
        focus = arm.to_variant();
        client.set("_arm", &focus);
        parent = arm;
    }
    parent.add_child(&camera);
    camera.set_position(if third {
        Vector3::ZERO
    } else {
        Vector3::UP * eye.y
    });
    camera.set_rotation(Vector3::ZERO);
    if let Some(mut fade) = obj(client, "_fade") {
        fade.set("focus", &focus);
    }
    if let Some(mut model) = node3d(client, "view_model") {
        model.set_visible(!third);
    }
}

pub(crate) fn place(client: &mut Obj) {
    if !CLIENT.extends(client) || CLIENT.own(client) & 1 != 0 {
        client.call("_place_camera", &[]);
    } else {
        place_camera(client)
    }
}

fn switch(client: &mut Obj, pressed: bool) {
    let Some(mut rules) = obj(client, "game").and_then(|game| obj(&game, "view_rules")) else {
        return;
    };
    let current = flag(client, "third_person");
    let force = int(&rules, "force_view");
    let custom = !RULES.extends(&rules) || RULES.own(&rules) != 0;
    let wanted = if custom {
        rules
            .call(
                if pressed { "toggled" } else { "resolve" },
                vslice![current],
            )
            .booleanize()
    } else {
        match force {
            1 => false,
            2 => true,
            _ if pressed && force == 0 => !current,
            _ => current,
        }
    };
    if current == wanted {
        if pressed {
            let message = if custom {
                rules.call("refusal", &[]).stringify().to_string()
            } else {
                match force {
                    1 => "This server is first person only",
                    2 => "This server is third person only",
                    _ => "",
                }
                .to_string()
            };
            if !message.is_empty() {
                pins::shout(client, &message, 1.6);
            }
        }
        return;
    }
    client.set("third_person", &wanted.to_variant());
    if pressed || !crate::zz_asks::is_spectating(client) {
        place(client);
    }
    if pressed {
        if let Some(mut audio) = obj(client, "audio")
            && crate::zz_own::says_again(&audio, &["click"])
        {
            audio.call("click", &[]);
        } else {
            notices::play(client, "ui_click");
        }
    }
}

pub(crate) fn toggle(client: &mut Obj) {
    if !CLIENT.extends(client) || CLIENT.own(client) & 2 != 0 {
        client.call("toggle_view", &[]);
    } else {
        switch(client, true)
    }
}

fn spectate(client: &mut Obj, direction: i64) {
    if let Some(mut audio) = obj(client, "audio")
        && crate::zz_own::says_again(&audio, &["click"])
    {
        audio.call("click", &[]);
    } else {
        notices::play(client, "ui_click");
    }
    if let Some(bridge) = obj(client, "bridge") {
        crate::zz_ticks::net::ask_spectate(bridge, direction);
        return;
    }
    let (Some(mut host), Some(player)) = (
        obj(client, "game").and_then(|game| obj(&game, "spectate")),
        obj(client, "player"),
    ) else {
        return;
    };
    let id = player.get("player_id").stringify();
    let result = crate::spectate_camera::host::controls::step(&mut host, &id, direction);
    if let Ok(result) = result.try_to::<Obj>()
        && !flag(&result, "ok")
        && let Some(error) = obj(&result, "error")
        && let Some(mut chat) = obj(client, "chat")
    {
        chat.call("notice", vslice![error.get("message")]);
    }
}

pub(crate) fn spectate_step(client: &mut Obj, direction: i64) {
    if !CLIENT.extends(client) || CLIENT.own(client) & 128 != 0 {
        client.call("spectate_step", vslice![direction]);
    } else {
        spectate(client, direction)
    }
}

fn make_hands(client: &mut Obj, defib: bool) {
    let (field, key, name) = if defib {
        ("defib_hands", "ZzDefibHands", "DefibHands")
    } else {
        ("box_hands", "ZzBoxHands", "BoxHands")
    };
    if let Some(mut existing) = node3d(client, field) {
        existing.queue_free();
    }
    let Some(mut camera) = node3d(client, "camera") else {
        return;
    };
    let Some(mut hands) = floor::script(client, key)
        .and_then(|mut script| script.call("new", &[]).try_to::<Gd<Node3D>>().ok())
    else {
        return;
    };
    hands.set_name(name);
    client.set(field, &hands.to_variant());
    camera.add_child(&hands);
}

pub(super) fn hands(client: &mut Obj, defib: bool) {
    let bit = if defib { 16 } else { 32 };
    if !CLIENT.extends(client) || CLIENT.own(client) & bit != 0 {
        client.call(
            if defib {
                "_make_defib_hands"
            } else {
                "_make_box_hands"
            },
            &[],
        );
    } else {
        make_hands(client, defib)
    }
}

fn audio_ref(client: &mut Obj) -> Variant {
    if CLIENT.own(client) & 64 != 0 {
        return client.call("_flash_audio_ref", &[]);
    }
    let Some(manager) = obj(client, "audio")
        .and_then(|a| obj(&a, "manager"))
        .and_then(|m| m.try_cast::<Node>().ok())
        .filter(|m| m.is_inside_tree())
    else {
        return Variant::nil();
    };
    let Some(mut reference) = new("res://addons/gs_core/core/gs_node_ref.gd") else {
        return Variant::nil();
    };
    reference.set("mode", &0i64.to_variant());
    reference.set("path", &manager.get_path().to_variant());
    reference.to_variant()
}

fn make_flash(client: &mut Obj, crowd: bool) {
    let Some(mut game) = obj(client, "game") else {
        return;
    };
    let config = if GAME.extends(&game) && GAME.own(&game) == 0 {
        obj(&game, "flashlight_config")
    } else {
        None
    };
    let Some(config) = config.or_else(|| game.call("flashlight_conf", &[]).try_to::<Obj>().ok())
    else {
        return;
    };
    let mut parent = if crowd {
        client.clone().cast::<Node>()
    } else if let Some(camera) = node3d(client, "camera") {
        camera.upcast()
    } else {
        return;
    };
    let path = if crowd {
        "res://addons/gs_flashlight/runtime/gs_flashlight_crowd.gd"
    } else {
        "res://addons/gs_flashlight/runtime/gs_flashlight.gd"
    };
    let Some(mut lamp) = new(path).and_then(|v| v.try_cast::<Node>().ok()) else {
        return;
    };
    lamp.set_name(if crowd { "Flashlights" } else { "Flashlight" });
    lamp.set("config", &config.to_variant());
    if !crowd {
        lamp.set("handle_input", &false.to_variant());
        lamp.set("authoritative", &false.to_variant());
        let map = crate::zz_asks::dict(&game, "map_doc")
            .get("id")
            .map_or_else(GString::new, |v| v.stringify());
        let maps = config.get("allowed_maps").to::<PackedStringArray>();
        let allowed =
            flag(&config, "enabled") && (maps.is_empty() || maps.as_slice().contains(&map));
        lamp.set("allowed", &allowed.to_variant());
        let id = client.instance_id();
        lamp.connect(
            "switch_requested",
            &Callable::from_fn("flash_switch", move |_| {
                if let Ok(client) = Gd::<Object>::try_from_instance_id(id) {
                    GSSimZzFrame::flash_switch(false, client);
                }
                Ok(Variant::nil())
            }),
        );
    }
    lamp.set("audio", &audio_ref(client));
    client.set(
        if crowd { "flash_crowd" } else { "flash" },
        &lamp.to_variant(),
    );
    parent.add_child(&lamp);
}

pub(super) fn flash(client: &mut Obj, crowd: bool) {
    let bit = if crowd { 8 } else { 4 };
    if !CLIENT.extends(client) || CLIENT.own(client) & bit != 0 {
        client.call(
            if crowd {
                "_make_flash_crowd"
            } else {
                "_make_flash"
            },
            &[],
        );
    } else {
        make_flash(client, crowd)
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn spectate_step(mut client: Obj, direction: i64) {
        spectate(&mut client, direction)
    }
    #[func]
    fn place_camera(mut client: Obj) {
        place_camera(&mut client)
    }
    #[func]
    fn toggle_view(mut client: Obj) {
        switch(&mut client, true)
    }
    #[func]
    fn view_changed(mut client: Obj) {
        switch(&mut client, false)
    }
    #[func]
    fn make_hands(mut client: Obj, defib: bool) {
        make_hands(&mut client, defib)
    }
    #[func]
    fn make_flash(mut client: Obj, crowd: bool) {
        make_flash(&mut client, crowd)
    }
}
