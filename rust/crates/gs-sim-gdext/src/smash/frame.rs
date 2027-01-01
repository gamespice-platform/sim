//! Camera, interpolation, lights, killcam and audio all use the pose from this frame.
use super::game::{Obj, flag, int, players, sim};
use super::{
    camera,
    input::{CLIENT, covered},
};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::rounds::GSSimRoundFrame;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Camera3D, Time};
use godot::prelude::*;

fn touch(client: &mut Obj) {
    let Some(mut touch) = obj(client, "_touch") else {
        return;
    };
    if CLIENT.own(client) & (1 << 17) != 0 {
        client.call("_sync_touch", &[]);
        return;
    }
    let Some(mut controls) = obj(&touch, "controls") else {
        return;
    };
    let sampler = if flag(client, "_offline")
        && let Some(player) = obj(client, "player")
    {
        obj(&player, "sampler")
    } else {
        obj(client, "_sampler")
    };
    let covered = covered(client);
    let busy = covered
        || obj(client, "platform").is_some_and(|mut platform| {
            static PLATFORM: Stock = Stock::new("gs_game_client.gd", &["is_input_blocked"]);
            if PLATFORM.own(&platform) != 0 || !PLATFORM.extends(&platform) {
                return platform.call("is_input_blocked", &[]).booleanize();
            }
            crate::game_frame::GSSimGameFrame::blocks(&mut platform)
        });
    let live = !covered && camera::mode(client) == 0;
    if sampler.is_some() && sampler.to_variant() != controls.get("sampler")
        || client.get("_touch_live") != live.to_variant()
    {
        touch.call("sync", vslice![sampler, busy, live]);
        client.set("_touch_live", &live.to_variant());
    } else if flag(&controls, "paused") != busy {
        controls.set("paused", &busy.to_variant());
    }
}

/// `frame` records one drawn frame, `_apply` puts one replayed frame on screen; both are only an override's now.
static KILLCAM: Stock = Stock::new("sc_killcam.gd", &["frame", "_apply"]);
static FRAMING: Stock = Stock::new("gs_killcam_framing.gd", &["place"]);

/// Everybody the replay may move, and where its camera sits: the client's own, or what the killcam was given.
fn replayed(host: &Obj) -> Option<(AnyArray, i64)> {
    if let Some(client) = obj(host, "_client") {
        let everybody = obj(&client, "game")?
            .get("players")
            .try_to::<godot::builtin::AnyDictionary>()
            .ok()?;
        return Some((
            everybody.values_array(),
            int(&client, "_killcam_camera"),
        ));
    }
    let players = host.get("players_fn").try_to::<Callable>().ok()?;
    if !players.is_valid() {
        return None;
    }
    let mode = host
        .get("camera_mode_fn")
        .try_to::<Callable>()
        .ok()
        .and_then(|mode| mode.call(&[]).try_to_relaxed::<i64>().ok())
        .unwrap_or_default();
    Some((players.call(&[]).try_to::<AnyArray>().ok()?, mode))
}

#[godot_api(secondary)]
impl GSSimRoundFrame {
    /// One replayed frame of the round's killcam, from `frame_drawn`: every body goes where [param sample] has it and
    /// the camera of [param host] (`sc_killcam.gd`) goes to the subject's eye or behind it.
    #[func(gd_self)]
    fn smash_replay(mut this: Gd<Self>, sample: VarDictionary, mut host: Obj) {
        crate::calls::hit("GSSimRoundFrame.smash_replay");
        if KILLCAM.own(&host) & 2 != 0 {
            host.call("_apply", vslice![sample]);
            return;
        }
        let Some((bodies, mode)) = replayed(&host) else {
            return;
        };
        let (Some(cam), Ok(mut camera)) = (
            obj(&host, "killcam"),
            host.get("camera").try_to::<Gd<Camera3D>>(),
        ) else {
            return;
        };
        let data = cam
            .get("_kill")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|kill| kill.get("data"))
            .and_then(|data| data.try_to::<VarDictionary>().ok())
            .unwrap_or_default();
        let named = |key: &str| {
            data.get(key)
                .map(|value| value.stringify())
                .unwrap_or_default()
        };
        let row = |key: &str| {
            sample
                .get(key)
                .and_then(|row| row.try_to::<VarDictionary>().ok())
                .unwrap_or_default()
        };
        let alpha = sample
            .get("alpha")
            .and_then(|alpha| alpha.try_to_relaxed::<f64>().ok())
            .unwrap_or_default();
        if !camera.is_current() {
            camera.make_current();
        }
        let delta = host.clone().cast::<Node>().get_process_delta_time();
        let put = this.bind_mut().replay(
            bodies,
            row("a"),
            row("b"),
            alpha,
            named("subject"),
            named("victim"),
            mode == 1,
            host.get("_touched").to(),
            host.get("colour_fn").to(),
            delta,
            obj(&host, "_figures"),
        );
        if !put.at(0).booleanize() {
            return;
        }
        let eye = put.at(1).to::<Transform3D>();
        let fov = num(&host, "_base_fov");
        let framing = obj(&host, "_framing").filter(|_| mode == 1);
        let pose = framing.and_then(|mut framing| {
            if FRAMING.own(&framing) != 0 || !FRAMING.extends(&framing) {
                return framing
                    .call("place", vslice![mode, eye, fov, put.at(2), delta])
                    .try_to::<VarDictionary>()
                    .ok();
            }
            let stage = host
                .get("_stage")
                .try_to::<Gd<crate::killcam_stage::GSSimKillcamStage>>()
                .ok()?;
            Some(stage.bind().behind(framing, eye, fov, put.at(2), delta))
        });
        let (at, fov) = pose.map_or((eye, fov), |pose| {
            (
                pose.get("transform")
                    .and_then(|at| at.try_to().ok())
                    .unwrap_or(eye),
                pose.get("fov")
                    .and_then(|fov| fov.try_to_relaxed().ok())
                    .unwrap_or(fov),
            )
        });
        camera.set_global_transform(at);
        camera.set_fov(fov as f32);
    }
}

fn record(client: &Obj, frame: &Gd<GSSimRoundFrame>, networked: bool, bodies: &AnyArray) {
    let Some(mut killcam) = obj(client, "killcam") else {
        return;
    };
    if KILLCAM.own(&killcam) & 1 != 0 || !KILLCAM.extends(&killcam) {
        killcam.call("frame", &[]);
        return;
    }
    if obj(&killcam, "killcam").is_some_and(|cam| !matches!(int(&cam, "state"), 0 | 1)) {
        return;
    }
    let Some(mut buffer) = obj(&killcam, "buffer") else {
        return;
    };
    let now = Time::singleton().get_ticks_usec() as f64 / 1_000_000.0;
    let row = frame
        .bind()
        .shot(bodies.clone(), networked, obj(client, "player"));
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
    if CLIENT.own(client) & (1 << 15) != 0 {
        client.call("_present_flashlights", &[]);
        return;
    }
    if obj(client, "flash").is_none() || obj(client, "flash_crowd").is_none() {
        client.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd)) = (obj(client, "flash"), obj(client, "flash_crowd")) else {
        return;
    };
    let own = if CLIENT.own(client) & (1 << 16) != 0 {
        client.call("_eye_is_ours", &[]).booleanize()
    } else {
        mode == 0 && !flag(client, "third_person")
    };
    let map = obj(game, "layout")
        .map(|layout| layout.get("id").stringify())
        .unwrap_or_default();
    let allowed = client
        .get("_eye_light")
        .try_to::<Gd<crate::eye_light::GSSimEyeLight>>()
        .is_ok_and(|mut eye| {
            eye.bind_mut().step(
                flash,
                crowd.clone(),
                player.clone(),
                players(game),
                camera.clone().upcast(),
                own,
                map,
                int(client, "_flash_msec"),
            )
        });
    if let Ok(mut frame) = client.get("_round_frame").try_to::<Gd<GSSimRoundFrame>>() {
        frame.bind_mut().lights(
            game.get("players").to(),
            Some(player.clone()),
            own,
            allowed,
            crowd,
        );
    }
}

fn audio(game: &Obj, mut audio: Obj, at: Vector3) {
    static AUDIO: Stock = Stock::new(
        "sc_audio.gd",
        &["listen_from", "keep_walkers", "present", "_at"],
    );
    let own = AUDIO.own(&audio);
    if own & 1 != 0 {
        audio.call("listen_from", vslice![at]);
    } else {
        crate::audio_ear::listen(&audio, at)
    }
    let collapse = obj(game, "config").map_or(0., |c| num(&c, "platform_collapse_lean"));
    if let Some(platforms) = obj(game, "platforms")
        && let Some(native) = sim(game)
        && collapse > 0.0
    {
        if own & 4 != 0 {
            audio.call("present", vslice![platforms, collapse]);
        } else {
            let decks = platforms.get("decks").to::<AnyArray>();
            let sounding = native.bind().creaks(
                decks.clone(),
                audio.get("_creaking").to(),
                collapse,
                0.7,
                0.5,
            );
            let id = StringName::from("platform_creak");
            for index in sounding.as_slice() {
                let Some(deck) = decks
                    .get(*index as usize)
                    .and_then(|v| v.try_to::<Obj>().ok())
                else {
                    continue;
                };
                let point = deck.get("centre").to::<Vector3>();
                #[cfg(feature = "audio")]
                if own & 8 == 0
                    && let Some(manager) = obj(&audio, "manager")
                    && let Ok(desk) = manager
                        .get("play_at_desk")
                        .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
                {
                    desk.bind().play_at(&id, point, 1., 1.);
                    continue;
                }
                audio.call("_at", vslice![id, point]);
            }
        }
    }
    let bodies = game
        .get("players")
        .to::<VarDictionary>()
        .values_array()
        .upcast_any_array();
    if own & 2 != 0 {
        audio.call("keep_walkers", vslice![bodies]);
    } else {
        crate::audio_ear::walkers(&audio, &bodies, crate::any_dict::no_dict)
    }
}

pub(super) fn frame(client: &mut Obj, delta: f64) {
    touch(client);
    let mut net = obj(client, "net").filter(crate::net_frame::running);
    if let Some(net) = net.as_mut() {
        crate::net_frame::interpolate_frame(net);
    }
    let mode = camera::mode(client);
    let player = obj(client, "player");
    if let Some(mut controller) = player.as_ref().and_then(|p| obj(p, "controller")) {
        controller.set(
            "render_clock",
            &net.as_ref().and_then(|n| obj(n, "clock")).to_variant(),
        );
    }
    let Some(game) = obj(client, "game") else {
        return;
    };
    if let Ok(mut frame) = client.get("_round_frame").try_to::<Gd<GSSimRoundFrame>>() {
        let bodies = game
            .get("players")
            .to::<VarDictionary>()
            .values_array()
            .upcast_any_array();
        frame.bind_mut().frame(
            bodies.clone(),
            game.get("sides").to(),
            player.clone(),
            camera::watched(client, mode),
            net.is_some(),
            !flag(client, "third_person"),
            delta,
            0.,
            obj(client, "_frame_figures"),
        );
        record(client, &frame, net.is_some(), &bodies);
    }
    let (Some(player), Ok(camera)) = (player, client.get("camera").try_to::<Gd<Camera3D>>()) else {
        return;
    };
    camera::draw(client, &player, camera.clone(), mode, delta);
    if CLIENT.own(client) & (1 << 14) != 0 {
        client.call("_present_effects", vslice![delta]);
        return;
    }
    lights(client, &game, &player, &camera, mode);
    let at = camera.get_global_position();
    if let Some(audio_node) = obj(client, "audio") {
        audio(&game, audio_node, at);
    }
    if let Some(mut fx) = obj(&game, "effects") {
        fx.set("viewer_position", &at.to_variant());
        crate::gs_fx::manager_frame(&fx, delta);
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn frame_client(mut client: Obj, delta: f64) {
        frame(&mut client, delta)
    }
}
