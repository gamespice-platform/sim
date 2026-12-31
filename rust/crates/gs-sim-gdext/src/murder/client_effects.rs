//! The live listener, the flashlight crowd, the effects, the countdown and the killcam of a Murder Mystery
//! client, every frame. A client script that declares one of the hooks again is called instead
//! (`client_frame.rs` asks).

use crate::game_frame::obj;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

type Obj = Gd<Object>;

static FX: Stock = Stock::new("gs_fx_manager.gd", &["advance"]);

/// The last seconds of the grace that beep.
const BEEPS: std::ops::RangeInclusive<i64> = 1..=5;

/// One sound of the game's catalogue: at a place, or flat for the player at the screen.
pub(super) fn sound(audio: &mut Obj, id: &str, at: Option<Vector3>) {
    let id = StringName::from(id);
    #[cfg(feature = "audio")]
    if let Some(desk) = obj(audio, "manager")
        .and_then(|m| m.try_cast::<Node>().ok())
        .and_then(|m| crate::shot_player::desk_of(&m))
    {
        desk.bind()
            .start(id, at.unwrap_or(Vector3::ZERO), at.is_some(), 1., 1.);
        return;
    }
    match at {
        Some(at) => audio.call("play_at_point", &[id.to_variant(), at.to_variant()]),
        None => audio.call("play_flat", &[id.to_variant()]),
    };
}

/// The light on this eye follows the server's state; everybody else's beam, and ours when the camera is not our
/// eye, comes from the crowd.
pub(super) fn lights(host: &mut Obj) {
    if obj(host, "flash").is_none() || obj(host, "flash_crowd").is_none() {
        host.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd), Some(game), Some(camera)) = (
        obj(host, "flash"),
        obj(host, "flash_crowd"),
        obj(host, "game"),
        obj(host, "camera").and_then(|c| c.try_cast::<Node3D>().ok()),
    ) else {
        return;
    };
    let player = obj(host, "player");
    let own_eye = !host.get("third_person").booleanize()
        && !crate::gs_net::spectate::client::current(host, false);
    let players = game.get("players");
    #[cfg(feature = "present")]
    if let (Ok(mut light), Some(player)) = (
        host.get("_eye_light")
            .try_to::<Gd<crate::eye_light::GSSimEyeLight>>(),
        player.clone(),
    ) {
        let map = game
            .get("map_doc")
            .to::<VarDictionary>()
            .get("id")
            .map_or_else(GString::new, |v| v.stringify());
        let since = host.get("_flash_msec").to::<i64>();
        light.bind_mut().step(
            flash,
            crowd.clone(),
            player,
            players.to(),
            camera,
            own_eye,
            map,
            since,
        );
    }
    #[cfg(not(feature = "present"))]
    let _ = (flash, camera);
    if let Some(mut frame) = obj(host, "MmRoundFrame").and_then(|script| {
        script
            .get("native")
            .try_to::<Gd<crate::rounds::GSSimRoundFrame>>()
            .ok()
    }) {
        frame
            .bind_mut()
            .lights(players.to(), player, own_eye, true, crowd);
    }
}

/// One frame of everything heard and left in the air.
pub(super) fn heard(host: &Obj, delta: f64) {
    let Some(game) = obj(host, "game") else {
        return;
    };
    let Some(camera) = obj(host, "camera").and_then(|c| c.try_cast::<Node3D>().ok()) else {
        return;
    };
    let at = camera.get_global_position();
    if let Some(audio) = obj(host, "audio") {
        crate::audio_ear::listen(&audio, at);
        let slides = obj(host, "platform").and_then(|p| obj(&p, "slide_sounds"));
        if let (Some(slides), Some(mut steps)) = (slides, obj(&audio, "steps")) {
            steps.set("surf_rules", &slides.get("surf_rules"));
        }
        let bodies = game
            .get("players")
            .to::<AnyDictionary>()
            .values_array()
            .upcast_any_array();
        crate::audio_ear::walkers(&audio, &bodies, crate::any_dict::no_dict);
    }
    if let Some(mut fx) = obj(&game, "effects") {
        fx.set("viewer_position", &at.to_variant());
        if FX.extends(&fx) && FX.own(&fx) == 0 {
            crate::gs_fx::manager_frame(&fx, delta);
        } else {
            fx.call("advance", &[delta.to_variant()]);
        }
    }
}

/// The beeps of the last five seconds of the grace, one a second.
pub(super) fn countdown(host: &mut Obj) {
    let grace =
        obj(host, "game").filter(|g| g.get("phase").try_to::<i64>().is_ok_and(|p| p == super::clock::GRACE));
    let Some(mut game) = grace else {
        host.set("_beeped", &(-1_i64).to_variant());
        return;
    };
    let second = super::clock::seconds_left(&mut game).ceil() as i64;
    if !BEEPS.contains(&second) || host.get("_beeped").try_to::<i64>().is_ok_and(|b| b == second) {
        return;
    }
    host.set("_beeped", &second.to_variant());
    if let Some(mut audio) = obj(host, "audio") {
        sound(&mut audio, "countdown", None);
    }
}

/// Records the frame, or draws the replay over it.
pub(super) fn killcam(host: &Obj) {
    let Some(mut killcam) = obj(host, "killcam") else {
        return;
    };
    let hidden = varray![&host.get("hud"), &host.get("_view_model")];
    // A new array only when the pieces change.
    if killcam
        .get("hide_while_playing")
        .try_to::<VarArray>()
        .is_ok_and(|now| now != hidden)
    {
        killcam.set("hide_while_playing", &hidden.to_variant());
    }
    if let Some(mut physics) = obj(host, "game").and_then(|game| obj(&game, "physics")) {
        let mut names = Array::<StringName>::new();
        names.push(&StringName::from("world"));
        names.push(&StringName::from("prop"));
        let mask = physics.call("mask_of", &[names.to_variant()]);
        killcam.set("world_mask", &mask);
    }
    #[cfg(feature = "killview")]
    crate::killcam_clock::client::host::frame(&mut killcam);
    #[cfg(not(feature = "killview"))]
    killcam.call("frame", &[]);
}
