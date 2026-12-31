//! gs-audio's small answers a game asks for by name (`GSAudioStock`, `GSHurtSound`, `GSShotRules`,
//! `GSAudioEnclosure`): one Rust copy, read by the native passes and by the scripts' one-line functions.

use crate::audio_passes::stock;
use godot::prelude::*;
use gs_sim_audio::{room, shot_plan as plan};

/// The tail classes in the order `gs_sim_audio` gives them.
pub(crate) const TAILS: [&str; 5] = ["small", "medium", "large", "hall", "outdoor"];

/// Damage at which the grunt is full volume and lowest, and a scratch's and a full hit's volume and pitch.
const FULL_DAMAGE: f64 = 40.0;
const HURT_VOLUME: [f64; 2] = [0.5, 1.0];
const HURT_PITCH: [f64; 2] = [1.08, 0.94];

/// Words of a weapon id that name its gear class; "rifle" covers everything slung.
const WEAPON_GEAR: [(&str, &str); 4] = [
    (
        "melee",
        "knife axe dagger hammer hatchet mallet pickaxe shiv spade shovel fists bat crowbar machete sword katana melee",
    ),
    (
        "pistol",
        "pistol revolver derringer deagle glock usp sidearm",
    ),
    ("heavy", "lmg minigun launcher m79 m249 rocket"),
    (
        "rifle",
        "rifle carbine bullpup smg shotgun spas sniper marksman dmr m4 m4a1 ak ak47 vss awp mp5 p90 ump45 mac10 famas galil aug scout m3 xm1014 beamer",
    ),
];

fn weight(amount: f64) -> f64 {
    (amount / FULL_DAMAGE).clamp(0.0, 1.0)
}

fn between(ends: [f64; 2], t: f64) -> f64 {
    ends[0] + (ends[1] - ends[0]) * t
}

pub(crate) fn gear_of_weapon(id: &str) -> StringName {
    let low = id.to_lowercase();
    for (kind, known) in WEAPON_GEAR {
        if low
            .split('_')
            .filter(|word| !word.is_empty())
            .any(|word| known.split(' ').any(|k| k == word))
        {
            return StringName::from(kind);
        }
    }
    StringName::default()
}

/// Static answers; never made as an object.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSoundAnswers {}

#[godot_api]
impl GSSimSoundAnswers {
    /// `GSAudioStock.surface_of`.
    #[func]
    fn surface_of(name: GString) -> StringName {
        crate::calls::hit("GSSimSoundAnswers.surface_of");
        stock::surface(&name.to_string())
    }

    /// `GSAudioStock.slide_id`.
    #[func]
    fn slide_id(surface: StringName) -> StringName {
        crate::calls::hit("GSSimSoundAnswers.slide_id");
        stock::slide(&surface)
    }

    /// `GSAudioStock.gear_ids`: another body's id and the local one's.
    #[func]
    fn gear_ids(kind: StringName) -> Array<StringName> {
        crate::calls::hit("GSSimSoundAnswers.gear_ids");
        Array::from(&[
            StringName::from(&format!("gear_{kind}")),
            StringName::from(&format!("gear_{kind}_own")),
        ])
    }

    /// `GSAudioStock.gear_of_weapon`.
    #[func]
    fn gear_of_weapon(id: StringName) -> StringName {
        crate::calls::hit("GSSimSoundAnswers.gear_of_weapon");
        gear_of_weapon(&id.to_string())
    }

    /// `GSAudioShotStock.id_of`.
    #[func]
    fn shot_id(class: StringName) -> StringName {
        crate::calls::hit("GSSimSoundAnswers.shot_id");
        StringName::from(&format!("shot_{class}"))
    }

    /// `GSHurtSound.weight`: 0 to 1, how hard the hit was.
    #[func]
    fn hurt_weight(amount: f64) -> f64 {
        crate::calls::hit("GSSimSoundAnswers.hurt_weight");
        weight(amount)
    }

    /// `GSHurtSound.volume_for`.
    #[func]
    fn hurt_volume(amount: f64) -> f64 {
        crate::calls::hit("GSSimSoundAnswers.hurt_volume");
        between(HURT_VOLUME, weight(amount))
    }

    /// `GSHurtSound.pitch_for`.
    #[func]
    fn hurt_pitch(amount: f64) -> f64 {
        crate::calls::hit("GSSimSoundAnswers.hurt_pitch");
        between(HURT_PITCH, weight(amount))
    }

    /// `GSHurtSound.play`: the handle, 0 when nothing played.
    #[func]
    fn hurt_play(audio: Option<Gd<Object>>, id: StringName, amount: f64, lethal: bool) -> i64 {
        crate::calls::hit("GSSimSoundAnswers.hurt_play");
        let Some(mut audio) = audio.filter(|_| !lethal) else {
            return 0;
        };
        let w = weight(amount);
        let (volume, pitch) = (between(HURT_VOLUME, w), between(HURT_PITCH, w));
        audio
            .call("play", &vslice![id, volume, pitch])
            .try_to()
            .unwrap_or_default()
    }

    /// `GSShotRules.weights`: the close set's and the far set's.
    #[func]
    fn shot_weights(metres: f64, near: f64, far: f64) -> Vector2 {
        crate::calls::hit("GSSimSoundAnswers.shot_weights");
        let (close, away) = plan::distance_weights(metres, near, far);
        Vector2::new(close as f32, away as f32)
    }

    /// `GSShotRules.delay_for` with the delay on.
    #[func]
    fn shot_delay(metres: f64) -> f64 {
        crate::calls::hit("GSSimSoundAnswers.shot_delay");
        plan::delay(metres)
    }

    /// `GSAudioEnclosure.classify`.
    #[func]
    fn room_class(size: f64, open: f64) -> StringName {
        crate::calls::hit("GSSimSoundAnswers.room_class");
        StringName::from(TAILS[room::classify(size, open) as usize])
    }

    /// `GSAudioEnclosure.tail_weights`.
    #[func]
    fn room_tails(size: f64, open: f64) -> VarDictionary {
        crate::calls::hit("GSSimSoundAnswers.room_tails");
        let mut out = VarDictionary::new();
        for (name, w) in TAILS.iter().zip(plan::tail_weights(size, open)) {
            out.set(&StringName::from(*name), w);
        }
        out
    }

    /// `GSAudioEnclosure.tightness`.
    #[func]
    fn room_tightness(size: f64, open: f64) -> f64 {
        crate::calls::hit("GSSimSoundAnswers.room_tightness");
        room::tightness(size, open)
    }
}
