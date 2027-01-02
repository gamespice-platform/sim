//! Airdrift's client clock and drawn frame. A covered client sends neutral commands so the
//! server keeps moving it, while the sampler keeps its mouse motion for the first uncovered tick.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, Input, InputMap, Node, Node3D, input::MouseMode};
use godot::global::{Key, MouseButton};
use godot::prelude::*;
use std::{cell::Cell, rc::Rc};
type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAirdriftClientNode {
    base: Base<Node>,
    present: Option<Gd<super::present::GSSimAirdriftPresent>>,
    crew: Option<Gd<super::crew::GSSimAirdriftCrew>>,
    /// Where the free camera stands. The shake and the rig move the camera itself every frame.
    roam: Rc<Cell<Transform3D>>,
}

#[godot_api]
impl INode for GSSimAirdriftClientNode {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::event(&mut client, event);
    }
    fn physics_process(&mut self, delta: f64) {
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        drive(&client, delta);
    }
    fn process(&mut self, delta: f64) {
        let client = self.to_gd().upcast::<Object>();
        let present = self
            .present
            .get_or_insert_with(super::present::GSSimAirdriftPresent::new_gd)
            .clone();
        let crew = self
            .crew
            .get_or_insert_with(super::crew::GSSimAirdriftCrew::new_gd)
            .clone();
        let roam = self.roam.clone();
        let _free = self.base_mut();
        frame(client, delta, present, crew, &roam);
    }
}

/// What the client's GDScript and the callables it hands out (the platform's `busy_fn`, the game's `covered`) ask.
#[godot_api]
impl GSSimAirdriftClientNode {
    /// True while the load gate covers the screen: no key, no mouse turn, no run.
    #[func(gd_self)]
    fn _covered(this: Gd<Self>) -> bool {
        covered(&this.upcast())
    }
    /// Something other than the cover has the keyboard or the screen.
    #[func(gd_self)]
    fn _input_busy(this: Gd<Self>) -> bool {
        input_busy(&this.upcast())
    }
    /// Whether a menu page is open.
    #[func(gd_self)]
    fn overlay_open(this: Gd<Self>) -> bool {
        overlay(&this.upcast())
    }
    /// Whether the pointer is a look input: captured, or `mouse_capture_override` when a suite set it.
    #[func(gd_self)]
    fn mouse_drives_view(this: Gd<Self>) -> bool {
        drives_view(&this.upcast())
    }
    /// Whether the trigger is down: the left button while the pointer is the view's, or a finger on FIRE.
    #[func(gd_self)]
    fn fire_wanted(this: Gd<Self>) -> bool {
        trigger(&this.upcast())
    }
}

fn overlay(client: &Obj) -> bool {
    obj(client, "menu").is_some_and(crate::input_gates::screens)
}

fn spectating(client: &Obj) -> bool {
    flag(client, "roaming") || !client.get("spectating").to::<StringName>().is_empty()
}

fn input_busy(client: &Obj) -> bool {
    overlay(client)
        || obj(client, "presentation").is_some_and(|p| crate::input_gates::busy(&p))
        || spectating(client)
}

fn drives_view(client: &Obj) -> bool {
    let mode = client.get("mouse_capture_override");
    if mode.is_nil() {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    } else {
        mode.booleanize()
    }
}

/// The touch overlay follows the active sampler and pauses while anything else has the screen.
fn sync_touch(client: &Obj, touch: &Obj) {
    let Some(mut controls) = obj(touch, "controls") else {
        return;
    };
    if let Some(sampler) = sampler(client)
        && obj(&controls, "sampler").as_ref() != Some(&sampler)
    {
        let layout = touch.clone().call("layout", &[]);
        controls.call("setup", &[sampler.to_variant(), layout]);
    }
    let paused = covered(client) || input_busy(client);
    if flag(&controls, "paused") != paused {
        controls.set("paused", &paused.to_variant());
    }
    if let Some(mut button) =
        obj(touch, "menu_button").and_then(|b| b.try_cast::<godot::classes::Control>().ok())
    {
        let shown = flag(&controls, "touch");
        if button.is_visible() != shown {
            button.set_visible(shown);
        }
    }
}

pub(super) fn covered(client: &Obj) -> bool {
    static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
    obj(client, "gate").is_some_and(|mut gate| {
        if GATE.extends(&gate) && GATE.own(&gate) == 0 {
            whole(&gate, "_state") != 2
        } else {
            !gate.call("is_open", &[]).booleanize()
        }
    })
}

fn drive(client: &Obj, delta: f64) {
    if flag(client, "_offline") {
        return;
    }
    let (Some(mut net), Some(bridge)) = (obj(client, "net"), obj(client, "bridge")) else {
        return;
    };
    if !crate::net_frame::running(&net) {
        return;
    }
    crate::net_frame::flush_reconcile(&mut net);
    let Some(clock) = obj(&net, "clock") else {
        return;
    };
    let ticks = crate::net_clock_frame::advance(&clock, delta);
    for pass in 0..ticks {
        if !crate::net_clock_frame::synced(&clock) {
            continue;
        }
        let command = if covered(client) {
            crate::player_controller::drive::new_command()
        } else {
            obj(client, "_sampler").and_then(|sampler| {
                crate::player_controller::sampler::sample_command(sampler, delta)
            })
        };
        if let Some(command) = command {
            let tick = crate::net_clock_frame::input_tick(&clock) - (ticks - 1 - pass);
            crate::gs_net::airdrift::client_tick(bridge.clone(), tick, command.to_variant());
        }
    }
}

pub(super) fn sampler(client: &Obj) -> Option<Obj> {
    if flag(client, "_offline")
        && let Some(player) = obj(client, "player")
    {
        return obj(&player, "sampler");
    }
    obj(client, "_sampler")
}

fn fold(client: &Obj, mut player: Obj) {
    let spectating = spectating(client);
    let look = sampler(client)
        .filter(|s| !spectating && s.has_method("look_now"))
        .map(crate::player_controller::sampler::look_now)
        .unwrap_or_default();
    player.set("view_now", &look);
    let net = obj(client, "net").filter(|_| !flag(client, "_offline"));
    let mut offset = Vector3::ZERO;
    if let Some(predictor) = net
        .as_ref()
        .and_then(|net| obj(net, "predictor"))
        .and_then(|predictor| obj(&predictor, "_native"))
        && let Ok(native) = predictor.try_cast::<crate::predict::GSSimPredictor>()
        && let Some(bridge) = obj(client, "bridge")
    {
        let behaviours: AnyDictionary = bridge.get("_behaviours").to();
        if let Some(mine) = behaviours
            .get(whole(&bridge, "local_player_id"))
            .and_then(|v| v.try_to::<Obj>().ok())
            && obj(&mine, "player").as_ref() == Some(&player)
            && let Some(identity) = obj(&mine, "identity")
        {
            offset = native.bind().visual_offset(whole(&identity, "net_id"), -1);
        }
    }
    player.set("drawn_offset", &offset.to_variant());
    if let Some(mut controller) = obj(&player, "controller") {
        let clock = net
            .filter(crate::net_frame::running)
            .map(|net| net.get("clock"))
            .unwrap_or_default();
        controller.set("render_clock", &clock);
    }
}

fn active(player: &Obj) -> Option<Gd<Camera3D>> {
    let rig = obj(player, "camera")?;
    rig.get(if whole(&rig, "mode") == 1 {
        "third"
    } else {
        "first"
    })
    .try_to()
    .ok()
}

fn watched(game: &Obj, player: &Obj) -> (i64, GString) {
    obj(game, "spectate")
        .map(|host| {
            crate::spectate_camera::host::watching(&host, &player.get("player_id").stringify())
        })
        .unwrap_or_default()
}

fn draw(
    client: &Obj,
    game: &Obj,
    delta: f64,
    present: Gd<super::present::GSSimAirdriftPresent>,
    crew: Gd<super::crew::GSSimAirdriftCrew>,
) {
    let players: AnyDictionary = game.get("players").to();
    let pose = present.bind().present(players.clone(), delta, false);
    if let Ok(batch) = client
        .get("_figure_driver")
        .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
    {
        crate::figure_batch::GSSimFigureBatch::animate(
            batch,
            pose.at(0).to(),
            pose.at(1).to(),
            pose.at(2).to(),
            -1,
        );
    }
    present.bind().hats(players.clone());
    let player = obj(client, "player");
    let hide = settings(client).is_some_and(|s| {
        crate::settings::read(
            &s,
            &StringName::from("hide_others"),
            false.to_variant(),
            "get_bool",
        )
        .booleanize()
    });
    let (mode, target) = player
        .as_ref()
        .map(|player| watched(game, player))
        .unwrap_or_default();
    let shown = if hide && mode != 0 {
        StringName::from(&target)
    } else {
        StringName::default()
    };
    let inside = if mode == 4 {
        StringName::from(&target)
    } else {
        StringName::default()
    };
    crew.bind().show_others(
        players,
        player.and_then(|p| p.try_cast::<Node3D>().ok()),
        hide,
        shown,
        inside,
    );
}

fn settings(client: &Obj) -> Option<Obj> {
    obj(client, "presentation").and_then(|p| obj(&p, "settings"))
}

fn look(client: &Obj) {
    let (Some(settings), Some(mut tunables)) = (
        settings(client),
        sampler(client).and_then(|s| obj(&s, "tunables")),
    ) else {
        return;
    };
    let sensitivity = crate::settings::read(
        &settings,
        &StringName::from("sensitivity"),
        2.5.to_variant(),
        "get_float",
    )
    .to::<f64>()
    .max(0.0)
        * 0.022;
    let invert = crate::settings::read(
        &settings,
        &StringName::from("invert_mouse"),
        false.to_variant(),
        "get_bool",
    );
    if num(&tunables, "mouse_sensitivity") != sensitivity {
        tunables.set("mouse_sensitivity", &sensitivity.to_variant());
    }
    if tunables.get("invert_look_y") != invert {
        tunables.set("invert_look_y", &invert);
    }
}

pub(super) fn trigger(client: &Obj) -> bool {
    if obj(client, "touch")
        .and_then(|t| obj(&t, "controls"))
        .is_some_and(|mut c| crate::gs_mobile::controls::held(&mut c, &StringName::from("fire")))
    {
        return true;
    }
    static EDIT: Stock = Stock::new("gs_game_map_edit_mode.gd", &["is_active"]);
    if obj(client, "map_edit").is_some_and(|mut edit| {
        if EDIT.extends(&edit) && EDIT.own(&edit) == 0 {
            obj(&edit, "editor").is_some()
                || (obj(&edit, "shell").is_some() && obj(&edit, "world_editor").is_none())
        } else {
            edit.call("is_active", &[]).booleanize()
        }
    }) {
        return false;
    }
    drives_view(client) && Input::singleton().is_mouse_button_pressed(MouseButton::LEFT)
}

fn frame(
    mut client: Obj,
    delta: f64,
    present: Gd<super::present::GSSimAirdriftPresent>,
    crew: Gd<super::crew::GSSimAirdriftCrew>,
    roam: &Cell<Transform3D>,
) {
    if !flag(&client, "_offline")
        && let Some(mut net) = obj(&client, "net")
    {
        crate::net_frame::interpolate_frame(&mut net);
    }
    let bridge = obj(&client, "bridge");
    if let Some(bridge) = bridge.clone() {
        let text = if crate::gs_net::airdrift::in_transit(&bridge) {
            crate::gs_net::airdrift::transfer::cover(&bridge).to_variant()
        } else {
            GString::new().to_variant()
        };
        if client.get("_transit_text") != text {
            client.call("_cover_transit", &[text]);
        }
    }
    if let Some(touch) = obj(&client, "touch") {
        sync_touch(&client, &touch);
    }
    let player = obj(&client, "player");
    if let Some(player) = player.clone() {
        fold(&client, player);
    }
    let game = obj(&client, "game");
    if let Some(game) = game.as_ref() {
        draw(&client, game, delta, present, crew);
        if let (Some(layer), Some(player), Some(bridge), Some(hud)) = (
            obj(game, "weapon_layer"),
            player.as_ref(),
            bridge.as_ref(),
            obj(&client, "hud"),
        ) {
            let down = InputMap::singleton().has_action("airdrift_use")
                && Input::singleton().is_action_pressed("airdrift_use");
            if down != flag(&client, "_use_was_down") {
                client.set("_use_was_down", &down.to_variant());
                crate::gs_net::airdrift::use_key(bridge, down);
            }
            let key = StringName::from(&format!("u{}", whole(bridge, "local_player_id")));
            let arsenal = obj(game, "combat")
                .and_then(|c| c.get("_kit").to::<VarDictionary>().get(&key))
                .and_then(|kit| kit.try_to::<VarDictionary>().ok())
                .and_then(|kit| kit.get("arsenal"))
                .unwrap_or_default();
            let fill = prompt(&layer, player, &arsenal, down, delta);
            if let Some(mut cross) = obj(&hud, "_crosshair")
                && num(&cross, "hold_progress") != fill
            {
                cross.set("hold_progress", &fill.to_variant());
            }
        }
    }
    if let Some(mut bridge) = bridge {
        bridge.set("attack_wanted", &trigger(&client).to_variant());
    }
    look(&client);
    let camera = player.as_ref().and_then(active);
    if let Some(player) = player.as_ref() {
        light(&client, player, delta);
    }
    if let Some(presentation) = obj(&client, "presentation") {
        effects(
            &client,
            presentation,
            game.as_ref(),
            player.as_ref(),
            camera.as_ref(),
            delta,
        );
    }
    if let (Some(game), Some(player), Some(camera)) = (game, player, camera) {
        spectator(&mut client, &game, &player, camera, roam, delta);
    }
    if let Some(mut killcam) = obj(&client, "killcam") {
        killcam.set(
            "hide_while_playing",
            &varray![&client.get("hud")].to_variant(),
        );
        crate::killcam_clock::client::host::frame(&mut killcam);
    }
}

/// The panel over the weapon looked at; returns the crosshair ring's fill, 0..1. The panel's own circle stays off.
fn prompt(layer: &Obj, player: &Obj, arsenal: &Variant, down: bool, delta: f64) -> f64 {
    let (Some(drops), Some(rules), Some(key)) = (
        obj(layer, "drops"),
        obj(layer, "rules"),
        obj(layer, "_client_key"),
    ) else {
        return 0.0;
    };
    if layer.get("_view").is_nil() {
        layer.clone().call("_make_view", &[]);
    }
    let Ok(view) = layer.get("_view").try_to::<Gd<Node3D>>() else {
        return 0.0;
    };
    let Some(controller) = obj(player, "controller") else {
        return 0.0;
    };
    let (Some(motor), Some(state)) = (obj(&controller, "motor"), obj(&controller, "state")) else {
        return 0.0;
    };
    let Some(eye) = crate::script_answers::eye(&motor, &state) else {
        return 0.0;
    };
    let aim = super::hands::aim(
        crate::fps_state::value::<f64>(&state, "yaw"),
        num(&state, "pitch"),
    );
    crate::port_gs_weapon::prompt::GSSimWeaponPrompt::frame(
        view,
        key,
        drops,
        rules,
        arsenal.try_to::<Obj>().ok(),
        eye,
        aim,
        down,
        delta,
    )
}

fn light(client: &Obj, player: &Obj, delta: f64) {
    let Some(mut light) = obj(client, "flashlight").filter(|f| flag(f, "on")) else {
        return;
    };
    let Some(eye) =
        obj(player, "camera").and_then(|rig| rig.get("first").try_to::<Gd<Camera3D>>().ok())
    else {
        return;
    };
    let (Ok(mut beam), Ok(image), Ok(texture), Ok(node)) = (
        light
            .get("_held")
            .try_to::<Gd<crate::held_light::GSSimHeldLight>>(),
        light.get("_image").try_to(),
        light.get("_texture").try_to(),
        light.clone().try_cast::<Node3D>(),
    ) else {
        return;
    };
    let metres = 0.01905;
    let offset = light.get("offset_units").to::<Vector3>() * metres;
    let cone = Vector2::new(
        num(&light, "cone_degrees") as f32,
        num(&light, "core_degrees") as f32,
    );
    let reach = Vector2::new(
        num(&light, "range_units") as f32,
        num(&light, "reference_units") as f32,
    ) * metres;
    beam.bind_mut().present(
        node,
        image,
        texture,
        eye.get_global_transform(),
        delta,
        !flag(&light, "_placed"),
        num(&light, "follow_rate"),
        offset,
        cone,
        light.get("colour").to(),
        num(&light, "energy"),
        reach,
    );
    light.set("_placed", &true.to_variant());
}

fn effects(
    client: &Obj,
    mut p: Obj,
    game: Option<&Obj>,
    player: Option<&Obj>,
    camera: Option<&Gd<Camera3D>>,
    delta: f64,
) {
    let (eye, forward) = camera.map_or((Vector3::ZERO, Vector3::FORWARD), |camera| {
        let at = camera.get_global_transform();
        (at.origin, -at.basis.col_c())
    });
    if let Some(slides) =
        obj(client, "platform").and_then(|platform| obj(&platform, "slide_sounds"))
        && let Some(mut steps) = obj(&p, "steps")
    {
        steps.set("surf_rules", &slides.get("surf_rules"));
    }
    if let Some(mut audio) = obj(&p, "audio") {
        audio.set("listener_position", &eye.to_variant());
        if let Ok(tails) = p
            .get("_tails")
            .try_to::<Gd<super::tails::GSSimAirdriftTails>>()
        {
            super::tails::GSSimAirdriftTails::step(tails, audio, 10_f64.powf(-9.0 / 20.0), delta);
        }
    }
    if let Some(mut fx) = obj(&p, "fx") {
        fx.set("viewer_position", &eye.to_variant());
        fx.set("viewer_forward", &forward.to_variant());
        crate::gs_fx::manager_frame(&fx, delta);
    }
    if let Some(game) = game {
        if let Some(layout) = obj(game, "player_stack")
            .and_then(|s| obj(&s, "physics"))
            .and_then(|f| obj(&f, "layout"))
            && let Some(body) = player.and_then(|p| p.clone().try_cast::<Node3D>().ok())
        {
            let space = body
                .get_world_3d()
                .and_then(|world| world.get_direct_space_state());
            let mask = crate::stock::layer_mask(&layout, &["world"]);
            super::tails::roof(&p, delta, eye, &space, mask);
        }
        if let Some(hud) = obj(client, "hud") {
            super::tails::GSSimAirdriftTails::fit_chat(p.clone(), super::hud::timer_rect(&hud));
        }
        if let Some(state) = player
            .and_then(|p| obj(p, "controller"))
            .and_then(|c| obj(&c, "state"))
        {
            let stance = crate::script_answers::stance(&state);
            super::tails::GSSimAirdriftTails::movement(
                p.clone(),
                stance.grounded,
                stance.speed,
                state.get("position").to(),
            );
        }
        let players = game.get("players").to::<AnyDictionary>().values_array();
        if obj(&p, "steps").is_some() && p.get("_walkers") != players.to_variant() {
            p.call("_on_walkers_changed", &[players.to_variant()]);
        }
    }
    if let Some(camera) = camera
        && let Some(fx) = obj(&p, "fx")
    {
        camera.clone().set_position(crate::gs_fx::shake_offset(&fx));
    }
}

fn spectator(
    client: &mut Obj,
    game: &Obj,
    player: &Obj,
    mut camera: Gd<Camera3D>,
    roam: &Cell<Transform3D>,
    delta: f64,
) {
    let Some(host) = obj(game, "spectate") else {
        return;
    };
    let (mode, _) = watched(game, player);
    if mode == 0 {
        return;
    }
    if mode == 6 {
        let seeded = flag(client, "_roam_seeded");
        let previous = if seeded {
            roam.get()
        } else {
            camera.get_global_transform()
        };
        let mut angles = previous.basis.orthonormalized().get_euler();
        if seeded {
            let turn = client.get("_roam_look").to::<Vector2>();
            angles.y += turn.x;
            angles.x += turn.y;
        }
        client.set("_roam_seeded", &true.to_variant());
        client.set("_roam_look", &Vector2::ZERO.to_variant());
        angles.x = angles.x.clamp(-89_f32.to_radians(), 89_f32.to_radians());
        angles.z = 0.0;
        let basis = Basis::from_euler(EulerOrder::YXZ, angles);
        let mut at = previous.origin;
        if !overlay(client)
            && !obj(client, "presentation").is_some_and(|p| crate::input_gates::busy(&p))
            && let Some(rules) = obj(&host, "manager").and_then(|m| obj(&m, "rules"))
        {
            let input = Input::singleton();
            let mut wish = basis.col_a() * input.get_axis("gs_fps_left", "gs_fps_right")
                + Vector3::UP * input.get_axis("gs_fps_crouch", "gs_fps_jump")
                - basis.col_c() * input.get_axis("gs_fps_back", "gs_fps_forward");
            if wish.length_squared() > 1.0 {
                wish = wish.normalized();
            }
            let scale = if input.is_physical_key_pressed(Key::SHIFT) {
                num(&rules, "roam_fast_scale")
            } else if input.is_physical_key_pressed(Key::ALT) {
                num(&rules, "roam_slow_scale")
            } else {
                1.0
            };
            at += wish * (num(&rules, "roam_speed") * scale * delta) as f32;
        }
        roam.set(Transform3D::new(basis, at));
        camera.set_global_transform(roam.get());
        return;
    }
    client.set("_roam_seeded", &false.to_variant());
    if let Some(mut manager) = obj(&host, "manager").filter(|m| m.get("camera_world").is_nil()) {
        manager.set("camera_world", &camera.get_world_3d().to_variant());
        manager.set("camera_mask", &1_i64.to_variant());
    }
    let pose = crate::spectate_camera::host::camera(&host, player.get("player_id").stringify());
    if pose != Transform3D::IDENTITY {
        camera.set_global_transform(pose);
    }
}
