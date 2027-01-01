//! A drawn course, its runners and the eye all use the same fraction through the tick.
use super::map::{child, flag, num, real};
use super::view::GSSimWipeoutView;
use crate::rounds::GSSimRoundFrame;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, Engine};
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "wo_game.gd",
    &[
        "side_colour",
        "team_of",
        "current_tick",
        "seconds_left",
        "countdown_length",
        "is_instant",
    ],
);
static CONFIG: Stock = Stock::new("wo_config.gd", &["teams"]);
static STAGE: Stock = Stock::new("wo_course_pose.gd", &["pose_at_time"]);
static PLATFORM: Stock = Stock::new("gs_game_client.gd", &["is_input_blocked"]);
static CLIENT: Stock = Stock::new(
    "wo_client.gd",
    &[
        "_present_effects",
        "_present_course",
        "_sync_touch",
        "_pose_stage",
    ],
);

fn clock(net: &Option<Obj>) -> Option<Obj> {
    #[cfg(feature = "net_core")]
    if let Some(net) = net.as_ref().filter(|net| crate::net_frame::running(net)) {
        return child(net, "clock");
    }
    None
}

fn pose(client: &mut Obj, game: &Obj, net: &Option<Obj>) {
    if CLIENT.own(client) & 8 != 0 {
        client.call("_pose_stage", &[]);
        return;
    }
    let Some(mut stage) = child(game, "stage") else {
        return;
    };
    if stage.get("doc").to::<VarDictionary>().is_empty() {
        return;
    }
    let mut tick = if GAME.own(game) & 4 != 0 {
        game.clone().call("current_tick", &[]).to::<i64>()
    } else {
        num(game, "_tick")
    };
    let mut alpha = Engine::singleton().get_physics_interpolation_fraction();
    #[cfg(feature = "net_core")]
    if let Some(clock) = clock(net) {
        tick = num(&clock, "tick");
        alpha = crate::net_clock_frame::render_alpha(&clock, -1., -1.);
    }
    let seconds = (tick as f64 + alpha) / num(game, "tick_rate").max(1) as f64;
    client.set("_stage_seconds", &seconds.to_variant());
    if STAGE.own(&stage) != 0 {
        stage.call("pose_at_time", vslice![seconds]);
    } else {
        super::stage::time(&mut stage, seconds);
    }
}

fn touch(client: &mut Obj) {
    if CLIENT.own(client) & 4 != 0 {
        client.call("_sync_touch", &[]);
        return;
    }
    let Some(mut controls) = child(client, "_touch").and_then(|touch| child(&touch, "controls"))
    else {
        return;
    };
    let paused = super::client::covered(client)
        || child(client, "platform").is_some_and(|mut platform| {
            if !PLATFORM.extends(&platform) || PLATFORM.own(&platform) != 0 {
                return platform.call("is_input_blocked", &[]).booleanize();
            }
            child(&platform, "_frame").is_some()
                && crate::game_frame::GSSimGameFrame::blocks(&mut platform)
        });
    controls.set("paused", &paused.to_variant());
    if let Some(mut auto) = child(&controls, "autofire") {
        let continuous = child(client, "weapons")
            .and_then(|rig| super::client::definition(&rig))
            .is_none_or(|def| matches!(num(&def, "fire_mode"), 1 | 4));
        auto.set("automatic", &continuous.to_variant());
    }
}

fn colours(frame: &mut GSSimRoundFrame, game: &mut Obj, players: &VarDictionary) {
    if let Some(mut config) = child(game, "config") {
        let count = num(&config, "team_count");
        let teams = if CONFIG.own(&config) != 0 {
            config.call("teams", &[]).booleanize()
        } else {
            count >= 2
        };
        frame.solo_hues(0.137, 0.55, 0.85, if teams { count } else { 0 });
    }
    let mut colours = VarDictionary::new();
    if GAME.own(game) & 3 != 0 {
        for (key, _) in players.iter_shared() {
            let side = game.call("team_of", std::slice::from_ref(&key));
            let colour = game.call("side_colour", &[side]);
            colours.set(&key, &colour);
        }
    }
    frame.paint(colours);
}

#[godot_api(secondary)]
impl GSSimWipeoutView {
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn present(
        mut net: Option<Obj>,
        mut game: Option<Obj>,
        own: Option<Obj>,
        first_person: bool,
        delta: f64,
        alpha: f64,
        watched: Option<Obj>,
        frame: Option<Gd<GSSimRoundFrame>>,
        figures: Option<Obj>,
    ) -> i64 {
        let render_clock = clock(&net);
        let networked = render_clock.is_some();
        #[cfg(feature = "net_core")]
        if networked && let Some(net) = net.as_mut() {
            crate::net_frame::interpolate_at(net, alpha);
        }
        if let Some(mut controller) = own.as_ref().and_then(|own| child(own, "controller")) {
            controller.set("render_clock", &render_clock.to_variant());
        }
        let (Some(game), Some(mut frame)) = (game.as_mut(), frame) else {
            return 0;
        };
        let players = game.get("players").to::<VarDictionary>();
        let mut frame = frame.bind_mut();
        colours(&mut frame, game, &players);
        frame.frame(
            players.values_array().upcast_any_array(),
            game.get("sides").to(),
            own,
            watched,
            networked,
            first_person,
            delta,
            0.,
            figures,
        )
    }
}

fn countdown(game: &mut Obj) -> i64 {
    let hooks = GAME.own(game);
    if hooks & 8 != 0 {
        return game.call("seconds_left", &[]).to::<f64>().ceil() as i64;
    }
    let length = if hooks & 16 != 0 {
        game.call("countdown_length", &[]).to::<f64>()
    } else if let Some(config) = child(game, "config") {
        let instant = if hooks & 32 != 0 {
            game.call("is_instant", &[]).booleanize()
        } else {
            flag(&config, "instant_death")
                || child(game, "stage").is_some_and(|stage| flag(&stage, "instant"))
        };
        if instant {
            0.
        } else {
            real(&config, "countdown_seconds")
        }
    } else {
        0.
    };
    (length - real(game, "phase_elapsed")).max(0.).ceil() as i64
}

fn effects(client: &mut Obj, game: &mut Obj) {
    if num(game, "phase") == 1 {
        let second = countdown(game);
        if (1..=3).contains(&second) && num(client, "_beeped") != second {
            client.set("_beeped", &second.to_variant());
            if let Some(mut audio) = child(client, "audio") {
                audio.call("on_countdown", &[]);
            }
            if let Some(mut announcer) = child(client, "announcer") {
                announcer.call("on_count", vslice![second]);
            }
            if let Some(mut hud) = child(client, "hud") {
                hud.call("shout", vslice![GString::from(&second.to_string()), 0.9]);
            }
        }
    } else if num(client, "_beeped") != -1 {
        client.set("_beeped", &(-1i64).to_variant());
    }
    let Some(player) = child(client, "player") else {
        return;
    };
    let knocks = num(&player, "knocks");
    let seen = num(client, "_knocks_seen");
    if knocks != seen {
        client.set("_knocks_seen", &knocks.to_variant());
    }
    if knocks <= seen {
        return;
    }
    let at = player.get("global_position");
    if let Some(mut audio) = child(client, "audio") {
        audio.call("on_knock", std::slice::from_ref(&at));
    }
    if let Some(mut announcer) = child(client, "announcer") {
        announcer.call("on_knock", vslice![true]);
    }
    if let Some(mut effects) = child(game, "effects")
        && let Some(camera) = child(client, "camera")
    {
        effects.set("viewer_position", &camera.get("global_position"));
        effects.call("shake_at", vslice![StringName::from("knock"), at, 10.]);
    }
}

#[cfg(feature = "present")]
fn lights(client: &mut Obj, game: &Obj, player: Obj, camera: Gd<Camera3D>, own_eye: bool) {
    if child(client, "flash").is_none() || child(client, "flash_crowd").is_none() {
        client.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd)) = (child(client, "flash"), child(client, "flash_crowd")) else {
        return;
    };
    let players = game.get("players").to::<VarDictionary>();
    let map_id = child(game, "stage")
        .and_then(|stage| stage.get("doc").to::<VarDictionary>().get("id"))
        .map(|id| GString::from(&id.to_string()))
        .unwrap_or_default();
    let allowed = client
        .get("_eye_light")
        .try_to::<Gd<crate::eye_light::GSSimEyeLight>>()
        .is_ok_and(|mut eye| {
            eye.bind_mut().step(
                flash,
                crowd.clone(),
                player.clone(),
                players.clone().upcast_any_dictionary(),
                camera.upcast(),
                own_eye,
                map_id,
                num(client, "_flash_msec"),
            )
        });
    if let Ok(mut lamps) = client.get("_lamps").try_to::<Gd<GSSimRoundFrame>>() {
        lamps
            .bind_mut()
            .lights(players, Some(player), own_eye, allowed, crowd);
    }
}

impl GSSimWipeoutView {
    pub(super) fn draw(&self, client: &mut Obj, delta: f64) {
        let net = child(client, "net");
        let mut game = child(client, "game");
        let player = child(client, "player");
        if let Some(game) = &game {
            pose(client, game, &net);
        }
        touch(client);
        let mode = super::camera::mode(client);
        let first = !flag(client, "third_person");
        let watched = super::camera::watched(client, mode);
        Self::present(
            net,
            game.clone(),
            player.clone(),
            first,
            delta,
            -1.,
            watched,
            client.get("_round_frame").try_to().ok(),
            child(client, "_frame_figures"),
        );
        if CLIENT.own(client) & 2 != 0 {
            client.call("_present_course", vslice![delta]);
        } else {
            let pickups = client.get("_pickup_nodes").to::<AnyDictionary>();
            if !pickups.is_empty() {
                self.spin(pickups, delta)
            }
            if let Some(game) = game.as_mut() {
                effects(client, game)
            }
        }
        if let Some(mut announcer) = child(client, "announcer") {
            if let Some(game) = game.as_mut() {
                super::announcer::tick(&mut announcer, game)
            }
        }
        if let Some(mut killcam) = child(client, "killcam") {
            let mut hidden = VarArray::new();
            hidden.push(&client.get("hud"));
            killcam.set("hide_while_playing", &hidden.to_variant());
            #[cfg(all(feature = "survivors", feature = "killview"))]
            super::replay::capture(&mut killcam);
            #[cfg(not(all(feature = "survivors", feature = "killview")))]
            killcam.call("frame", &[]);
        }
        let (Some(game), Some(player), Ok(camera)) =
            (game, player, client.get("camera").try_to::<Gd<Camera3D>>())
        else {
            return;
        };
        self.camera(client, player.clone(), camera.clone(), mode, delta);
        if CLIENT.own(client) & 1 != 0 {
            client.call("_present_effects", vslice![delta]);
            return;
        }
        #[cfg(feature = "present")]
        lights(client, &game, player, camera.clone(), first && mode == 0);
        let at = camera.get_global_position();
        super::listen::frame(client, &game, &camera, delta);
        if let Some(mut effects) = child(&game, "effects") {
            effects.set("viewer_position", &at.to_variant());
            crate::gs_fx::manager_frame(&effects, delta);
        }
    }
}
