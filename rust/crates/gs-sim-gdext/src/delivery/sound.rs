//! `GSSimDeliverySound`: mg-dangerous-delivery's mix for one frame: your engine, tyres, rain and wind eased to where they
//! should be, the brakes' hiss, the bed on foot, and the loops of trucks that went away.

use godot::prelude::*;

type Obj = Gd<Object>;

pub(super) const SILENT_DB: f64 = -60.0;
const OFF_DB: f64 = -80.0;
const TOP_SPEED: f64 = 22.0;
const OWN_IDLE_DB: f64 = -6.0;
const OWN_FULL_DB: f64 = 2.0;
const RAIN_DB: f64 = -13.0;
const WIND_DB: f64 = -5.0;
const SQUEAL_DB: f64 = -12.0;
/// Sideways speed (m/s) where the tyres start to sing and where they are as loud as they get.
const SQUEAL: (f64, f64) = (1.5, 6.0);
/// Braking (m/s2) that sings above [`BRAKE_FAST`], up to [`BRAKE_SHARE`] of the full squeal.
const BRAKE: (f64, f64) = (4.5, 7.5);
const BRAKE_FAST: f64 = 4.0;
const BRAKE_SHARE: f64 = 0.7;
const FOOT_BED_DB: f64 = 11.0;
/// Where each gear ends, as a share of [`TOP_SPEED`].
const SHIFTS: [f64; 6] = [0.0, 0.14, 0.32, 0.52, 0.76, 1.0];

fn db_to_linear(db: f64) -> f64 {
    (db * 0.115_129_254_649_702_28).exp()
}

fn linear_to_db(linear: f64) -> f64 {
    linear.ln() * 8.685_889_638_065_037
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// How far `x` is from `ends.0` to `ends.1`, 0 to 1.
fn within(x: f64, ends: (f64, f64)) -> f64 {
    ((x - ends.0) / (ends.1 - ends.0)).clamp(0.0, 1.0)
}

/// The engine's pitch from the box's real gear and revs; with no gear known, from speed alone.
fn gear_pitch(speed: f64, gear: i64, rev: f64) -> f64 {
    let f = (speed.abs() / TOP_SPEED).clamp(0.0, 1.0);
    let rev = if gear > 0 {
        lerp(0.3, 1.0, rev.clamp(0.0, 1.0))
    } else {
        SHIFTS
            .windows(2)
            .find(|gear| f <= gear[1])
            .map_or(f, |gear| {
                lerp(0.3, 1.0, (f - gear[0]) / (gear[1] - gear[0]))
            })
    };
    0.55 + rev * (f / 0.03).clamp(0.0, 1.0) * 0.9
}

static MANAGER: crate::stock::Stock = crate::stock::Stock::new(
    "gs_audio_manager.gd",
    &[
        "play",
        "play_at",
        "_start",
        "stop",
        "_release",
        "move",
        "shape",
        "is_playing",
    ],
);
#[cfg(feature = "audio")]
static SINK: crate::stock::Stock =
    crate::stock::Stock::new("gs_audio_sink_godot.gd", &["stop", "move"]);

fn play(manager: &mut Obj, id: StringName, at: Option<Vector3>, volume: f64, pitch: f64) -> i64 {
    #[cfg(feature = "audio")]
    if MANAGER.extends(manager)
        && MANAGER.own(manager) & (if at.is_some() { 6 } else { 5 }) == 0
        && let Ok(desk) = manager
            .get("desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        return desk
            .bind()
            .start(id, at.unwrap_or_default(), at.is_some(), volume, pitch);
    }
    if let Some(at) = at {
        manager
            .call("play_at", vslice![id, at, volume, pitch])
            .try_to()
            .unwrap_or_default()
    } else {
        manager
            .call("play", vslice![id, volume, pitch])
            .try_to()
            .unwrap_or_default()
    }
}

fn stop(manager: &mut Obj, handle: i64) {
    #[cfg(feature = "audio")]
    if MANAGER.extends(manager)
        && MANAGER.own(manager) & 24 == 0
        && let Ok(desk) = manager
            .get("desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
        && object(manager, "sink")
            .is_some_and(|sink| SINK.extends(&sink) && SINK.own(&sink) & 1 == 0)
    {
        desk.bind().stop_voice(handle);
        return;
    }
    manager.call("stop", vslice![handle]);
}

fn move_loop(manager: &mut Obj, handle: i64, at: Vector3) {
    #[cfg(feature = "audio")]
    if MANAGER.extends(manager)
        && MANAGER.own(manager) & 32 == 0
        && let Ok(desk) = manager
            .get("desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
        && object(manager, "sink")
            .is_some_and(|sink| SINK.extends(&sink) && SINK.own(&sink) & 2 == 0)
    {
        desk.bind().move_voice(handle, at);
        return;
    }
    manager.call("move", vslice![handle, at]);
}

fn playing(manager: &mut Obj, handle: i64) -> bool {
    if MANAGER.extends(manager) && MANAGER.own(manager) & 128 == 0 {
        return table(manager, "_playing").contains_key(handle);
    }
    manager.call("is_playing", vslice![handle]).booleanize()
}

fn shape(manager: &mut Obj, handle: i64, volume: f64, pitch: f64) {
    #[cfg(feature = "audio")]
    if let Ok(desk) = manager
        .get("shape_desk")
        .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        desk.bind().shape(handle, volume, pitch);
        return;
    }
    manager.call("shape", vslice![handle, volume, pitch]);
}

/// Eases loop `key` of `loops` towards `target` (dB, pitch), starting it when it becomes audible and stopping it when it
/// does not. `at` places a positional one. Started again whenever idle: the manager refuses a distant positional sound
/// at its start.
pub(super) fn shape_loop(
    manager: &mut Obj,
    loops: &mut VarDictionary,
    key: &StringName,
    id: &str,
    target: (f64, f64),
    k: f64,
    at: Option<Vector3>,
) {
    let mut state = loops
        .get(key)
        .and_then(|state| state.try_to::<VarDictionary>().ok())
        .unwrap_or_else(|| {
            let mut state = VarDictionary::new();
            state.set("id", &StringName::from(id));
            state.set("handle", 0);
            state.set("db", OFF_DB);
            state.set("pitch", target.1);
            loops.set(key, &state.clone());
            state
        });
    let number = |state: &VarDictionary, name: &str, or: f64| {
        state
            .get(name)
            .and_then(|value| value.try_to_relaxed::<f64>().ok())
            .unwrap_or(or)
    };
    let db = lerp(number(&state, "db", OFF_DB), target.0, k);
    let pitch = lerp(number(&state, "pitch", target.1), target.1, k);
    state.set("db", db);
    state.set("pitch", pitch);
    let mut handle = handle_of(&state);
    if db < SILENT_DB {
        if handle != 0 {
            stop(manager, handle);
            state.set("handle", 0);
        }
        return;
    }
    let volume = db_to_linear(db);
    if handle == 0 || !playing(manager, handle) {
        handle = play(manager, StringName::from(id), at, volume, pitch);
        state.set("handle", handle);
    } else if let Some(at) = at {
        move_loop(manager, handle, at);
    }
    if handle != 0 {
        shape(manager, handle, volume, pitch);
    }
}

fn handle_of(state: &VarDictionary) -> i64 {
    state
        .get("handle")
        .and_then(|value| value.try_to_relaxed::<i64>().ok())
        .unwrap_or(0)
}

fn real(from: &Obj, name: &str) -> f64 {
    from.get(name).try_to_relaxed().unwrap_or(0.0)
}

fn flag(from: &Obj, name: &str) -> bool {
    from.get(name).try_to_relaxed().unwrap_or(false)
}

fn object(from: &Obj, name: &str) -> Option<Obj> {
    let value = from.get(name);
    value.try_to::<Option<Obj>>().ok().flatten()
}

fn table(from: &Obj, name: &str) -> VarDictionary {
    from.get(name).try_to().unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeliverySound {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimDeliverySound {
    /// One frame of `audio`'s mix. `bed` is the ambience's own level, which its drive is a multiple of.
    #[func(gd_self)]
    pub(super) fn frame(_this: Gd<Self>, mut audio: Obj, bed: f64, delta: f64) {
        crate::calls::hit("GSSimDeliverySound.frame");
        let Some(mut manager) = object(&audio, "manager") else {
            return;
        };
        let speed = real(&audio, "speed");
        let pace = speed.abs();
        let mut decel = real(&audio, "_decel");
        if delta > 0.0 {
            let now = if pace > 0.0 {
                (real(&audio, "_last_speed") - speed) / delta
            } else {
                0.0
            };
            decel = lerp(decel, now, 1.0 - (-delta * 6.0).exp());
            audio.set("_decel", &decel.to_variant());
            audio.set("_last_speed", &speed.to_variant());
        }
        let driving = flag(&audio, "driving");
        let braking = flag(&audio, "braking");
        let weather = table(&audio, "weather");
        let raining = weather
            .get("sky")
            .and_then(|sky| sky.try_to_relaxed::<i64>().ok())
            == Some(1);
        let windy = weather.get("wind").is_some_and(|wind| wind.booleanize());
        let mut skid = within(real(&audio, "slide"), SQUEAL);
        if braking && pace > BRAKE_FAST {
            skid = skid.max(within(decel, BRAKE) * BRAKE_SHARE);
        }
        let heard = |on: bool, db: f64| if on { db } else { OFF_DB };
        let throttle = real(&audio, "throttle").clamp(0.0, 1.0);
        let gear = audio.get("gear").try_to_relaxed::<i64>().unwrap_or(0);
        let pitch = gear_pitch(speed, gear, real(&audio, "rev"));
        let k = 1.0 - (-delta * 8.0).exp();
        let mut loops = table(&audio, "_loops");
        for (name, id, db, pitch, k) in [
            (
                "own",
                "engine",
                heard(driving, lerp(OWN_IDLE_DB, OWN_FULL_DB, throttle)),
                pitch,
                k,
            ),
            (
                "squeal",
                "squeal",
                heard(driving && skid > 0.02, SQUEAL_DB + linear_to_db(skid)),
                1.0,
                k,
            ),
            (
                "rain",
                "rain",
                heard(driving && raining, RAIN_DB),
                1.0,
                k * 0.3,
            ),
            (
                "wind",
                "wind",
                heard(driving && windy, WIND_DB),
                1.0,
                k * 0.3,
            ),
        ] {
            let key = StringName::from(name);
            shape_loop(&mut manager, &mut loops, &key, id, (db, pitch), k, None);
        }
        if braking && !flag(&audio, "_was_braking") && pace > 3.0 && driving {
            play(&mut manager, "brake_hiss".into(), None, 1., 1.);
        }
        audio.set("_was_braking", &braking.to_variant());
        let foot = real(&audio, "_foot");
        let foot = if driving {
            (foot - delta).max(0.0)
        } else {
            (foot + delta).min(1.0)
        };
        audio.set("_foot", &foot.to_variant());
        if let Some(mut ambience) = object(&audio, "ambience") {
            ambience.set(
                "drive",
                &(db_to_linear(FOOT_BED_DB * foot) / bed).to_variant(),
            );
        }
        // A truck that was not fed since the last frame has gone (left, or its node was freed).
        let mut fed = table(&audio, "_fed");
        let gone: Vec<Variant> = loops
            .keys_shared()
            .filter(|key| {
                key.stringify().to_string().starts_with("truck:") && !fed.contains_key(key)
            })
            .collect();
        for key in gone {
            let handle = loops
                .get(&key)
                .and_then(|state| state.try_to::<VarDictionary>().ok())
                .map_or(0, |state| handle_of(&state));
            if handle != 0 {
                stop(&mut manager, handle);
            }
            loops.remove(&key);
        }
        fed.clear();
    }
}
