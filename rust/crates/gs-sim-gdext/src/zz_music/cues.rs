//! A kind's cue overrides are read once and cached on the audio node.
use super::{GSSimZzMusic, Obj, Stock, duck, obj};
use godot::prelude::*;
static AUDIO: Stock = Stock::new(
    "zz_audio.gd",
    &[
        "cue_at",
        "cue",
        "at",
        "special_voice",
        "_legacy",
        "_read_cues",
        "prepare_hit_cue",
    ],
);
static MANAGER: Stock = Stock::new("gs_audio_manager.gd", &["play_at", "_start"]);
static CATALOGUE: Stock = Stock::new("gs_audio_catalogue.gd", &["has", "_ensure_index"]);

fn constant(audio: &Obj, name: &str) -> Option<Variant> {
    let mut script = audio.get_script()?;
    loop {
        if let Some(v) = script.get_script_constant_map().get(name) {
            return Some(v);
        }
        script = script.get_base_script()?;
    }
}

fn defaults(kind: &StringName) -> VarDictionary {
    match kind.to_string().as_str() {
        "common" => {
            vdict! {"idle"=>"real_moan","rage"=>"real_rage","attack"=>"real_claw","die"=>"real_die","hurt"=>"real_hurt"}
        }
        "sleeper" => vdict! {"voice"=>"sleeper","die"=>"real_die","hurt"=>"real_hurt"},
        "mutant" | "brute" | "leaper" | "strangler" | "bloater" | "ram" | "spitter" | "rider"
        | "screamer" | "crawler" | "riot" => {
            let mut row = vdict! {"voice"=>format!("real_{kind}"),"die"=>"real_die","hurt"=>"real_hurt","attack"=>"real_claw"};
            if *kind == "mutant" {
                for key in ["zap", "grab", "throw", "jet"] {
                    row.set(key, format!("real_mutant_{key}"));
                }
            }
            row
        }
        _ => VarDictionary::new(),
    }
}

fn read(audio: &Obj, kind: &StringName) -> VarDictionary {
    let mut row = defaults(kind);
    let Some(mut profiles) = constant(audio, "ZzNpcProfiles").and_then(|v| v.try_to::<Obj>().ok())
    else {
        return row;
    };
    let Ok(mut set) = profiles.call("make_set", &[]).try_to::<Obj>() else {
        return row;
    };
    let id = GString::from(kind);
    if !set.call("has_id", vslice![id]).booleanize() {
        return row;
    }
    let Ok(res) = set.call("load_profile", vslice![id]).try_to::<Obj>() else {
        return row;
    };
    if !res.get("ok").booleanize() {
        return row;
    }
    let Some(profile) = obj(&res, "value") else {
        return row;
    };
    let extra = crate::any_dict::element(&profile.get("extra"));
    for key in [
        "idle", "rage", "attack", "die", "hurt", "voice", "zap", "grab", "throw", "jet",
    ] {
        if let Some(value) = extra.get(format!("cue_{key}").as_str()) {
            row.set(key, &value);
        }
    }
    row
}

pub(crate) fn prepare(audio: &mut Obj, kind: &StringName) {
    let cues = audio.get("_cues").to::<VarDictionary>();
    if cues.contains_key(kind) {
        return;
    }
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 64 != 0 {
        audio.call("prepare_hit_cue", vslice![*kind]);
    } else if AUDIO.own(audio) & 2 != 0 {
        audio.call("cue", vslice![*kind, StringName::from("hurt")]);
    } else {
        fill(audio, kind);
    }
}

/// Caches the kind's profile; what `cue` does first, without asking `prepare_hit_cue`.
fn fill(audio: &mut Obj, kind: &StringName) {
    let mut cues = audio.get("_cues").to::<VarDictionary>();
    if cues.contains_key(kind) {
        return;
    }
    if AUDIO.own(audio) & 32 != 0 {
        cues.set(kind, &audio.call("_read_cues", vslice![*kind]));
    } else {
        cues.set(kind, &read(audio, kind));
    }
}

fn legacy(audio: &mut Obj, kind: &StringName, key: &StringName) -> StringName {
    if AUDIO.own(audio) & 16 != 0 {
        return audio.call("_legacy", vslice![*kind, *key]).to();
    }
    match key.to_string().as_str() {
        "idle" => StringName::from("moan"),
        "rage" => StringName::from("scream"),
        "attack" => StringName::from("claw"),
        "die" => StringName::from("zombie_die"),
        "voice" => constant(audio, "SPECIAL_VOICES")
            .and_then(|v| crate::any_dict::element(&v).get(kind))
            .map_or_else(StringName::default, |v| v.to()),
        _ => StringName::default(),
    }
}

fn cue(audio: &mut Obj, kind: &StringName, key: &StringName) -> StringName {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 2 != 0 {
        return audio.call("cue", vslice![*kind, *key]).to();
    }
    fill(audio, kind);
    let current = audio
        .get("_cues")
        .to::<VarDictionary>()
        .get(kind)
        .and_then(|v| crate::any_dict::element(&v).get(&GString::from(key)))
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    if !current.is_empty()
        && let Some(mut catalogue) =
            obj(audio, "manager").and_then(|manager| obj(&manager, "catalogue"))
    {
        let index = catalogue.get("_by_id").to::<VarDictionary>();
        let valid = if CATALOGUE.extends(&catalogue)
            && CATALOGUE.own(&catalogue) == 0
            && index.len() == catalogue.get("defs").to::<godot::builtin::AnyArray>().len()
        {
            index.contains_key(&current)
        } else {
            catalogue.call("has", vslice![current]).booleanize()
        };
        if valid {
            return current;
        }
    }
    legacy(audio, kind, key)
}

pub(crate) fn at(audio: &mut Obj, id: &StringName, point: Vector3, volume: f64) -> i64 {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & 4 != 0 {
        return audio.call("at", vslice![*id, point, volume]).to();
    }
    let Some(mut manager) = obj(audio, "manager") else {
        return 0;
    };
    if MANAGER.extends(&manager)
        && MANAGER.own(&manager) == 0
        && let Ok(desk) = manager
            .get("desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        return desk.bind().play_at(id, point, volume, 1.);
    }
    manager.call("play_at", vslice![*id, point, volume]).to()
}

pub(crate) fn play(
    audio: &mut Obj,
    kind: &StringName,
    key: &StringName,
    point: Vector3,
    volume: f64,
    voice: bool,
) -> i64 {
    if !AUDIO.extends(audio) || AUDIO.own(audio) & (if voice { 8 } else { 1 }) != 0 {
        return if voice {
            audio.call("special_voice", vslice![*kind, point]).to()
        } else {
            audio.call("cue_at", vslice![*kind, *key, point, volume]).to()
        };
    }
    let id = cue(audio, kind, key);
    if id.is_empty() {
        return 0;
    }
    if voice {
        duck(audio, &StringName::from("special_voice"), 1.6);
    }
    at(audio, &id, point, volume)
}

#[godot_api(secondary)]
impl GSSimZzMusic {
    #[func]
    fn prepare(mut audio: Obj, kind: StringName) {
        let _entered = crate::stock::entered(&audio, "prepare_hit_cue");
        prepare(&mut audio, &kind)
    }
    #[func]
    fn read_cues(audio: Obj, kind: StringName) -> VarDictionary {
        read(&audio, &kind)
    }
    #[func]
    fn cue(mut audio: Obj, kind: StringName, key: StringName) -> StringName {
        let _entered = crate::stock::entered(&audio, "cue");
        cue(&mut audio, &kind, &key)
    }
    #[func]
    fn cue_at(
        mut audio: Obj,
        kind: StringName,
        key: StringName,
        point: Vector3,
        volume: f64,
        voice: bool,
    ) -> i64 {
        let hook = if voice {
            "special_voice"
        } else {
            "cue_at"
        };
        let _entered = crate::stock::entered(&audio, hook);
        play(&mut audio, &kind, &key, point, volume, voice)
    }
}
