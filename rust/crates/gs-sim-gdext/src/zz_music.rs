//! The brute's music fading in and out over the bed, a step a frame. The audio manager plays, shapes and stops the voice.

use godot::prelude::*;

use crate::audio_desk::{GSSimAudioDesk, music};
use crate::{game_frame::obj, stock::Stock};
pub(crate) mod cues;
type Obj = Gd<Object>;
static AUDIO: Stock = Stock::new(
    "zz_audio.gd",
    &[
        "music",
        "brute_layer",
        "_mood_layer",
        "_duck_music",
        "defib",
        "advance_music",
    ],
);
use crate::names::{alive, held, names, read, read_dict, write};

const FADE_SECONDS: f64 = 3.0;
/// What a voice is held at while it is silent: 0 would end it.
const QUIETEST: f64 = 0.01;

names! {
    Keys {
        manager, level = "_brute_level", target = "_brute_target", handle = "_brute_handle", bed = "_bed_for_brute",
        horde = "_horde_wanted", playing = "_playing", brute = "music_brute", music,
        shape, shape_desk
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

pub(crate) fn advance(audio: &mut Gd<Object>, delta: f64) {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 32 != 0 {
        audio.call("advance_music", vslice![delta]);
    } else {
        KEYS.with(|k| step(k, audio, delta));
    }
}

fn step(k: &Keys, audio: &mut Gd<Object>, delta: f64) {
    let Some(mut manager) = alive::<Object>(audio, &k.manager) else {
        return;
    };
    let target = read::<f64>(audio, &k.target);
    let mut level = read::<f64>(audio, &k.level);
    if level != target {
        let by = delta / FADE_SECONDS;
        level = if (target - level).abs() <= by {
            target
        } else {
            level + by.copysign(target - level)
        };
        write(audio, &k.level, level);
    }
    let was = read::<i64>(audio, &k.handle);
    let mut handle = was;
    if handle != 0 && !read_dict(&manager, &k.playing).contains_key(&handle.to_variant()) {
        handle = 0;
    }
    if target > 0.0 && handle == 0 {
        handle = crate::audio_nodes::play(&mut manager, k.brute.clone(), QUIETEST);
    }
    if handle != was {
        write(audio, &k.handle, handle);
    }
    if handle == 0 {
        return;
    }
    if level > 0.0 || target > 0.0 {
        let level = level.max(QUIETEST);
        match held::<GSSimAudioDesk>(&manager, &k.shape_desk) {
            Some(desk) => {
                desk.bind().shape(handle, level, 1.0);
            }
            // A sink of the game's own shapes the voice.
            None => {
                manager.call(&k.shape, &[handle.to_variant(), level.to_variant()]);
            }
        }
        return;
    }
    crate::audio_nodes::stop(&mut manager, handle);
    write(audio, &k.handle, 0_i64);
    if read::<bool>(audio, &k.bed) && !read::<bool>(audio, &k.horde) {
        music::stop(&mut manager, 2.);
        if let Some(mut layer) = layer(audio) {
            music::mood(&mut layer, &k.music, None);
        }
    }
    write(audio, &k.bed, false);
}

fn layer(audio: &mut Obj) -> Option<Obj> {
    if AUDIO.own(audio) & 4 != 0 {
        return audio.call("_mood_layer", &[]).try_to().ok();
    }
    obj(audio, "ambient").and_then(|ambient| obj(&ambient, "ambient"))
}

pub(crate) fn set(audio: &mut Obj, id: &StringName) {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 1 != 0 {
        audio.call("music", vslice![*id]);
    } else {
        bed(audio, id);
    }
}

fn bed(audio: &mut Obj, id: &StringName) {
    let Some(mut manager) = obj(audio, "manager") else {
        return;
    };
    if let Some(mut layer) = layer(audio) {
        music::mood(
            &mut layer,
            &StringName::from("music"),
            (!id.is_empty()).then_some(0.25),
        );
    }
    audio.set("_horde_wanted", &(*id == "music_horde").to_variant());
    if id.is_empty() {
        audio.set("_brute_target", &0f64.to_variant());
        music::stop(&mut manager, 2.);
    } else if music::id(&mut manager) != *id {
        music::play(&mut manager, id, 1.5);
    }
}

pub(crate) fn brute(audio: &mut Obj, on: bool) {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 2 != 0 {
        audio.call("brute_layer", vslice![on]);
        return;
    }
    let Some(mut manager) = obj(audio, "manager") else {
        return;
    };
    audio.set("_brute_target", &(if on { 1f64 } else { 0. }).to_variant());
    if on && music::id(&mut manager).is_empty() {
        audio.set("_bed_for_brute", &true.to_variant());
        music::play(&mut manager, &StringName::from("music_horde"), 1.5);
    }
    if on && let Some(mut layer) = layer(audio) {
        music::mood(&mut layer, &StringName::from("music"), Some(0.25));
    }
}

fn duck(audio: &mut Obj, holder: &StringName, seconds: f64) {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 8 != 0 {
        audio.call("_duck_music", vslice![*holder, seconds]);
        return;
    }
    let Some(mut manager) = obj(audio, "manager") else {
        return;
    };
    let Some(tree) = audio
        .clone()
        .try_cast::<godot::classes::Node>()
        .ok()
        .and_then(|node| node.get_tree_or_null())
    else {
        return;
    };
    music::duck(&mut manager, holder, true);
    let id = manager.instance_id();
    let key = holder.clone();
    let mut timer = tree.clone().create_timer(seconds);
    timer.connect(
        "timeout",
        &Callable::from_fn("release_music", move |_| {
            if let Ok(mut manager) = Gd::<Object>::try_from_instance_id(id) {
                music::duck(&mut manager, &key, false);
            }
            Ok(Variant::nil())
        }),
    );
}

pub(crate) fn defib(audio: &mut Obj, id: &StringName, point: Vector3) -> i64 {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 16 != 0 {
        return audio.call("defib", vslice![*id, point]).to();
    }
    duck(audio, &StringName::from("defib"), 1.2);
    cues::at(audio, id, point, 1.)
}

/// The step for a script that drives the music itself.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzMusic {}

#[godot_api]
impl GSSimZzMusic {
    #[func]
    fn music(mut audio: Obj, id: StringName) {
        crate::calls::hit("GSSimZzMusic.music");
        bed(&mut audio, &id)
    }
    #[func]
    fn brute(mut audio: Obj, on: bool) {
        crate::calls::hit("GSSimZzMusic.brute");
        let _entered = crate::stock::entered(&audio, "brute_layer");
        brute(&mut audio, on)
    }
    #[func]
    fn duck(mut audio: Obj, holder: StringName, seconds: f64) {
        crate::calls::hit("GSSimZzMusic.duck");
        let _entered = crate::stock::entered(&audio, "_duck_music");
        duck(&mut audio, &holder, seconds)
    }
    #[func]
    fn defib(mut audio: Obj, id: StringName, point: Vector3) -> i64 {
        crate::calls::hit("GSSimZzMusic.defib");
        let _entered = crate::stock::entered(&audio, "defib");
        defib(&mut audio, &id, point)
    }
    /// `audio` is the `ZzAudio` that holds the fade.
    #[func]
    fn advance(mut audio: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzMusic.advance");
        let _entered = crate::stock::entered(&audio, "advance_music");
        crate::calls::hit("GSSimZzMusic.advance");
        advance(&mut audio, delta);
    }
}
