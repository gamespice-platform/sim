//! `GSSimWitchAudio`: the part of mg-look-at-me's `LmAudio` that runs every frame: the heartbeat,
//! the house's bed, its far slams and its creaks, and the witches' drones.
//!
//! The script object keeps the state and the catalogue; the director's sounds are drawn from its
//! own generator in the order the script drew them.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::AnyDictionary;
use godot::classes::{INode, Node, RandomNumberGenerator};
use godot::global::db_to_linear;
use godot::prelude::*;

use super::scares::lerp;
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    manager, ambient, meter, house_sounds, listener_position, rng = "_rng", until_beat = "_until_beat",
    beat_second = "_beat_second", until_creak = "_until_creak", until_far = "_until_far", ambience = "_ambience",
    drones = "_drones", is_playing, has_moods, play, play_at, stop, shift = "move",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The meter the heart is first heard at.
const HEART_FROM: f64 = 0.2;
/// Seconds between beats at the first and at a full meter, and between a beat's two halves.
const HEART_GAP: (f64, f64) = (1.0, 0.32);
const HEART_DUB: f64 = 0.18;
/// How loud the heart is at the first and at a full meter.
const HEART_DB: (f64, f64) = (-20.0, -5.0);
/// Seconds between the slams on the other side of the house, and between creaks near by.
const FAR_GAP: (f32, f32) = (35.0, 90.0);
const CREAK_GAP: (f32, f32) = (6.0, 16.0);
/// How far off a creak is, in metres.
const CREAK_AWAY: (f32, f32) = (5.0, 13.0);

/// Whether the manager still plays that handle.
fn playing(manager: &mut Gd<Object>, handle: i64, k: &Keys) -> bool {
    manager
        .call(&k.is_playing, &[handle.to_variant()])
        .booleanize()
}

fn sound(manager: &mut Gd<Object>, method: &StringName, args: &[Variant]) -> i64 {
    manager.call(method, args).try_to_relaxed().unwrap_or(0)
}

/// A place round `at`: that far along that heading, that much higher.
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
fn round(at: Vector3, way: f64, away: f64, up: f64) -> Vector3 {
    at + Vector3::new(
        (way.sin() * away) as f32,
        up as f32,
        (way.cos() * away) as f32,
    )
}

/// Keeps witch `key`'s drone where she is, starting it when she comes within earshot.
pub(super) fn drone(audio: &Gd<Object>, key: &Variant, at: Vector3) {
    KEYS.with(|k| {
        let Some(mut manager) = held::<Object>(audio, &k.manager) else {
            return;
        };
        let mut drones: VarDictionary = read(audio, &k.drones);
        let handle = drones
            .get(key)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        if handle != 0 && playing(&mut manager, handle, k) {
            manager.call(&k.shift, &[handle.to_variant(), at.to_variant()]);
            return;
        }
        match sound(
            &mut manager,
            &k.play_at,
            &[
                StringName::from("witch_drone").to_variant(),
                at.to_variant(),
            ],
        ) {
            0 => {
                drones.remove(key);
            }
            started => drones.set(key, started),
        }
    });
}

/// Silences every drone whose witch is not in `heard`.
pub(super) fn keep(audio: &Gd<Object>, heard: &VarDictionary) {
    KEYS.with(|k| {
        let Some(mut manager) = held::<Object>(audio, &k.manager) else {
            return;
        };
        let mut drones: VarDictionary = read(audio, &k.drones);
        for key in drones.keys_array().iter_shared() {
            if heard.contains_key(&key) {
                continue;
            }
            if let Some(handle) = drones.remove(&key) {
                manager.call(&k.stop, &[handle]);
            }
        }
    });
}

/// Whether a stock director's set names a mood; `None` for a script with its own answer.
fn moods_of(director: &Gd<Object>) -> Option<bool> {
    static DIRECTOR: Stock = Stock::new("gs_ambience_director.gd", &["has_moods"]);
    static BED: Stock = Stock::new("gs_ambience.gd", &["mood_names"]);
    if !DIRECTOR.extends(director) || DIRECTOR.own(director) != 0 {
        return None;
    }
    let Ok(bed) = director.get("ambient").try_to::<Gd<Object>>() else {
        return Some(false);
    };
    if !BED.extends(&bed) || BED.own(&bed) != 0 {
        return None;
    }
    Some(
        bed.get("_moods")
            .try_to::<AnyDictionary>()
            .is_ok_and(|moods| !moods.is_empty()),
    )
}

/// The bed under everything, and now and then a board somewhere near.
fn house(audio: &mut Gd<Object>, manager: &mut Gd<Object>, delta: f64, k: &Keys) {
    let bed: i64 = read(audio, &k.ambience);
    let wanted = read::<bool>(audio, &k.house_sounds);
    let moods = wanted
        && held::<Object>(audio, &k.ambient).is_some_and(|mut a| {
            moods_of(&a).unwrap_or_else(|| a.call(&k.has_moods, &[]).booleanize())
        });
    if !wanted || moods {
        if bed != 0 {
            manager.call(&k.stop, &[bed.to_variant()]);
            write(audio, &k.ambience, 0_i64);
        }
    } else if bed == 0 || !playing(manager, bed, k) {
        let started = sound(
            manager,
            &k.play,
            &[StringName::from("ambience").to_variant()],
        );
        write(audio, &k.ambience, started);
    }
    if !wanted {
        return;
    }
    let Some(mut rng) = held::<RandomNumberGenerator>(audio, &k.rng) else {
        return;
    };
    let ears: Vector3 = read(manager, &k.listener_position);

    let mut far = read::<f64>(audio, &k.until_far) - delta;
    if far <= 0.0 {
        // Far off, once in a long while: a door slammed on the other side of the house, low. It
        // says the house is bigger than what you can see, and that something moves in it.
        far = f64::from(rng.randf_range(FAR_GAP.0, FAR_GAP.1));
        let way = f64::from(rng.randf()) * std::f64::consts::TAU;
        let at = round(ears, way, 24.0, 0.5);
        sound(
            manager,
            &k.play_at,
            &[
                StringName::from("slam").to_variant(),
                at.to_variant(),
                0.45.to_variant(),
                0.8.to_variant(),
            ],
        );
    }
    write(audio, &k.until_far, far);

    let mut creak = read::<f64>(audio, &k.until_creak) - delta;
    if creak <= 0.0 {
        creak = f64::from(rng.randf_range(CREAK_GAP.0, CREAK_GAP.1));
        let angle = f64::from(rng.randf()) * std::f64::consts::TAU;
        let away = f64::from(rng.randf_range(CREAK_AWAY.0, CREAK_AWAY.1));
        let up = f64::from(rng.randf_range(-0.5, 1.5));
        let at = round(ears, angle, away, up);
        sound(
            manager,
            &k.play_at,
            &[StringName::from("creak").to_variant(), at.to_variant()],
        );
    }
    write(audio, &k.until_creak, creak);
}

/// The sounds of a client that go on by themselves.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWitchAudio {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWitchAudio {
    /// `LmAudio.keep_witches`.
    #[func]
    fn keep(&self, audio: Gd<Object>, heard: AnyDictionary) {
        keep(&audio, &crate::any_dict::read(heard));
    }

    /// `LmAudio._process`.
    #[func]
    pub(crate) fn tick(&self, mut audio: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimWitchAudio.tick");
        KEYS.with(|k| {
            let Some(mut manager) = held::<Object>(&audio, &k.manager) else {
                return;
            };
            house(&mut audio, &mut manager, delta, k);
            let meter: f64 = read(&audio, &k.meter);
            if meter < HEART_FROM {
                write(&mut audio, &k.until_beat, 0.0);
                return;
            }
            let left = read::<f64>(&audio, &k.until_beat) - delta;
            if left > 0.0 {
                write(&mut audio, &k.until_beat, left);
                return;
            }
            // A real heart's lub-dub: two beats close together, then the gap, which shortens with fear.
            let gap = lerp(
                HEART_GAP.0,
                HEART_GAP.1,
                ((meter - HEART_FROM) / (1.0 - HEART_FROM)).clamp(0.0, 1.0),
            );
            let second: bool = read(&audio, &k.beat_second);
            write(
                &mut audio,
                &k.until_beat,
                if second { gap - HEART_DUB } else { HEART_DUB },
            );
            write(&mut audio, &k.beat_second, !second);
            let volume = db_to_linear(lerp(HEART_DB.0, HEART_DB.1, meter));
            let pitch = if second { 0.85 } else { 1.0 };
            sound(
                &mut manager,
                &k.play,
                &[
                    StringName::from("heartbeat").to_variant(),
                    volume.to_variant(),
                    pitch.to_variant(),
                ],
            );
        });
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimLmAudio {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimLmAudio {
    fn process(&mut self, delta: f64) {
        let audio = self.to_gd().upcast::<Object>();
        if let Ok(native) = audio.get("_native").try_to::<Gd<GSSimWitchAudio>>() {
            native.bind().tick(audio, delta);
        }
    }
}
