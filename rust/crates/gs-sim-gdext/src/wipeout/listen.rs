//! The listener follows the drawn camera, even during a spectator's chase.
use super::machines::GSSimWipeoutMachines;
use super::map::{child, num, real};
use super::view::GSSimWipeoutView;
use crate::stock::Stock;
use godot::classes::Camera3D;
use godot::prelude::*;

type Obj = Gd<Object>;
static AUDIO: Stock = Stock::new(
    "wo_audio.gd",
    &[
        "listen_from",
        "keep_walkers",
        "present_machinery",
        "play_at_point",
        "on_weapon",
        "weapon_sound",
    ],
);
static PHYSICS: Stock = Stock::new("gs_physics_layout.gd", &["mask_of"]);

pub(super) fn mask(mut physics: Obj, props: bool) -> i64 {
    let mut ids = Array::<StringName>::new();
    ids.push(&StringName::from("world"));
    if props {
        ids.push(&StringName::from("prop"))
    }
    if !PHYSICS.extends(&physics) || PHYSICS.own(&physics) != 0 {
        return physics.call("mask_of", vslice![ids]).to::<i64>();
    }
    let by_id = physics.get("_by_id").to::<VarDictionary>();
    ids.iter_shared()
        .filter_map(|id| by_id.get(&id)?.try_to::<Obj>().ok())
        .map(|layer| num(&layer, "bit"))
        .filter(|bit| (0..63).contains(bit))
        .fold(0, |mask, bit| mask | 1i64 << bit)
}

/// Plays what the machines did between the last frame and `seconds`; the count that started. A jump in time (a new stage,
/// a reconnect, a pause) is not a sweep: that frame only remembers the time.
fn machinery(audio: &mut Obj, stage: &mut Obj, at: Vector3, seconds: f64) -> i64 {
    let Ok(mut native) = audio.get("_machines").try_to::<Gd<GSSimWipeoutMachines>>() else {
        return 0;
    };
    let manager = child(audio, "manager");
    let deck = manager.as_ref().and_then(|_| super::stage::deck(stage));
    let hazards = manager.as_ref().and_then(|_| super::stage::hazards(stage));
    let heard = native.bind_mut().hear(hazards, deck, seconds, at);
    let names = [
        "machine_whoosh",
        "machine_ram",
        "machine_tile",
        "machine_fall",
    ];
    let mut started = 0;
    for event in heard.as_slice() {
        let Some(sound) = names.get(event.w as usize) else {
            continue;
        };
        let id = StringName::from(*sound);
        let position = Vector3::new(event.x, event.y, event.z);
        started += i64::from(play_at(audio, manager.as_ref(), &id, position));
    }
    started
}

fn play_at(audio: &mut Obj, manager: Option<&Obj>, id: &StringName, at: Vector3) -> bool {
    #[cfg(feature = "audio")]
    if AUDIO.own(audio) & 8 == 0
        && let Some(desk) = manager.and_then(|manager| {
            manager
                .get("play_at_desk")
                .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
                .ok()
        })
    {
        return desk.bind().play_at(id, at, 1., 1.) > 0;
    }
    audio.call("play_at_point", vslice![*id, at]).booleanize()
}

/// One weapon use at `at`, by `ZeeWeaponNet`'s kind number.
fn weapon(client: &Obj, at: Vector3, kind: i64) {
    let Some(mut audio) = child(client, "audio") else {
        return;
    };
    if AUDIO.own(&audio) & 48 != 0 {
        audio.call("on_weapon", vslice![at, kind]);
        return;
    }
    let id = match kind {
        1 => "weapon_shot",
        2 => "weapon_swing",
        3 => "weapon_launch",
        4 => "weapon_beam",
        5 => "weapon_throw",
        _ => return,
    };
    let manager = child(&audio, "manager");
    play_at(&mut audio, manager.as_ref(), &StringName::from(id), at);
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

#[godot_api(secondary)]
impl GSSimWipeoutView {
    /// The machines of `stage` heard once, for a suite that steps the course by hand; the count that started.
    #[func]
    fn play_machines(mut audio: Obj, mut stage: Obj, seconds: f64, listener: Vector3) -> i64 {
        machinery(&mut audio, &mut stage, listener, seconds)
    }

    /// The player's own shot, from the drawn rig: a predicted use, heard at the camera the tick it happens.
    #[func]
    fn own_shot(outcome: Obj, client: Obj) {
        if let Some(camera) = child(&client, "camera").and_then(|c| c.try_cast::<Camera3D>().ok())
        {
            weapon(&client, camera.get_global_position(), kind_number(&outcome));
        }
    }

    /// Somebody else's shot offline, from the rig in the world.
    #[func]
    fn rig_shot(outcome: Obj, armed: Variant, client: Obj) {
        // The runner may have left between the shot and the call.
        if let Ok(armed) = armed.try_to::<Gd<Node3D>>() {
            weapon(&client, armed.get_global_position(), kind_number(&outcome));
        }
    }

    /// Somebody else's shot online, from the snapshot. The player's own was heard from their rig, a round trip sooner.
    #[func]
    fn wire_shot(session_id: i64, _times: i64, kind: i64, client: Obj) {
        if session_id == num(&client, "_watch_id") {
            return;
        }
        let id = StringName::from(&format!("u{session_id}"));
        let who = child(&client, "game")
            .and_then(|game| game.get("players").to::<VarDictionary>().get(&id))
            .and_then(|who| who.try_to::<Gd<Node3D>>().ok());
        if let Some(who) = who {
            weapon(&client, who.get_global_position(), kind);
        }
    }
}

pub(super) fn frame(client: &Obj, game: &Obj, camera: &Gd<Camera3D>, delta: f64) {
    let Some(mut audio) = child(client, "audio") else {
        return;
    };
    let at = camera.get_global_position();
    let players = game
        .get("players")
        .to::<VarDictionary>()
        .values_array()
        .upcast_any_array();
    let hooks = AUDIO.own(&audio);
    if hooks & 1 == 0 {
        crate::audio_ear::listen(&audio, at)
    } else {
        audio.call("listen_from", vslice![at]);
    }
    if hooks & 2 == 0 {
        crate::audio_ear::walkers(&audio, &players, crate::any_dict::no_dict)
    } else {
        audio.call("keep_walkers", vslice![players]);
    }
    if let (Some(ambient), Some(physics)) = (child(&audio, "ambient"), child(game, "physics")) {
        let space = camera
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state());
        crate::audio_ear::follow_roof(&ambient, delta, at, &space, mask(physics, false));
    }
    let seconds = real(client, "_stage_seconds");
    if seconds < 0. {
        return;
    }
    let Some(mut stage) = child(game, "stage") else {
        return;
    };
    if stage.get("doc").to::<VarDictionary>().is_empty() {
        return;
    }
    if hooks & 4 == 0 {
        machinery(&mut audio, &mut stage, at, seconds);
    } else {
        audio.call("present_machinery", vslice![stage, seconds, at]);
    }
}
