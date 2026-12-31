//! Voice of the body a player is wearing, with a flat sound for the local listener.
use super::{float, object, who};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;
static VOICES: Stock = Stock::new("fc_hurt_voices.gd", &["_grunt", "body_of"]);
static AVATAR: Stock = Stock::new("gs_avatar.gd", &["part_in", "colour_of"]);
static RULES: Stock = Stock::new("fc_hurt_rules.gd", &["voice_of"]);

pub(crate) fn part(avatar: &Obj, slot: &str) -> StringName {
    let name = StringName::from(slot);
    if !AVATAR.extends(avatar) || AVATAR.own(avatar) & 1 != 0 {
        return avatar.clone().call("part_in", vslice![name]).to();
    }
    avatar
        .get("parts")
        .to::<VarDictionary>()
        .get(&name)
        .map_or_else(StringName::default, |v| {
            StringName::from(v.stringify().to_string().as_str())
        })
}

pub(crate) fn colour(avatar: &Obj, slot: &str) -> Color {
    if !AVATAR.extends(avatar) || AVATAR.own(avatar) & 2 != 0 {
        return avatar
            .clone()
            .call("colour_of", vslice![StringName::from(slot), 0])
            .to();
    }
    avatar
        .get("colours")
        .to::<VarDictionary>()
        .get(&StringName::from(slot))
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .and_then(|a| a.get(0))
        .and_then(|v| v.try_to::<Color>().ok())
        .unwrap_or(Color::WHITE)
}

pub(crate) fn mix(mut x: u32) -> u32 {
    x = ((x >> 16) ^ x).wrapping_mul(0x45d9f3b);
    x = ((x >> 16) ^ x).wrapping_mul(0x45d9f3b);
    (x >> 16) ^ x
}

fn index(seed: u32, slot: u32, count: usize) -> usize {
    mix(mix(seed) ^ slot.wrapping_mul(0x9e3779b1)) as usize % count
}

fn stock(view: &Obj, id: i64, avatar: &Obj) -> Option<bool> {
    let constants = view
        .get_script()?
        .get_script_constant_map()
        .get("FcAvatars")?
        .try_to::<Gd<godot::classes::Script>>()
        .ok()?
        .get_script_constant_map();
    stock_avatar(&constants, id, avatar)
}

pub(crate) fn stock_avatar(constants: &VarDictionary, id: i64, avatar: &Obj) -> Option<bool> {
    let key = GString::from(&format!("arena-player-{id:08}"));
    let seed = godot::global::hash(&key.to_variant()).unsigned_abs() as u32;
    let parts = |name: &str, slot| {
        let items = constants.get(name)?.try_to::<AnyArray>().ok()?;
        (!items.is_empty()).then(|| items.at(index(seed, slot, items.len())).to::<StringName>())
    };
    let body = parts("BODIES", 1)?;
    let mut head = parts("HEADS", 2)?;
    if head == "fc_head_kenney_n" {
        head = StringName::from("fc_head_kenney_p");
    }
    let palette = constants.get("PALETTE")?.try_to::<AnyArray>().ok()?;
    if palette.is_empty() {
        return None;
    }
    let tint = palette.at(index(seed, 5, palette.len())).to::<Color>();
    Some(
        part(avatar, "body") == body
            && part(avatar, "head") == head
            && part(avatar, "crest").is_empty()
            && colour(avatar, "body") == tint
            && colour(avatar, "head") == tint.lightened(0.3),
    )
}

fn team_body(view: &Obj, game: &mut Obj, player: &Obj, avatar: Option<&Obj>) -> Option<StringName> {
    let script = view
        .get_script()?
        .get_script_constant_map()
        .get("FcTeamBodies")?
        .try_to::<Obj>()
        .ok()?;
    if !script.get("forced").booleanize() {
        return None;
    }
    let id = player.get("player_id").to::<i64>();
    if !script.get("_ffa").booleanize() {
        let side = who::side(game, id);
        let pair = script
            .get("_sides")
            .to::<VarDictionary>()
            .get(side)?
            .try_to::<AnyArray>()
            .ok()?;
        return pair.get(0)?.try_to().ok();
    }
    if let Some(avatar) = avatar {
        let mut seen = script.get("_explicit").to::<VarDictionary>();
        let instance = avatar.instance_id().to_i64();
        let known = seen
            .get(id)
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .filter(|pair| pair.get(0).is_some_and(|v| v.to::<i64>() == instance));
        let explicit = if let Some(pair) = known {
            pair.get(1)?.booleanize()
        } else {
            let explicit = !stock(view, id, avatar)?;
            seen.set(id, &varray![instance, explicit]);
            explicit
        };
        if explicit {
            return None;
        }
    }
    let bodies = script
        .get("_bodies")
        .to::<Array<StringName>>()
        .iter_shared()
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>();
    if bodies.is_empty() {
        return None;
    }
    Some(bodies[id.unsigned_abs() as usize % bodies.len()].clone())
}

pub(super) fn body(view: &Obj, game: &mut Obj, player: &Obj) -> StringName {
    let avatar = object(player, "avatar");
    let id = team_body(view, game, player, avatar.as_ref())
        .filter(|name| !name.is_empty())
        .or_else(|| avatar.as_ref().map(|a| part(a, "body")))
        .unwrap_or_default();
    StringName::from(id.to_string().replace("arena_", "fc_").as_str())
}

/// Where the listener is: the camera the view is drawn from.
fn ear(view: &Obj) -> Vector3 {
    view.clone()
        .try_cast::<godot::classes::Node>()
        .ok()
        .and_then(|node| node.get_viewport())
        .and_then(|port| port.get_camera_3d())
        .map_or(Vector3::ZERO, |camera| camera.get_global_position())
}

pub(super) fn grunt(view: &mut Obj, game: &mut Obj, player: &Obj, amount: f64, own: bool) {
    if !VOICES.extends(view) || VOICES.own(view) & 1 != 0 {
        view.call("_grunt", vslice![*player, amount, false, own]);
        return;
    }
    grunt_stock(view, game, player, amount, own);
}

pub(super) fn grunt_stock(view: &mut Obj, game: &mut Obj, player: &Obj, amount: f64, own: bool) {
    let Some(mut audio) = object(view, "presentation").and_then(|p| object(&p, "audio")) else {
        return;
    };
    let Some(mut rules) = object(game, "hurt_rules") else {
        return;
    };
    let volume = float(&rules.get("volume"));
    if !rules.get("voice").booleanize() || volume <= 0.0 || amount < float(&rules.get("min_damage"))
    {
        return;
    }
    let body = if VOICES.own(view) & 2 != 0 {
        view.call("body_of", vslice![*player]).to::<StringName>()
    } else {
        body(view, game, player)
    };
    let voice = if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
        rules
            .call("voice_of", vslice![body])
            .stringify()
            .to_string()
    } else {
        let name = body.to_string();
        rules
            .get("voice_map")
            .stringify()
            .to_string()
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .find(|(id, voice)| id.trim() == name && !voice.contains('='))
            .map_or_else(
                || rules.get("default_voice").stringify().to_string(),
                |(_, voice)| voice.trim().to_string(),
            )
    };
    if !matches!(voice.as_str(), "man" | "gruff" | "light") {
        return;
    }
    let at = player.get("global_position").to::<Vector3>() + Vector3::UP * 1.5;
    let reach = float(&rules.get("hear_range"));
    if !own
        && reach > 0.0
        && f64::from(at.distance_to(ear(view))) > reach
    {
        return;
    }
    let id = player.get("player_id").to::<i64>();
    let now = Time::singleton().get_ticks_msec() as i64;
    let mut last = view.get("_last_msec").to::<VarDictionary>();
    if now - last.get(id).map_or(-1_000_000, |v| v.to::<i64>())
        < rules.get("cooldown_ms").to::<i64>()
    {
        return;
    }
    last.set(id, now);
    let weight = (amount / 40.0).clamp(0.0, 1.0);
    let volume = (0.55 + 0.45 * weight) * volume;
    let pitch = (1.06 - 0.11 * weight) * float(&rules.get("pitch"));
    let sound =
        StringName::from(format!("hurt_voice_{voice}{}", if own { "_self" } else { "" }).as_str());
    #[cfg(feature = "audio")]
    {
        static MANAGER: Stock = Stock::new("gs_audio_manager.gd", &["play", "play_at", "_start"]);
        if MANAGER.extends(&audio)
            && MANAGER.own(&audio) == 0
            && let Ok(desk) = audio
                .get("desk")
                .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
        {
            desk.bind().start(
                sound,
                if own { Vector3::ZERO } else { at },
                !own,
                volume,
                pitch,
            );
            return;
        }
    }
    if own {
        audio.call("play", vslice![sound, volume, pitch]);
    } else {
        audio.call("play_at", vslice![sound, at, volume, pitch]);
    }
}
