//! Frame order for the bowl. The camera follows the pose that was drawn,
//! and the listener and flashlight follow the camera.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    blast,
    draw::GSSimBusesDraw,
    hud, net,
    world::{Obj, flag, int},
};
use crate::game_frame::{num, obj};
use crate::gs_client::GSSimClientFrame;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, INode, Input, InputMap, Node, Node3D, RigidBody3D, Time};
use godot::prelude::*;

static CLIENT: Stock = Stock::new(
    "bfh_client.gd",
    &[
        "_physics_process",
        "_process",
        "_present_viewmodel",
        "_sync_touch",
        "_present_flashlights",
        "_eye_is_ours",
        "_drive_free_camera",
        "_place_third_person",
        "present_frame",
        "present_spectator_camera",
    ],
);

fn touch(client: &mut Obj, mode: i64) {
    let Some(mut touch) = obj(client, "_touch") else {
        return;
    };
    if CLIENT.own(client) & 8 != 0 {
        client.call("_sync_touch", &[]);
        return;
    }
    let Some(mut controls) = obj(&touch, "controls") else {
        return;
    };
    let sampler = if flag(client, "_offline") {
        obj(client, "player").and_then(|p| obj(&p, "sampler"))
    } else {
        None
    }
    .or_else(|| obj(client, "_sampler"));
    if sampler.to_variant() != controls.get("sampler") {
        touch.call("bind_sampler", vslice![sampler]);
    }
    let blocked = mode != 0
        || net::covered(client)
        || obj(client, "platform")
            .is_some_and(|mut platform| crate::game_frame::GSSimGameFrame::blocks(&mut platform));
    if flag(&controls, "paused") != blocked {
        controls.set("paused", &blocked.to_variant());
    }
}

fn record(client: &Obj, game: &Obj) {
    let Some(mut killcam) = obj(client, "killcam") else {
        return;
    };
    static HOST: Stock = Stock::new("bfh_killcam.gd", &["frame"]);
    if HOST.own(&killcam) != 0 {
        killcam.call("frame", &[]);
        return;
    }
    if !HOST.extends(&killcam) {
        return;
    }
    if obj(&killcam, "killcam").is_some_and(|cam| !matches!(int(&cam, "state"), 0 | 1)) {
        return;
    }
    let Some(mut buffer) = obj(&killcam, "buffer") else {
        return;
    };
    let Ok(mut replay) = killcam
        .get("_replay")
        .try_to::<Gd<crate::player_present::replay::GSSimRoundReplay>>()
    else {
        return;
    };
    let now = Time::singleton().get_ticks_usec() as f64 / 1_000_000.0;
    let row = replay
        .bind_mut()
        .record(game.get("players").to(), None, false, 1);
    static BUFFER: Stock = Stock::new("gs_killcam_buffer.gd", &["push_frame"]);
    if !BUFFER.extends(&buffer) || BUFFER.own(&buffer) != 0 {
        buffer.call("push_frame", vslice![now, row]);
    } else if let Ok(mut ring) = buffer
        .get("_ring")
        .try_to::<Gd<crate::killcam_stage::GSSimKillcamRing>>()
    {
        ring.bind_mut().push(now, row);
    }
}

fn lights(client: &mut Obj, game: &Obj, player: &Obj, camera: &Gd<Camera3D>, mode: i64) {
    let own = CLIENT.own(client);
    if own & 16 != 0 {
        client.call("_present_flashlights", &[]);
        return;
    }
    if obj(client, "flash").is_none() || obj(client, "flash_crowd").is_none() {
        client.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd)) = (obj(client, "flash"), obj(client, "flash_crowd")) else {
        return;
    };
    let eye = if own & 32 != 0 {
        client.call("_eye_is_ours", &[]).booleanize()
    } else {
        mode == 0 && !flag(client, "third_person")
    };
    let players = game.get("players").to::<AnyDictionary>();
    let allowed = client
        .get("_eye_light")
        .try_to::<Gd<crate::eye_light::GSSimEyeLight>>()
        .is_ok_and(|mut native| {
            native.bind_mut().step(
                flash,
                crowd.clone(),
                player.clone(),
                players.clone(),
                camera.clone().upcast(),
                eye,
                game.get("bowl_id").stringify(),
                int(client, "_flash_msec"),
            )
        });
    if let Ok(beams) = client
        .get("_beams")
        .try_to::<Gd<crate::player_beams::GSSimPlayerBeams>>()
    {
        beams.bind().place(
            players,
            eye.then(|| player.clone()),
            allowed,
            Vector2::ONE * 1.6,
            2.6,
            crowd,
        );
    }
}

fn model(client: &mut Obj, player: &Obj, mode: i64) {
    let Some(mut model) = obj(client, "viewmodel") else {
        return;
    };
    if CLIENT.own(client) & 4 != 0 {
        client.call("_present_viewmodel", &[]);
        return;
    }
    let hammer = player.get("hammer");
    if model.get("hammer") != hammer {
        model.call("bind", std::slice::from_ref(&hammer));
    }
    let show = !hammer.is_nil()
        && !flag(player, "riding")
        && mode == 0
        && !flag(client, "third_person")
        && obj(player, "health").is_none_or(|h| flag(&h, "alive"));
    if flag(&model, "visible") != show {
        model.set("visible", &show.to_variant());
    }
}

fn audio(client: &Obj, game: &Obj, at: Vector3, delta: f64) {
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    static AUDIO: Stock = Stock::new("bfh_audio.gd", &["present"]);
    if AUDIO.own(&audio) != 0 {
        audio.call("present", vslice![delta, at]);
        return;
    }
    hear(&audio, game, at, delta);
}

/// Where the listener is, every driven bus's engine and the runners' steps.
fn hear(audio: &Obj, game: &Obj, at: Vector3, delta: f64) {
    let Some(mut manager) = obj(audio, "audio") else {
        return;
    };
    if audio.get("_world").is_nil() {
        return;
    }
    manager.set("listener_position", &at.to_variant());
    if let Ok(mut engines) = audio
        .get("_engines")
        .try_to::<Gd<crate::engine_notes::GSSimEngineNotes>>()
    {
        engines.bind_mut().step(
            game.get("players").to(),
            delta,
            // Smoothing (a mirrored bus's measured speed is noisy), top speed, idle and top pulses a second.
            Vector4::new(8., 22., 2.2, 11.),
            manager,
            "bus_engine".into(),
        );
    }
    if let Ok(rules) = game
        .get("_side_rules")
        .try_to::<Gd<crate::sides::GSSimSides>>()
    {
        let runners = rules
            .bind()
            .on(game.get("players").to(), game.get("sides").to(), 2);
        crate::audio_ear::walkers(audio, &runners.upcast_any_array(), crate::any_dict::no_dict);
    }
}

fn effects(client: &Obj, camera: Option<&Gd<Camera3D>>, delta: f64) {
    let Some(mut fx) = obj(client, "fx") else {
        return;
    };
    let (at, forward) = camera.map_or((Vector3::ZERO, Vector3::FORWARD), |eye| {
        (eye.get_global_position(), -eye.get_global_basis().col_c())
    });
    static FX: Stock = Stock::new("bfh_fx.gd", &["present"]);
    if FX.own(&fx) != 0 {
        fx.call("present", vslice![delta, at, forward]);
        return;
    }
    watch(&fx, at, forward, delta);
}

/// Where the viewer is, for gs-fx's distance cull, and the clock it retires effects on.
fn watch(fx: &Obj, at: Vector3, forward: Vector3, delta: f64) {
    if let Some(mut manager) = obj(fx, "fx") {
        manager.set("viewer_position", &at.to_variant());
        manager.set("viewer_forward", &forward.to_variant());
        crate::gs_fx::manager_frame(&manager, delta);
    }
}

/// The swinging player's figure plays the blow. The noise carries only where the eye was, so the
/// figure is the first drawn one whose eye is within `near` metres of it. Whether one played.
fn draw_swing(game: &Obj, eye: Vector3, near: f64) -> bool {
    static PLAYER: Stock = Stock::new("bfh_player.gd", &["eye_position"]);
    for (_, mut player) in
        crate::player_present::crowd::everybody(&game.get("players").to::<AnyDictionary>())
    {
        let Ok(mut figure) = player.get("figure").try_to::<Gd<Node3D>>() else {
            continue;
        };
        if !figure.is_visible() {
            continue;
        }
        let at = if PLAYER.own(&player) != 0 {
            player.call("eye_position", &[]).try_to::<Vector3>().ok()
        } else {
            super::hammer::eyes(&player).map(|(origin, _)| origin)
        };
        if at.is_some_and(|at| f64::from(at.distance_to(eye)) <= near) {
            figure.call("swing", &[]);
            return true;
        }
    }
    false
}

fn camera(
    client: &mut Obj,
    frame: &GSSimClientFrame,
    game: &Obj,
    player: &Obj,
    mut camera: Gd<Camera3D>,
    mode: i64,
    delta: f64,
) {
    let own = CLIENT.own(client);
    if mode == 6 {
        if own & 64 != 0 {
            client.call("_drive_free_camera", &[]);
        } else {
            frame.buses_free_camera(client.clone());
        }
        client.set("_spectating", &true.to_variant());
        return;
    }
    if flag(client, "_roam_seeded") {
        client.set("_roam_seeded", &false.to_variant());
    }
    if mode != 0 {
        if own & 512 != 0 {
            client.call("present_spectator_camera", vslice![*game, *player, camera]);
        } else {
            frame.buses_spectator_camera(
                Some(game.clone()),
                Some(player.clone()),
                Some(camera.clone().upcast()),
            );
        }
        client.set("_spectating", &true.to_variant());
        return;
    }
    let riding = flag(player, "riding");
    if flag(client, "_spectating") {
        client.set("_spectating", &false.to_variant());
        camera.set_transform(Transform3D::new(
            Basis::IDENTITY,
            Vector3::UP * if riding { 2.5 } else { 1.6 },
        ));
    }
    let eyes = client
        .get("_eyes")
        .try_to::<Gd<crate::player_present::eye::GSSimEyeRig>>()
        .unwrap_or_else(|_| {
            let fresh = crate::player_present::eye::GSSimEyeRig::new_gd();
            client.set("_eyes", &fresh.to_variant());
            fresh
        });
    eyes.bind()
        .place(player.clone(), camera.upcast(), 1.6, Vector2::ZERO, !riding);
    if own & 128 != 0 {
        client.call("_place_third_person", vslice![delta]);
    } else {
        frame.buses_third_person(
            client.clone(),
            delta,
            Vector3::new(0.45, 0.35, 2.8),
            Vector3::new(0., 0.8, 8.),
            2.6,
        );
    }
}

/// The netcode's interpolation, then every body and beacon. Returns how many bodies are shown.
fn people(
    native: &GSSimBusesDraw,
    net: Option<Obj>,
    game: Option<&Obj>,
    own: Option<&Obj>,
    delta: f64,
    alpha: f64,
    own_seen: bool,
) -> i64 {
    let mut net = net.filter(crate::net_frame::running);
    if let Some(net) = net.as_mut() {
        crate::net_frame::interpolate_at(net, alpha);
    }
    // Your own runner is drawn at the clock's render alpha: the clock stretches and shrinks its ticks while it settles,
    // and drawn at the engine's fraction the eye stood still on one frame and jumped the next.
    if let Some(mut controller) = own.and_then(|p| obj(p, "controller")) {
        controller.set(
            "render_clock",
            &net.as_ref().and_then(|n| obj(n, "clock")).to_variant(),
        );
    }
    game.map_or(0, |game| {
        native.present(
            game.clone(),
            game.get("players").to(),
            own.cloned(),
            own_seen,
            1,
            delta,
        )
    })
}

/// The swing button, from the mouse or the screen. Offline the world is right here; connected the flag rides the next
/// command, the server swings and the hand swings on the press.
pub(crate) fn press_swing(client: &mut Obj, pressed: bool) {
    client.set("_swinging", &pressed.to_variant());
    let Some(player) = obj(client, "player").filter(|_| pressed) else {
        return;
    };
    let riding = flag(&player, "riding");
    if !flag(client, "_offline") {
        if !riding && let Some(mut model) = obj(client, "viewmodel") {
            model.call("swing", &[]);
        }
        return;
    }
    let Some(mut game) = obj(client, "game") else {
        return;
    };
    if riding {
        super::world::horn(&mut game, &player);
        return;
    }
    let Some(mut hammer) = obj(&player, "hammer") else {
        return;
    };
    const EVERYTHING: i64 = 0xFFF_FFFF;
    if !super::hammer::player_swing(&game, &player, &mut hammer, EVERYTHING) {
        let mut asked = player.clone();
        let eye = asked.call("eye_position", &[]);
        let aim = asked.call("aim_direction", &[]);
        hammer.call(
            "swing",
            &[
                game.to_variant(),
                eye,
                aim,
                game.get("props"),
                game.get("prop_damage"),
                game.get("carry"),
                player.get("player_id"),
                EVERYTHING.to_variant(),
            ],
        );
    }
}

fn draw(client: &mut Obj, frame: &GSSimClientFrame, native: &GSSimBusesDraw, delta: f64) {
    let mode = net::mode(client);
    touch(client, mode);
    let Some(game) = obj(client, "game") else {
        return;
    };
    let mut third = flag(client, "third_person");
    if let Some(mut rules) = obj(&game, "view_rules") {
        static VIEW: Stock = Stock::new("gs_player_view_rules.gd", &["resolve"]);
        let resolved = if VIEW.own(&rules) != 0 || !VIEW.extends(&rules) {
            rules.call("resolve", vslice![third]).booleanize()
        } else {
            match int(&rules, "force_view") {
                1 => false,
                2 => true,
                _ => third,
            }
        };
        if resolved != third {
            third = resolved;
            client.set("third_person", &third.to_variant());
        }
    }
    let player = obj(client, "player");
    if CLIENT.own(client) & 256 != 0 {
        let present_frame_now = client.get("net");
        client.call(
            "present_frame",
            vslice![present_frame_now, game, player, delta, -1.0, third],
        );
    } else {
        people(
            native,
            obj(client, "net"),
            Some(&game),
            player.as_ref(),
            delta,
            -1.0,
            third,
        );
    }
    record(client, &game);
    let camera_node = client.get("camera").try_to::<Gd<Camera3D>>().ok();
    effects(client, camera_node.as_ref(), delta);
    let (Some(player), Some(eye)) = (player, camera_node) else {
        return;
    };
    model(client, &player, mode);
    camera(client, frame, &game, &player, eye.clone(), mode, delta);
    audio(client, &game, eye.get_global_position(), delta);
    lights(client, &game, &player, &eye, mode);
}

fn swing(model: &mut Obj, delta: f64) -> bool {
    let age = num(model, "_t");
    if age < 0.0 {
        return false;
    }
    let age = age + delta;
    let k = (age / 0.28).clamp(0., 1.) as f32;
    let rest = Vector3::new(15., -12., 8.);
    let target = Vector3::new(-40., -4., 8.);
    let weight = if k < 0.35 {
        k / 0.35
    } else {
        1.0 - (k - 0.35) / 0.65
    };
    if let Ok(mut pivot) = model.get("_pivot").try_to::<Gd<Node3D>>() {
        pivot.set_rotation_degrees(rest.lerp(target, weight.clamp(0., 1.)));
    }
    model.set("_t", &(if k >= 1.0 { -1.0 } else { age }).to_variant());
    k < 1.0
}

fn chat(chat: &mut Obj) {
    let Some(mut voice) = obj(chat, "voice") else {
        return;
    };
    let action = chat.get("_talk_action").to::<StringName>();
    if !InputMap::singleton().has_action(&action) {
        return;
    }
    let wanted = Input::singleton().is_action_pressed(&action)
        && !obj(chat, "window").is_some_and(|window| flag(&window, "_open"));
    if flag(chat, "_talking") == wanted {
        return;
    }
    chat.set("_talking", &wanted.to_variant());
    voice.call("update_talk", vslice![wanted]);
}

#[derive(Clone)]
enum Work {
    Client(Gd<GSSimClientFrame>),
    Hud,
    Blast,
    Hammer,
    Wheels,
    Chat,
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimBusesTicker {
    base: Base<Node>,
    owner: Option<Obj>,
    work: Option<Work>,
    draw: Option<Gd<GSSimBusesDraw>>,
}

#[godot_api]
impl INode for GSSimBusesTicker {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        if matches!(&self.work, Some(Work::Client(_)))
            && let Some(client) = self.owner.clone().filter(Gd::is_instance_valid)
        {
            crate::game_input::bus(client, event);
        }
    }
    fn physics_process(&mut self, delta: f64) {
        let Some(client) = self.owner.clone().filter(Gd::is_instance_valid) else {
            return;
        };
        if let Some(Work::Client(frame)) = &self.work {
            frame.bind().input_buses(client, delta, 1 << 5);
        }
    }

    fn process(&mut self, delta: f64) {
        let Some(mut owner) = self.owner.clone().filter(Gd::is_instance_valid) else {
            return;
        };
        let Some(native) = self.draw.clone() else {
            return;
        };
        match &self.work {
            Some(Work::Client(frame)) => draw(&mut owner, &frame.bind(), &native.bind(), delta),
            Some(Work::Hud) => hud::frame(&mut owner, delta),
            Some(Work::Blast) => blast::advance(&mut owner, delta),
            Some(Work::Hammer) => {
                if !swing(&mut owner, delta) {
                    self.base_mut().set_process(false);
                }
            }
            Some(Work::Wheels) => {
                if let Ok(bus) = owner.try_cast::<RigidBody3D>() {
                    native.bind().wheels(bus, delta);
                }
            }
            Some(Work::Chat) => chat(&mut owner),
            None => {}
        }
    }
}

fn attach(
    mut owner: Gd<Node>,
    work: Work,
    draw: Gd<GSSimBusesDraw>,
    physics: bool,
    process: bool,
) -> Gd<Node> {
    let mut ticker = GSSimBusesTicker::new_alloc();
    {
        let mut state = ticker.bind_mut();
        state.owner = Some(owner.clone().upcast());
        state.work = Some(work);
        state.draw = Some(draw);
    }
    owner.add_child(&ticker);
    let input = matches!(&ticker.bind().work, Some(Work::Client(_)));
    ticker.set_process_unhandled_input(input);
    ticker.set_physics_process(physics);
    ticker.set_process(process);
    ticker.upcast()
}

#[godot_api(secondary)]
impl GSSimBusesDraw {
    #[func(gd_self)]
    fn attach_client(this: Gd<Self>, client: Gd<Node>, frame: Gd<GSSimClientFrame>) {
        let own = CLIENT.own(&client);
        attach(
            client,
            Work::Client(frame),
            this,
            own & 1 == 0,
            own & 2 == 0,
        );
    }
    /// The hammer in the local runner's hand, for one frame.
    #[func]
    fn present_viewmodel(&self, mut client: Obj) {
        if let Some(player) = obj(&client, "player") {
            let mode = net::mode(&client);
            model(&mut client, &player, mode);
        }
    }
    /// Everything a frame draws that a tick does not (`BfhClientView.present_frame`).
    #[func]
    #[allow(clippy::too_many_arguments)] // the script's own signature
    fn present_frame(
        &self,
        net: Option<Obj>,
        game: Option<Obj>,
        own: Option<Obj>,
        delta: f64,
        alpha: f64,
        own_seen: bool,
    ) -> i64 {
        people(
            self,
            net,
            game.as_ref(),
            own.as_ref(),
            delta,
            alpha,
            own_seen,
        )
    }
    /// Which spectator request an input event is, or -1.
    #[func]
    fn spectator_ask(&self, event: Gd<godot::classes::InputEvent>) -> i64 {
        crate::game_input::ask(&event).unwrap_or(-1)
    }
    /// Everybody but the client's own player, for the camera that fades the bodies it stands in.
    #[func]
    fn other_players(&self, client: Obj) -> VarArray {
        let Some(game) = obj(&client, "game") else {
            return VarArray::new();
        };
        let own = obj(&client, "player");
        crate::player_present::crowd::everybody(&game.get("players").to())
            .into_iter()
            .filter(|(_, p)| Some(p) != own.as_ref())
            .map(|(_, p)| p.to_variant())
            .collect()
    }
    /// Whether the load gate covers the screen: no input, no prediction sampling, no round clock.
    #[func]
    fn covered(&self, mut client: Obj) -> bool {
        net::covered(&mut client)
    }
    /// One frame of what a client hears, for a world with no client over it.
    #[func]
    fn present_audio(&self, audio: Obj, delta: f64, listener: Vector3) {
        if let Some(game) = obj(&audio, "_world") {
            hear(&audio, &game, listener, delta);
        }
    }
    /// One frame of the effects, for a world with no client over it.
    #[func]
    fn present_effects(&self, fx: Obj, delta: f64, eye: Vector3) {
        watch(&fx, eye, Vector3::FORWARD, delta);
    }
    /// Plays the blow on the figure whose eye is within `near` metres of `eye`.
    #[func]
    fn draw_swing(&self, game: Obj, eye: Vector3, near: f64) -> bool {
        draw_swing(&game, eye, near)
    }
    /// The swing button, from the screen's touch overlay.
    #[func]
    fn press_swing(&self, mut client: Obj, pressed: bool) {
        press_swing(&mut client, pressed);
    }
    #[func(gd_self)]
    fn attach_wheels(this: Gd<Self>, bus: Gd<Node>) {
        attach(bus, Work::Wheels, this, false, true);
    }
    #[func(gd_self)]
    fn attach_hud(this: Gd<Self>, hud: Gd<Node>) {
        attach(hud, Work::Hud, this, false, true);
    }
    #[func(gd_self)]
    fn attach_blast(this: Gd<Self>, effect: Gd<Node>) {
        attach(effect, Work::Blast, this, false, true);
    }
    #[func(gd_self)]
    fn attach_hammer(this: Gd<Self>, model: Gd<Node>) -> Gd<Node> {
        attach(model, Work::Hammer, this, false, false)
    }
    #[func(gd_self)]
    fn attach_chat(this: Gd<Self>, chat: Gd<Node>) {
        attach(chat, Work::Chat, this, false, true);
    }
}
