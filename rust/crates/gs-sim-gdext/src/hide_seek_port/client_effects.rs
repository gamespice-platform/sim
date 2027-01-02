//! The live listener, the flashlight crowd, the effects and the hide countdown of a Hide and Seek
//! client, every frame. A client script that declares one of the hooks again is called instead.

use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

type Obj = Gd<Object>;

static CLIENT: Stock = Stock::new(
    "hs_client.gd",
    &["_present_effects", "_present_flashlights", "_present_hide"],
);
static GAME: Stock = Stock::new("hs_game.gd", &["seconds_left", "hide_limit", "round_limit"]);
static FX: Stock = Stock::new("gs_fx_manager.gd", &["advance"]);

/// `HsGame.Phase.HIDE`.
const HIDE: i64 = 1;
/// `HsGame.Phase.SEEK`.
const SEEK: i64 = 2;
/// The last seconds of the hide that beep.
const BEEPS: std::ops::RangeInclusive<i64> = 1..=5;

/// The flashlight crowd, the light this eye carries and everybody's beam.
fn lights(host: &mut Obj, game: &Obj, camera: &Gd<Node3D>) {
    if CLIENT.own(host) & 2 != 0 {
        host.call("_present_flashlights", &[]);
        return;
    }
    if obj(host, "flash").is_none() || obj(host, "flash_crowd").is_none() {
        host.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd)) = (obj(host, "flash"), obj(host, "flash_crowd")) else {
        return;
    };
    #[cfg(feature = "present")]
    {
        let player = obj(host, "player");
        let own_eye = !host.get("third_person").booleanize()
            && !crate::gs_net::spectate::client::current(host, false);
        let players = game.get("players");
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
                camera.clone(),
                own_eye,
                map,
                since,
            );
        }
        if let Ok(beams) = host
            .get("_beams")
            .try_to::<Gd<crate::player_beams::GSSimPlayerBeams>>()
        {
            // HsPlayer.EYE_HEIGHT and BODY_CROUCH less the eye's 0.15.
            beams.bind().place(
                players.to(),
                player.filter(|_| own_eye),
                true,
                Vector2::new(1.6, 0.8),
                0.0,
                crowd,
            );
        }
    }
    #[cfg(not(feature = "present"))]
    let _ = (game, camera, flash, crowd);
}

/// One frame of everything heard, lit and left in the air.
pub(super) fn present(host: &mut Obj, delta: f64) {
    if CLIENT.own(host) & 1 != 0 {
        host.call("_present_effects", &[delta.to_variant()]);
        return;
    }
    let Some(game) = obj(host, "game") else {
        return;
    };
    let Some(camera) = obj(host, "camera").and_then(|c| c.try_cast::<Node3D>().ok()) else {
        return;
    };
    lights(host, &game, &camera);
    let at = camera.get_global_position();
    if let Some(audio) = obj(host, "audio") {
        crate::audio_ear::listen(&audio, at);
        let slides = obj(host, "platform").and_then(|p| obj(&p, "slide_sounds"));
        if let (Some(slides), Some(mut steps)) = (slides, obj(&audio, "steps")) {
            steps.set("surf_rules", &slides.get("surf_rules"));
        }
        let bodies = game.get("players").to::<AnyDictionary>().values_array();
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

fn hide_limit(game: &mut Obj) -> f64 {
    #[cfg(feature = "survivors")]
    if GAME.own(game) & 2 == 0 {
        return crate::round_clock::limit(game, "map_doc", "hide_seconds", "hs_hide_seconds");
    }
    game.call("hide_limit", &[]).to()
}

fn round_limit(game: &mut Obj) -> f64 {
    #[cfg(feature = "survivors")]
    if GAME.own(game) & 4 == 0 {
        let tuning = game.get("MAP_TUNING").to::<VarDictionary>();
        return crate::round_clock::hide_seek_limit(game, &tuning);
    }
    game.call("round_limit", &[]).to()
}

/// `HsGame.seconds_left`: what is left of the hide or of the seek, 0 in any other phase.
pub(super) fn seconds_left(game: &mut Obj) -> f64 {
    if GAME.own(game) & 1 != 0 {
        return game
            .call("seconds_left", &[])
            .try_to_relaxed()
            .unwrap_or(0.0);
    }
    match game.get("phase").try_to::<i64>() {
        Ok(HIDE) => (hide_limit(game) - num(game, "phase_elapsed")).max(0.0),
        Ok(SEEK) => (round_limit(game) - num(game, "seek_elapsed")).max(0.0),
        _ => 0.0,
    }
}

/// The beeps of the last five seconds of the hide, one a second.
pub(super) fn countdown(host: &mut Obj) {
    if CLIENT.own(host) & 4 != 0 {
        host.call("_present_hide", &[]);
        return;
    }
    let hiding =
        obj(host, "game").filter(|g| g.get("phase").try_to::<i64>().is_ok_and(|v| v == HIDE));
    let Some(mut game) = hiding else {
        host.set("_beeped", &(-1_i64).to_variant());
        return;
    };
    let second = seconds_left(&mut game).ceil() as i64;
    if !BEEPS.contains(&second)
        || host
            .get("_beeped")
            .try_to::<i64>()
            .is_ok_and(|v| v == second)
    {
        return;
    }
    host.set("_beeped", &second.to_variant());
    let Some(mut audio) = obj(host, "audio") else {
        return;
    };
    #[cfg(feature = "audio")]
    if let Some(desk) = obj(&audio, "manager")
        .and_then(|m| m.try_cast::<Node>().ok())
        .and_then(|m| crate::shot_player::desk_of(&m))
    {
        desk.bind()
            .start(StringName::from("countdown"), Vector3::ZERO, false, 1., 1.);
        return;
    }
    audio.call("on_countdown", &[]);
}
