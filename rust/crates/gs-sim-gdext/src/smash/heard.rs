//! What one shot, one thrown prop, one landing and one toy sound like: straight from the signal to the audio desk.
use super::game::{Obj, int, players};
use crate::copter::GSSimCopter;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::Camera3D;
use godot::prelude::*;

static AUDIO: Stock = Stock::new(
    "sc_audio.gd",
    &[
        "_at",
        "on_weapon",
        "weapon_sound",
        "on_prop_appeared",
        "on_impact",
        "on_toy",
        "on_body",
    ],
);

/// Metres from the muzzle within which a prop that appears was just fired.
const MUZZLE_REACH: f32 = 6.0;

fn play(audio: &mut Obj, id: &StringName, at: Vector3, volume: f64) -> bool {
    #[cfg(feature = "audio")]
    if AUDIO.own(audio) & 1 == 0
        && let Some(manager) = obj(audio, "manager")
        && let Ok(desk) = manager
            .get("play_at_desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        return desk.bind().play_at(id, at, volume, 1.) != 0;
    }
    audio.call("_at", vslice![*id, at, volume]).booleanize()
}

/// `ZeeWeaponNet.kind_number`: a kind the pack does not know is a shot.
fn kind_number(outcome: &Obj) -> i64 {
    match outcome.get("kind").stringify().to_string().as_str() {
        "none" => 0,
        "swing" => 2,
        "spawn" => 3,
        "beam" => 4,
        "throw" => 5,
        _ => 1,
    }
}

fn weapon(client: &Obj, at: Vector3, kind: i64) {
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    if AUDIO.own(&audio) & 2 != 0 {
        audio.call("on_weapon", vslice![at, kind]);
    } else {
        GSSimCopter::heard_weapon(audio, at, kind);
    }
}

fn arrived(client: &Obj, at: Vector3) {
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    if AUDIO.own(&audio) & 8 != 0 {
        audio.call("on_prop_appeared", vslice![at]);
    } else {
        GSSimCopter::heard_prop(audio, at);
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    /// The id a kind of weapon use (`ZeeWeaponNet.KIND_*`) sounds like, or nothing.
    #[func]
    fn weapon_sound_id(kind: i64) -> StringName {
        StringName::from(match kind {
            1 => "weapon_shot",
            2 => "weapon_swing",
            3 => "weapon_launch",
            4 => "weapon_beam",
            5 => "weapon_throw",
            _ => "",
        })
    }

    /// `ScAudio.on_weapon`: a weapon used at [param at]. Answers whether it was heard.
    #[func]
    fn heard_weapon(mut audio: Obj, at: Vector3, kind: i64) -> bool {
        let id = if AUDIO.own(&audio) & 4 != 0 {
            audio
                .call("weapon_sound", vslice![kind])
                .try_to_relaxed::<StringName>()
                .unwrap_or_default()
        } else {
            Self::weapon_sound_id(kind)
        };
        !id.is_empty() && play(&mut audio, &id, at, 1.)
    }

    /// `ScAudio.on_prop_appeared`: the cannon's bang, for a prop that turned up at its mouth.
    #[func]
    fn heard_prop(mut audio: Obj, at: Vector3) -> bool {
        let muzzle = audio.get("muzzle").try_to::<Vector3>().unwrap_or(at);
        muzzle.is_finite()
            && at.distance_to(muzzle) <= MUZZLE_REACH
            && play(&mut audio, &StringName::from("cannon_fire"), at, 1.)
    }

    /// `ScAudio.on_impact`: [param outcome] is `ScPlatforms.Impact`; a wobble is louder for a heavier blow.
    #[func]
    fn heard_impact(mut audio: Obj, at: Vector3, outcome: i64, impulse: f64) -> bool {
        let (id, volume) = match outcome {
            1 => ("impact_light", (0.45 + impulse / 3000.0).clamp(0.45, 1.0)),
            2 | 3 => ("impact_heavy", 1.0),
            _ => return false,
        };
        play(&mut audio, &StringName::from(id), at, volume)
    }

    /// `ScAudio.on_toy`: a toy's own sound, where it happened.
    #[func]
    fn heard_toy(mut audio: Obj, id: StringName, at: Vector3, strength: f64) -> bool {
        play(&mut audio, &id, at, strength.clamp(0.25, 1.0))
    }

    /// The player's own shot, from the drawn rig: a predicted use, heard at the camera the tick it happens.
    #[func]
    fn own_shot(outcome: Obj, client: Obj) {
        if let Some(camera) = obj(&client, "camera").and_then(|c| c.try_cast::<Camera3D>().ok()) {
            weapon(&client, camera.get_global_position(), kind_number(&outcome));
        }
    }

    /// Somebody else's shot offline, from the rig in the world.
    #[func]
    fn rig_shot(outcome: Obj, armed: Variant, client: Obj) {
        // They may have left between the shot and the call.
        if let Ok(armed) = armed.try_to::<Gd<Node3D>>() {
            weapon(&client, armed.get_global_position(), kind_number(&outcome));
        }
    }

    /// Somebody else's shot online, from the snapshot. The player's own was heard from their rig, a round trip sooner.
    #[func]
    fn wire_shot(session_id: i64, _times: i64, kind: i64, client: Obj) {
        if session_id == int(&client, "_watch_id") {
            return;
        }
        let who = obj(&client, "game")
            .and_then(|game| {
                players(&game)
                    .get(&StringName::from(format!("u{session_id}").as_str()).to_variant())
            })
            .and_then(|who| who.try_to::<Gd<Node3D>>().ok());
        if let Some(who) = who {
            weapon(&client, who.get_global_position(), kind);
        }
    }

    /// A prop spawned in the offline world.
    #[func]
    fn prop_out(prop: Obj, client: Obj) {
        if let Ok(body) = prop.get("node").try_to::<Gd<godot::classes::RigidBody3D>>() {
            arrived(&client, body.get_global_position());
        }
    }

    /// A prop the server's snapshot brought.
    #[func]
    fn prop_landed(at: Vector3, vehicle: bool, client: Obj) {
        if !vehicle {
            arrived(&client, at);
        }
    }

    /// A platform struck, in the offline world.
    #[func]
    fn deck_struck(_index: i64, at: Vector3, impulse: f64, outcome: i64, client: Obj) {
        Self::blow_heard(at, outcome, impulse, client);
    }

    /// A platform struck, from the wire.
    #[func]
    fn blow_heard(at: Vector3, outcome: i64, impulse: f64, client: Obj) {
        let Some(mut audio) = obj(&client, "audio") else {
            return;
        };
        if AUDIO.own(&audio) & 16 != 0 {
            audio.call("on_impact", vslice![at, outcome, impulse]);
        } else {
            Self::heard_impact(audio, at, outcome, impulse);
        }
    }

    /// A toy on the field made a sound.
    #[func]
    fn toy_heard(id: StringName, at: Vector3, strength: f64, client: Obj) {
        let Some(mut audio) = obj(&client, "audio") else {
            return;
        };
        if AUDIO.own(&audio) & 32 != 0 {
            audio.call("on_toy", vslice![id, at, strength]);
        } else {
            Self::heard_toy(audio, id, at, strength);
        }
    }

    /// A dead body's sound (gs-player-char's ragdolls), where it landed.
    #[func]
    fn heard_body(mut audio: Obj, id: StringName, at: Vector3, volume: f64) -> bool {
        play(&mut audio, &id, at, volume.clamp(0.3, 1.0))
    }

    /// `GSRagdolls.sound_fn`.
    #[func]
    fn body_heard(id: StringName, at: Vector3, volume: f64, client: Obj) {
        let Some(mut audio) = obj(&client, "audio") else {
            return;
        };
        if AUDIO.own(&audio) & 64 != 0 {
            audio.call("on_body", vslice![id, at, volume]);
        } else {
            Self::heard_body(audio, id, at, volume);
        }
    }
}
