//! The brute's music fading in and out over the bed, a step a frame. The audio manager plays, shapes and stops the voice.

use godot::prelude::*;

use crate::audio_desk::GSSimAudioDesk;
use crate::names::{alive, held, names, read, read_dict, write};

const FADE_SECONDS: f64 = 3.0;
/// What a voice is held at while it is silent: 0 would end it.
const QUIETEST: f64 = 0.01;

names! {
    Keys {
        manager, level = "_brute_level", target = "_brute_target", handle = "_brute_handle", bed = "_bed_for_brute",
        horde = "_horde_wanted", playing = "_playing", ambient, brute = "music_brute", music, play, stop, stop_music,
        shape, shape_desk, unduck
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

pub(crate) fn advance(audio: &mut Gd<Object>, delta: f64) {
    KEYS.with(|k| step(k, audio, delta));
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
        handle = manager
            .call(&k.play, &[k.brute.to_variant(), QUIETEST.to_variant()])
            .try_to()
            .unwrap_or_default();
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
    manager.call(&k.stop, &[handle.to_variant()]);
    write(audio, &k.handle, 0_i64);
    if read::<bool>(audio, &k.bed) && !read::<bool>(audio, &k.horde) {
        manager.call(&k.stop_music, &[2.0_f64.to_variant()]);
        let layer =
            alive::<Object>(audio, &k.ambient).and_then(|held| alive::<Object>(&held, &k.ambient));
        if let Some(mut layer) = layer {
            layer.call(&k.unduck, &[k.music.to_variant()]);
        }
    }
    write(audio, &k.bed, false);
}

/// The step for a script that drives the music itself.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzMusic {}

#[godot_api]
impl GSSimZzMusic {
    /// `audio` is the `ZzAudio` that holds the fade.
    #[func]
    fn advance(mut audio: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzMusic.advance");
        advance(&mut audio, delta);
    }
}
