//! The listener follows the drawn camera, even during a spectator's chase.
use super::machines::GSSimWipeoutMachines;
use super::map::{child, num, real};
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

fn machinery(audio: &mut Obj, stage: &mut Obj, at: Vector3, seconds: f64) {
    let Ok(native) = audio.get("_machines").try_to::<Gd<GSSimWipeoutMachines>>() else {
        return;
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
    for event in heard.as_slice() {
        let Some(sound) = names.get(event.w as usize) else {
            continue;
        };
        let id = StringName::from(*sound);
        let position = Vector3::new(event.x, event.y, event.z);
        #[cfg(feature = "audio")]
        if AUDIO.own(audio) & 8 == 0
            && let Some(desk) = manager.as_ref().and_then(|manager| {
                manager
                    .get("play_at_desk")
                    .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
                    .ok()
            })
        {
            desk.bind().play_at(&id, position, 1., 1.);
            continue;
        }
        audio.call("play_at_point", vslice![id, position]);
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
        machinery(&mut audio, &mut stage, at, seconds)
    } else {
        audio.call("present_machinery", vslice![stage, seconds, at]);
    }
}
