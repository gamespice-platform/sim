//! Live listener, flashlight crowd, effects and the hide countdown.
use super::{GSSimPhClient, Obj, flag, num, obj, spectating, whole};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Node3D, Script};
use godot::prelude::*;
static CLIENT: Stock = Stock::new(
    "ph_client.gd",
    &["_present_effects", "_present_flashlights", "_present_hide"],
);
static GAME: Stock = Stock::new("ph_game.gd", &["map_id_str", "seconds_left", "hide_limit"]);

fn lights(host: &mut Obj, game: &Obj, camera: &Gd<Node3D>) {
    if CLIENT.own(host) & 2 != 0 {
        host.call("_present_flashlights", &[]);
        return;
    }
    if obj(host, "flash").is_none_or(|n| !n.is_instance_valid())
        || obj(host, "flash_crowd").is_none()
    {
        host.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd), Some(player)) = (
        obj(host, "flash"),
        obj(host, "flash_crowd"),
        obj(host, "player"),
    ) else {
        return;
    };
    let own_eye = !flag(host, "third_person") && !spectating(host);
    let players = game.get("players");
    #[cfg(feature = "present")]
    if let Ok(mut light) = host
        .get("_eye_light")
        .try_to::<Gd<crate::eye_light::GSSimEyeLight>>()
    {
        let map = if GAME.own(game) & 1 != 0 {
            game.clone().call("map_id_str", &[]).to()
        } else {
            game.get("map_doc")
                .to::<VarDictionary>()
                .get("id")
                .map_or_else(GString::new, |v| v.stringify())
        };
        light.bind_mut().step(
            flash,
            crowd.clone(),
            player.clone(),
            players.to(),
            camera.clone(),
            own_eye,
            map,
            whole(host, "_flash_msec"),
        );
    }
    if let Some(mut frame) = obj(host, "PhRoundFrame").and_then(|script| {
        script
            .get("native")
            .try_to::<Gd<crate::rounds::GSSimRoundFrame>>()
            .ok()
    }) {
        frame
            .bind_mut()
            .lights(players.to(), Some(player), own_eye, true, crowd);
    }
}
pub(super) fn present(host: &mut Obj, delta: f64) {
    if CLIENT.own(host) & 1 != 0 {
        host.call("_present_effects", &vslice![delta]);
        return;
    }
    let (Some(game), Some(camera)) = (
        obj(host, "game"),
        obj(host, "camera").and_then(|v| v.try_cast::<Node3D>().ok()),
    ) else {
        return;
    };
    lights(host, &game, &camera);
    let at = camera.get_global_position();
    if let Some(audio) = obj(host, "audio") {
        crate::audio_ear::listen(&audio, at);
        let bodies = game
            .get("players")
            .to::<AnyDictionary>()
            .values_array()
            .upcast_any_array();
        crate::audio_ear::walkers(&audio, &bodies, crate::any_dict::no_dict);
    }
    if let Some(mut fx) = obj(&game, "effects") {
        fx.set("viewer_position", &at.to_variant());
        static FX: Stock = Stock::new("gs_fx_manager.gd", &["advance"]);
        if FX.extends(&fx) && FX.own(&fx) == 0 {
            crate::gs_fx::manager_frame(&fx, delta);
        } else {
            fx.call("advance", &vslice![delta]);
        }
    }
}
pub(super) fn countdown(host: &mut Obj) {
    if CLIENT.own(host) & 4 != 0 {
        host.call("_present_hide", &[]);
        return;
    }
    let Some(mut game) = obj(host, "game").filter(|game| whole(game, "phase") == 1) else {
        host.set("_beeped", &(-1i64).to_variant());
        return;
    };
    let seconds = if GAME.own(&game) & 6 != 0 {
        game.call("seconds_left", &[]).to::<f64>()
    } else {
        let limit = obj(&game, "config").map_or(0., |cfg| num(&cfg, "hide_seconds"));
        let asked = if game
            .get("start_changes")
            .to::<VarDictionary>()
            .contains_key("ph_hide_seconds")
        {
            0.
        } else {
            game.get("map_doc")
                .to::<VarDictionary>()
                .get("hide_seconds")
                .map_or(0., |v| crate::game_frame::float(&v))
        };
        ((if asked > 0. { asked.min(limit) } else { limit }) - num(&game, "phase_elapsed")).max(0.)
    };
    let second = seconds.ceil() as i64;
    if second == whole(host, "_beeped") || !(1..=5).contains(&second) {
        return;
    }
    host.set("_beeped", &second.to_variant());
    let Some(mut audio) = obj(host, "audio") else {
        return;
    };
    #[cfg(feature = "audio")]
    if let Some(desk) = obj(&audio, "manager")
        .and_then(|v| v.try_cast::<Node>().ok())
        .and_then(|node| crate::shot_player::desk_of(&node))
    {
        desk.bind()
            .start(StringName::from("countdown"), Vector3::ZERO, false, 1., 1.);
        return;
    }
    audio.call("on_countdown", &[]);
}
fn held(player: &Gd<Node3D>) -> StringName {
    let rig = obj(player.upcast_ref(), "weapons")
        .or_else(|| player.get_node_or_null("Weapons").map(|n| n.upcast()));
    if let Some(arsenal) = rig.and_then(|rig| obj(&rig, "arsenal")) {
        return crate::held_slot::current_def(&arsenal)
            .try_to::<Obj>()
            .ok()
            .map_or_else(StringName::new, |def| def.get("id").to());
    }
    if !flag(player.upcast_ref(), "mirrored") {
        return StringName::new();
    }
    let slot = whole(player.upcast_ref(), "mirror_slot");
    if slot <= 0 {
        return StringName::new();
    }
    let Some(class) = player.get_script() else {
        return StringName::new();
    };
    let slots = class.get("_slots").to::<VarDictionary>();
    let dealt = player.get("dealt").to::<Array<StringName>>();
    if slots.is_empty() {
        return player.clone().call("held_id", &[]).to();
    }
    dealt
        .iter_shared()
        .find(|id| slots.get(id).is_some_and(|v| v.to::<i64>() == slot))
        .unwrap_or_default()
}
#[godot_api(secondary)]
impl GSSimPhClient {
    #[func]
    fn gear_for(&self, player: Gd<Node3D>) -> StringName {
        static PLAYER: Stock = Stock::new("ph_player.gd", &["held_id", "is_disguised"]);
        if !PLAYER.extends(&player) {
            return StringName::new();
        }
        if crate::prophunt::world::requests::disguised(player.upcast_ref()) {
            return StringName::from("none");
        }
        let id = if PLAYER.own(&player) & 1 != 0 {
            player.clone().call("held_id", &[]).to()
        } else {
            held(&player)
        };
        let text = id.to_string().to_lowercase();
        let Ok(class) = try_load::<Script>("res://addons/gs_audio/core/gs_audio_stock.gd") else {
            return StringName::new();
        };
        let Some(table) = class.get_script_constant_map().get("_WEAPON_GEAR") else {
            return StringName::new();
        };
        for (kind, words) in table.to::<VarDictionary>().iter_shared() {
            let names = words.stringify().to_string();
            if text
                .split('_')
                .any(|word| names.split_whitespace().any(|name| name == word))
            {
                return kind.to();
            }
        }
        StringName::new()
    }
}
