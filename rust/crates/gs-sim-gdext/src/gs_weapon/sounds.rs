//! The handling sounds of a gun in the hands or heard from across the room.
use crate::shot_frame::GSSimShotFrame;
use crate::stock::Stock;
use godot::classes::{AudioStream, AudioStreamPlayer3D, ResourceLoader, Script, Time};
use godot::global::randi;
use godot::prelude::*;
use godot::tools::try_load;

type Obj = Gd<Object>;
type Stream = Gd<AudioStream>;

const SOUND: &str = "res://addons/fc_weapons/view/aw_weapon_sound.gd";
const CUES: &str = "res://addons/fc_weapons/view/aw_gun_cues.gd";
const MODERN: &str = "res://addons/fc_weapons/view/aw_modern_cues.gd";
const STOCK: &str = "res://addons/gs_weapon/core/gs_weapon_sound.gd";
const GUNS: &str = "res://addons/fc_weapons/assets/sounds/";
const STOCK_DIR: &str = "res://addons/gs_audio/stock/weapons/";

static FX: Stock = Stock::new(
    "aw_shot_fx.gd",
    &[
        "play_reload",
        "play_cue",
        "play_mode_click",
        "play_dry",
        "play_equip",
        "play_reload_shell",
        "_play",
        "stop_flashes",
        "stop_spin",
        "play_spin",
    ],
);

pub(crate) enum Handling {
    Reload(StringName),
    Cue(StringName, f64),
    Mode(StringName),
    Dry,
    Equip(bool),
    Shell,
}

fn script(path: &str) -> Option<Gd<Script>> {
    try_load::<Script>(path).ok()
}
fn table(class: &Gd<Script>, name: &str) -> VarDictionary {
    crate::stock::script_constant(class, name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(crate) fn stock_mapping(table_name: &str, class: &StringName) -> Option<StringName> {
    table(&script(STOCK)?, table_name)
        .get(class)?
        .try_to_relaxed()
        .ok()
}

pub(crate) fn override_for(
    sound: &Gd<Script>,
    id: &StringName,
    cue: &StringName,
) -> Option<Stream> {
    let entries = sound.get("_overrides").to::<VarDictionary>();
    if entries.is_empty() {
        return None;
    }
    entries
        .get(&StringName::from(format!("{id}/{cue}").as_str()))?
        .try_to()
        .ok()
}

fn load(path: &str) -> Option<Stream> {
    if !ResourceLoader::singleton().exists(path) {
        return None;
    }
    try_load::<AudioStream>(path).ok()
}

pub(crate) fn stock(name: &StringName, roll: i64) -> Option<Stream> {
    let class = script(STOCK)?;
    let mut counts = class.get("_counts").to::<VarDictionary>();
    let file = |i: usize| format!("{STOCK_DIR}{name}_{i}.ogg");
    let count = if let Some(count) = counts.get(name) {
        count.to::<i64>() as usize
    } else {
        let mut n = 0;
        while n < 16 && ResourceLoader::singleton().exists(file(n).as_str()) {
            n += 1
        }
        counts.set(name, n as i64);
        n
    };
    if count == 0 {
        return None;
    }
    let index = roll.unsigned_abs() as usize % count;
    if !class.get("keep_streams").booleanize() {
        return load(&file(index));
    }
    let mut streams = class.get("_streams").to::<VarDictionary>();
    let mut variants = streams.get(name).map_or_else(VarArray::new, |v| v.to());
    if variants.is_empty() {
        variants.resize(count, &Variant::nil());
        streams.set(name, &variants);
    }
    if let Ok(hit) = variants.at(index).try_to::<Stream>() {
        return Some(hit);
    }
    let stream = load(&file(index))?;
    variants.set(index, &stream.to_variant());
    Some(stream)
}

pub(crate) fn stream(sound: &mut Gd<Script>, name: &StringName) -> Option<Stream> {
    if let Some(raw) = sound.get("_overrides").to::<VarDictionary>().get(name) {
        return raw.try_to().ok();
    }
    if let Some(class) = script(STOCK)
        && let Some(key) = table(&class, "FIRE").get(name)
        && let Some(stream) = stock(&key.to(), randi() as i64)
    {
        return Some(stream);
    }
    if let Some(raw) = sound.get("_baked").to::<VarDictionary>().get(name) {
        return raw.try_to().ok();
    }
    let recipes = table(sound, "RECIPES");
    let row = recipes
        .get(name)
        .or_else(|| recipes.get(&StringName::from("rifle")))?;
    let hash = name
        .to_variant()
        .call("hash", &[])
        .try_to_relaxed::<i64>()
        .unwrap_or_default();
    let made = bake(&crate::any_dict::element(&row), hash);
    sound.get("_baked").to::<VarDictionary>().set(name, &made);
    Some(made.upcast())
}

pub(crate) fn far(name: &StringName, roll: i64) -> Option<Stream> {
    let fire = table(&script(STOCK)?, "FIRE")
        .get(name)?
        .to::<StringName>()
        .to_string();
    if !fire.ends_with("_fire") {
        return None;
    }
    stock(&StringName::from(&fire.replace("_fire", "_far")), roll)
}

pub(crate) fn impact_takes(sound: &StringName) -> Vec<Stream> {
    let mut takes = Vec::new();
    for name in [sound.clone(), StringName::from("impact")] {
        for index in 0..16 {
            let file = format!("{STOCK_DIR}{name}_{index}.ogg");
            if !ResourceLoader::singleton().exists(&file) {
                break;
            }
            if let Some(sample) = stock(&name, index) {
                takes.push(sample);
            }
        }
        if !takes.is_empty() {
            return takes;
        }
    }
    if let Some(mut sound) = script(SOUND)
        && let Some(sample) = stream(&mut sound, &"impact".into())
    {
        takes.push(sample);
    }
    takes
}

fn cue_stream(class: &Gd<Script>, path: &str) -> Option<Stream> {
    let mut cache = class.get("_cache").to::<VarDictionary>();
    if let Some(hit) = cache.get(path) {
        return hit.try_to().ok();
    }
    let made = load(path);
    cache.set(path, &made.to_variant());
    made
}

fn gun_cue(
    frame: &mut Gd<GSSimShotFrame>,
    id: &StringName,
    cue: &StringName,
    roll: i64,
) -> Option<Stream> {
    if id.is_empty() {
        return None;
    }
    let class = script(CUES)?;
    let gun = GSSimShotFrame::gun_name(frame, id);
    let count = |rows: &VarDictionary, key: &StringName| {
        rows.get(key)
            .and_then(|row| row.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get(cue))
            .map_or(0, |n| n.to::<i64>())
    };
    let mut n = count(&table(&class, "CUES"), &gun);
    if n == 0
        && let Some(modern) = script(MODERN)
    {
        n = count(&table(&modern, "CUES"), &gun)
    }
    if n > 0 {
        return cue_stream(&class, &format!("{GUNS}{gun}/cue_{cue}_{}.ogg", roll % n));
    }
    let mut sets = table(&class, "GUN_SET")
        .get(&gun)
        .map_or_else(VarArray::new, |v| v.to());
    sets = sets.duplicate_shallow();
    sets.push(&StringName::from("common").to_variant());
    let cues = table(&class, "SETS");
    for set in sets.iter_shared() {
        let name = set.to::<StringName>();
        let n = count(&cues, &name);
        if n > 0 {
            return cue_stream(
                &class,
                &format!("{GUNS}handling/{name}/cue_{cue}_{}.ogg", roll % n),
            );
        }
    }
    None
}

pub(super) fn mode(id: &StringName) -> StringName {
    if *id == "machine_pistol" {
        return "mode_click_light".into();
    }
    let Some(class) = script(SOUND) else {
        return "mode_click_heavy".into();
    };
    let kind = super::aw_sound::class(&class, id, "").to_variant();
    match kind.stringify().to_string().as_str() {
        "light" | "magnum" => "mode_click_light".into(),
        "smg" | "rifle" => "mode_click_rifle".into(),
        _ => "mode_click_heavy".into(),
    }
}

fn feel(
    frame: &mut Gd<GSSimShotFrame>,
    sound: &mut Gd<Script>,
    id: &StringName,
    stage: &StringName,
) -> Option<Stream> {
    if let Some(own) = override_for(sound, id, stage) {
        return Some(own);
    }
    if let Some(own) = sound.get("_overrides").to::<VarDictionary>().get(stage) {
        return own.try_to().ok();
    }
    if !id.is_empty()
        && let Some(class) = script(STOCK)
    {
        let kind = GSSimShotFrame::class_of(frame, id, "");
        if let Some(name) = table(&class, "FEEL").get(&kind) {
            let key = StringName::from(format!("{stage}_{}", name.stringify()).as_str());
            if let Some(real) = stock(&key, randi() as i64) {
                return Some(real);
            }
        }
    }
    stream(sound, stage)
}

fn reload(
    frame: &mut Gd<GSSimShotFrame>,
    sound: &mut Gd<Script>,
    id: &StringName,
    stage: &StringName,
) -> Option<Stream> {
    if let Some(own) = override_for(sound, id, stage) {
        return Some(own);
    }
    if let Some(own) = sound.get("_overrides").to::<VarDictionary>().get(stage) {
        return own.try_to().ok();
    }
    let kind = GSSimShotFrame::class_of(frame, id, "");
    if kind == "shotgun" {
        if let Some(real) = stock(&"reload_shell".into(), randi() as i64) {
            return Some(real);
        }
    } else if let Some(class) = script(STOCK)
        && let Some(name) = table(&class, "RELOAD_CLASS").get(&kind)
    {
        let key = StringName::from(format!("{stage}_{}", name.stringify()).as_str());
        if let Some(real) = stock(&key, randi() as i64) {
            return Some(real);
        }
    }
    stock(stage, randi() as i64).or_else(|| stream(sound, stage))
}

fn fallback(fx: &mut Gd<Node3D>, id: &StringName, at: Vector3, action: Handling) {
    match action {
        Handling::Reload(stage) => fx.call("play_reload", vslice![stage, at, *id]),
        Handling::Cue(cue, db) => fx.call("play_cue", vslice![cue, at, db, *id]),
        Handling::Mode(_) => fx.call("play_mode_click", vslice![at, *id]),
        Handling::Dry => fx.call("play_dry", vslice![at, *id]),
        Handling::Equip(thrown) => fx.call("play_equip", vslice![at, thrown, *id]),
        Handling::Shell => fx.call("play_reload_shell", vslice![at, *id]),
    };
}

pub(crate) fn play(fx: &mut Gd<Node3D>, id: &StringName, at: Vector3, action: Handling) {
    let bit = match &action {
        Handling::Reload(_) => 1,
        Handling::Cue(..) => 2,
        Handling::Mode(_) => 4,
        Handling::Dry => 8,
        Handling::Equip(_) => 16,
        Handling::Shell => 32,
    };
    if super::zee::audio::stock(fx, bit) {
        super::zee::audio::play(fx, id, at, action);
        return;
    }
    if !FX.extends(fx) || FX.own(fx) & bit != 0 {
        fallback(fx, id, at, action);
        return;
    }
    stock_play(fx, id, at, action)
}

fn stock_play(fx: &mut Gd<Node3D>, id: &StringName, at: Vector3, action: Handling) {
    if !matches!(&action, Handling::Reload(_)) && !fx.is_inside_tree() {
        return;
    }
    if matches!(
        &action,
        Handling::Cue(..) | Handling::Dry | Handling::Mode(_)
    ) && !fx.get("sounds").booleanize()
    {
        return;
    }
    let Ok(mut frame) = fx.get("_frame").try_to::<Gd<GSSimShotFrame>>() else {
        return;
    };
    let Some(mut sound) = script(SOUND) else {
        return;
    };
    let (stream, db) = match action {
        Handling::Reload(stage) => (reload(&mut frame, &mut sound, id, &stage), -4.0),
        Handling::Mode(name) => (stream(&mut sound, &name), -2.0),
        Handling::Cue(cue, db) => {
            let roll = randi() as i64;
            let own =
                override_for(&sound, id, &cue).or_else(|| gun_cue(&mut frame, id, &cue, roll));
            (
                own.or_else(|| stock(&StringName::from(format!("cue_{cue}").as_str()), roll)),
                db - 4.0,
            )
        }
        Handling::Dry => {
            let now = Time::singleton().get_ticks_msec() as i64;
            if now - fx.get("_last_dry_msec").to::<i64>() < 250 {
                return;
            }
            fx.set("_last_dry_msec", &now.to_variant());
            let cue = StringName::from("dry");
            let own = override_for(&sound, id, &cue)
                .or_else(|| gun_cue(&mut frame, id, &cue, randi() as i64));
            (own.or_else(|| feel(&mut frame, &mut sound, id, &cue)), -4.0)
        }
        Handling::Equip(thrown) => {
            let cue = StringName::from(if thrown { "pin_pull" } else { "equip" });
            let own = override_for(&sound, id, &cue).or_else(|| {
                if thrown {
                    stock(&cue, randi() as i64)
                } else {
                    gun_cue(&mut frame, id, &"draw".into(), randi() as i64)
                }
            });
            (
                own.or_else(|| feel(&mut frame, &mut sound, id, &"equip".into())),
                -6.0,
            )
        }
        Handling::Shell => {
            let cue = StringName::from("shell_load");
            let own = override_for(&sound, id, &cue)
                .or_else(|| gun_cue(&mut frame, id, &cue, randi() as i64));
            (
                own.or_else(|| stream(&mut sound, &"reload_shell".into())),
                -4.0,
            )
        }
    };
    let falloff = StringName::from("handling");
    if FX.own(fx) & 64 != 0 {
        fx.call("_play", vslice![stream, at, db, falloff]);
    } else {
        GSSimShotFrame::voice(frame, fx.clone(), stream, at, db, falloff)
    }
}

pub(crate) fn stop_flashes(fx: &mut Obj) {
    if super::zee::audio::stock(fx, 128) {
        stop_flashes_stock(fx);
        return;
    }
    if !FX.extends(fx) || FX.own(fx) & 128 != 0 {
        fx.call("stop_flashes", &[]);
        return;
    }
    stop_flashes_stock(fx)
}

fn stop_flashes_stock(fx: &mut Obj) {
    for value in fx
        .get("_pack_flashes")
        .to::<VarDictionary>()
        .values_array()
        .iter_shared()
    {
        if let Ok(mut flash) = value.try_to::<Obj>()
            && flash.is_instance_valid()
            && flash.has_method("stop")
        {
            crate::gs_fx::muzzle::flash::stop(&mut flash);
        }
    }
}

pub(super) fn spin(fx: &mut Obj, part: &StringName, at: Vector3) {
    if !FX.extends(fx) || FX.own(fx) & 512 != 0 {
        fx.call("play_spin", vslice![*part, at]);
        return;
    }
    stock_spin(fx, part, at)
}

fn stock_spin(fx: &mut Obj, part: &StringName, at: Vector3) {
    if !matches!(
        part.to_string().as_str(),
        "spin_up" | "spin_loop" | "spin_down"
    ) {
        return;
    }
    let Some(class) = script(CUES) else { return };
    let Some(mut stream) = cue_stream(&class, &format!("{GUNS}minigun/{part}.ogg")) else {
        return;
    };
    if !stream.get("loop").is_nil() {
        stream.set("loop", &(*part == "spin_loop").to_variant())
    }
    if !fx.get("sounds").booleanize()
        || !fx
            .clone()
            .try_cast::<Node3D>()
            .is_ok_and(|node| node.is_inside_tree())
    {
        return;
    }
    let mut voice = if let Ok(voice) = fx.get("_spin_voice").try_to::<Gd<AudioStreamPlayer3D>>() {
        voice
    } else {
        let mut voice = AudioStreamPlayer3D::new_alloc();
        voice.set_name("SpinVoice");
        voice.set_as_top_level(true);
        voice.set_unit_size(12.0);
        voice.set_max_distance(120.0);
        fx.clone().cast::<Node3D>().add_child(&voice);
        fx.set("_spin_voice", &voice.to_variant());
        voice
    };
    fx.emit_signal("heard", vslice![stream]);
    voice.set_bus(&fx.get("bus").to::<StringName>());
    voice.set_stream(&stream);
    voice.set_volume_db((fx.get("volume_db").to::<f64>() - 6.0) as f32);
    voice.set_global_position(at);
    voice.play();
}

pub(super) fn stop_spin(fx: &mut Obj) {
    if !FX.extends(fx) || FX.own(fx) & 256 != 0 {
        fx.call("stop_spin", &[]);
        return;
    }
    stop_spin_stock(fx);
}

fn stop_spin_stock(fx: &mut Obj) {
    if let Ok(mut voice) = fx.get("_spin_voice").try_to::<Gd<AudioStreamPlayer3D>>()
        && voice.is_instance_valid()
    {
        voice.stop()
    }
}

#[godot_api(secondary)]
impl GSSimShotFrame {
    #[func]
    fn play_reload(mut fx: Gd<Node3D>, stage: StringName, at: Vector3, id: StringName) {
        stock_play(&mut fx, &id, at, Handling::Reload(stage))
    }

    #[func]
    fn play_cue(mut fx: Gd<Node3D>, cue: StringName, at: Vector3, db: f64, id: StringName) {
        stock_play(&mut fx, &id, at, Handling::Cue(cue, db))
    }

    #[func]
    fn play_mode_click(mut fx: Gd<Node3D>, at: Vector3, id: StringName) {
        stock_play(&mut fx, &id, at, Handling::Mode(mode(&id)))
    }

    #[func]
    fn play_dry(mut fx: Gd<Node3D>, at: Vector3, id: StringName) {
        stock_play(&mut fx, &id, at, Handling::Dry)
    }

    #[func]
    fn play_equip(mut fx: Gd<Node3D>, at: Vector3, thrown: bool, id: StringName) {
        stock_play(&mut fx, &id, at, Handling::Equip(thrown))
    }

    #[func]
    fn play_reload_shell(mut fx: Gd<Node3D>, at: Vector3, id: StringName) {
        stock_play(&mut fx, &id, at, Handling::Shell)
    }

    #[func]
    fn play_spin(mut fx: Obj, part: StringName, at: Vector3) {
        stock_spin(&mut fx, &part, at)
    }

    #[func]
    fn stop_spin(mut fx: Obj) {
        stop_spin_stock(&mut fx)
    }

    #[func]
    fn stop_flashes(mut fx: Obj) {
        stop_flashes_stock(&mut fx)
    }
}

const RATE: f64 = 22050.0;
fn pole(hz: f64) -> f64 {
    1.0 - (-std::f64::consts::TAU * hz.clamp(1., RATE * 0.45) / RATE).exp()
}
fn noise(index: i64, salt: i64, frames: i64) -> f64 {
    #[cfg(any(feature = "weapon", feature = "audio"))]
    {
        use gs_sim_weapon::shot;
        shot::unit_from(shot::mix4(index, salt, frames, 0x5eed)) * 2.0 - 1.0
    }
    #[cfg(not(any(feature = "weapon", feature = "audio")))]
    {
        let mut x = crate::random::mix(index as u64);
        for value in [salt, frames, 0x5eed] {
            x = crate::random::mix(x ^ (value as u64).wrapping_add(0x9e37_79b9_7f4a_7c15));
        }
        (x >> 40) as f64 / 8388608.0 - 1.0
    }
}
fn encode(samples: &[f32], peak: f64, gain: f64) -> Gd<godot::classes::AudioStreamWav> {
    use godot::classes::{AudioStreamWav, audio_stream_wav::Format};
    let mut data = Vec::with_capacity(samples.len() * 2);
    let scale = gain / peak.max(0.0001);
    let attack = (0.0008 * RATE) as i64;
    let release = (0.012 * RATE) as i64;
    for (i, &sample) in samples.iter().enumerate() {
        let gain = (i as f64 / attack as f64).min(1.)
            * ((samples.len() - 1 - i) as f64 / release as f64).min(1.);
        let value = (sample as f64 * scale * gain * 32767.).clamp(-32768., 32767.) as i16;
        data.extend_from_slice(&value.to_le_bytes());
    }
    let mut out = AudioStreamWav::new_gd();
    out.set_format(Format::FORMAT_16_BITS);
    out.set_mix_rate(RATE as i32);
    out.set_stereo(false);
    out.set_data(&PackedByteArray::from(data));
    out
}
fn bake(recipe: &VarDictionary, salt: i64) -> Gd<godot::classes::AudioStreamWav> {
    let number = |name: &str, default: f64| {
        recipe
            .get(name)
            .map_or(default, |v| crate::game_frame::float(&v))
    };
    let length = number("length", 0.3).clamp(0.02, 2.0);
    let frames = (length * RATE) as i64;
    let gain = number("gain", 0.7).clamp(0., 1.);
    let crack = number("crack", 0.);
    let crack_a = pole(number("crack_hz", 5000.));
    let crack_hp = pole(320.);
    let crack_s = number("crack_s", 0.01).max(0.001);
    let body = number("body", 0.);
    let body_hz = number("body_hz", 150.).max(1.);
    let body_to = number("body_to", 50.).max(1.);
    let body_s = number("body_s", 0.05).max(0.001);
    let tail = number("tail", 0.);
    let tail_a = pole(number("tail_hz", 1500.));
    let tail_s = number("tail_s", 0.1).max(0.001);
    let tone = number("tone", 0.);
    let tone_hz = number("tone_hz", 1500.).max(1.);
    let tone_to = number("tone_to", 800.).max(1.);
    let tone_s = number("tone_s", 0.05).max(0.001);
    let whoosh = number("whoosh", 0.);
    let whoosh_lo = number("whoosh_lo", 400.);
    let whoosh_hi = number("whoosh_hi", 2000.);
    let mut samples = Vec::with_capacity(frames as usize);
    let (mut crack_low, mut crack_high, mut tail_low, mut whoosh_low) = (0., 0., 0., 0.);
    let (mut body_phase, mut tone_phase, mut peak) = (0., 0., 0.0f64);
    for i in 0..frames {
        let t = i as f64 / RATE;
        let noise = noise(i, salt, frames);
        let mut sample = 0.;
        if crack > 0. {
            crack_low += crack_a * (noise - crack_low);
            crack_high += crack_hp * (crack_low - crack_high);
            sample += (crack_low - crack_high) * 2.2 * crack * (-t / crack_s).exp();
        }
        if body > 0. {
            let hz = body_hz * (body_to / body_hz).powf((t / (body_s * 3.)).min(1.));
            body_phase += std::f64::consts::TAU * hz / RATE;
            sample += body_phase.sin() * body * (-t / body_s).exp();
        }
        if tail > 0. {
            tail_low += tail_a * (noise - tail_low);
            sample += tail_low * 1.8 * tail * (-t / tail_s).exp();
        }
        if tone > 0. {
            let hz = tone_hz * (tone_to / tone_hz).powf((t / (tone_s * 2.)).min(1.));
            tone_phase += std::f64::consts::TAU * hz / RATE;
            let wave =
                tone_phase.sin() + (tone_phase * 3.).sin() / 3. + (tone_phase * 5.).sin() / 5.;
            sample += wave * 0.8 * tone * (-t / tone_s).exp();
        }
        if whoosh > 0. {
            let bell = (std::f64::consts::PI * t / length).sin();
            whoosh_low += pole(whoosh_lo + (whoosh_hi - whoosh_lo) * bell) * (noise - whoosh_low);
            sample += whoosh_low * 2.4 * whoosh * bell * bell;
        }
        samples.push(sample as f32);
        peak = peak.max(sample.abs());
    }
    encode(&samples, peak, gain)
}
#[godot_api(secondary)]
impl GSSimShotFrame {
    #[func]
    fn shot_bake(recipe: VarDictionary, salt: i64) -> Gd<godot::classes::AudioStreamWav> {
        bake(&recipe, salt)
    }
    #[func]
    fn shot_stream(name: StringName, zee: bool) -> Option<Stream> {
        let mut sound = script(if zee {
            "res://addons/zee_weapons/view/zee_weapon_sound.gd"
        } else {
            SOUND
        })?;
        stream(&mut sound, &name)
    }
}
