//! Sound classes and the six pooled voices of a Zee shot.
use super::{GSSimRigHooks, Obj};
use crate::gs_weapon::sounds::{self, Handling};
use crate::stock::Stock;
use godot::classes::{AudioStream, AudioStreamPlayer3D, Script, Time};
use godot::global::{randf_range, randi};
use godot::prelude::*;
type Stream = Gd<AudioStream>;
const SOUND: &str = "res://addons/zee_weapons/view/zee_weapon_sound.gd";
const STOCK: &str = "res://addons/gs_weapon/core/gs_weapon_sound.gd";
static AUDIO: Stock = Stock::new(
    "zee_shot_fx_audio.gd",
    &[
        "play_reload",
        "play_cue",
        "play_mode_click",
        "play_dry",
        "play_equip",
        "play_reload_shell",
        "_play",
        "stop_flashes",
        "_make_voice",
        "_report",
        "_layered",
        "_play_tail",
        "_schedule_casing",
        "_play_casing",
    ],
);
static PROVIDER: Stock = Stock::new("zee_art_provider.gd", &["sound_class"]);

pub(in crate::gs_weapon) fn stock(fx: &Gd<impl Inherits<Object>>, bit: u32) -> bool {
    AUDIO.extends(fx) && AUDIO.own(fx) & bit == 0
}
fn sound() -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(SOUND).ok()
}
fn table(class: &Gd<Script>, name: &str) -> VarDictionary {
    crate::stock::script_constant(class, name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(crate) fn class(id: &StringName, kind: &StringName) -> StringName {
    match kind.to_string().as_str() {
        "beam" | "throw" | "swing" => return kind.clone(),
        _ => {}
    }
    if let Some(sound) = sound() {
        if let Some(own) = sound.get("_classes").to::<VarDictionary>().get(id) {
            return own.to();
        }
        let provider = sound.get("art_provider").try_to::<Obj>().ok();
        let class = match provider {
            Some(provider) if !PROVIDER.extends(&provider) || PROVIDER.own(&provider) != 0 => {
                provider.clone().call("sound_class", vslice![*id]).to()
            }
            _ => table(&sound, "WEAPONS")
                .get(id)
                .map_or_else(StringName::default, |v| v.to()),
        };
        if !class.is_empty() {
            return class;
        }
    }
    if *kind == "spawn" {
        "launcher".into()
    } else {
        "rifle".into()
    }
}

pub(in crate::gs_weapon) fn mode(id: &StringName) -> StringName {
    if *id == "machine_pistol" {
        return "mode_click_light".into();
    }
    match class(id, &StringName::default()).to_string().as_str() {
        "light" | "magnum" => "mode_click_light".into(),
        "smg" | "rifle" => "mode_click_rifle".into(),
        _ => "mode_click_heavy".into(),
    }
}

fn handling(id: &StringName, stage: &StringName, reload: bool) -> Option<Stream> {
    let mut sound = sound()?;
    let overrides = sound.get("_overrides").to::<VarDictionary>();
    let own = StringName::from(format!("{id}/{stage}").as_str());
    if let Some(value) = overrides.get(&own).or_else(|| overrides.get(stage)) {
        return value.try_to().ok();
    }
    if reload || !id.is_empty() {
        let kind = class(id, &StringName::default());
        let stock = godot::tools::try_load::<Script>(STOCK).ok()?;
        let group = if reload { "RELOAD_CLASS" } else { "FEEL" };
        if reload && kind == "shotgun" {
            if let Some(stream) = sounds::stock(&"reload_shell".into(), randi() as i64) {
                return Some(stream);
            }
        } else if let Some(name) = table(&stock, group).get(&kind) {
            let key = StringName::from(format!("{stage}_{}", name.stringify()).as_str());
            if let Some(stream) = sounds::stock(&key, randi() as i64) {
                return Some(stream);
            }
        }
        if let Some(stream) = sounds::stock(stage, randi() as i64) {
            return Some(stream);
        }
    }
    sounds::stream(&mut sound, stage)
}

fn voice(fx: &mut Gd<Node3D>) -> Option<Gd<AudioStreamPlayer3D>> {
    let mut voices = fx
        .get("_voices")
        .try_to::<Array<Gd<AudioStreamPlayer3D>>>()
        .ok()?;
    if let Some(idle) = voices
        .iter_shared()
        .find(|v| v.is_instance_valid() && !v.is_playing())
    {
        return Some(idle);
    }
    if voices.len() >= 6 {
        let oldest = voices.pop_front().filter(Gd::is_instance_valid)?;
        voices.push(&oldest);
        return Some(oldest);
    }
    if AUDIO.own(fx) & 256 != 0 {
        return fx.call("_make_voice", &[]).try_to().ok();
    }
    let mut voice = AudioStreamPlayer3D::new_alloc();
    voice.set_name(&format!("Voice{}", voices.len()));
    voice.set_as_top_level(true);
    voice.set_unit_size(12.0);
    voice.set_max_distance(260.0);
    fx.add_child(&voice);
    voices.push(&voice);
    Some(voice)
}

fn say(fx: &mut Gd<Node3D>, stream: Option<Stream>, at: Vector3, db: f64) {
    if !fx.get("sounds").booleanize() {
        return;
    }
    let Some(stream) = stream else { return };
    if AUDIO.own(fx) & 64 != 0 {
        fx.call("_play", vslice![stream, at, db]);
        return;
    }
    let Some(mut voice) = voice(fx) else { return };
    fx.emit_signal("heard", vslice![stream]);
    voice.set_bus(&fx.get("bus").to::<StringName>());
    voice.set_stream(&stream);
    voice.set_volume_db((fx.get("volume_db").to::<f64>() + db) as f32);
    voice.set_pitch_scale(randf_range(0.94, 1.06) as f32);
    voice.set_global_position(at);
    voice.play();
}

pub(in crate::gs_weapon) fn play(
    fx: &mut Gd<Node3D>,
    id: &StringName,
    at: Vector3,
    action: Handling,
) {
    if !matches!(&action, Handling::Reload(_)) && !fx.is_inside_tree() {
        return;
    }
    let (stream, db) = match action {
        Handling::Reload(stage) => (handling(id, &stage, true), -4.0),
        Handling::Mode(mode) => {
            if !fx.get("sounds").booleanize() {
                return;
            }
            (
                sound().and_then(|mut sound| sounds::stream(&mut sound, &mode)),
                -2.0,
            )
        }
        Handling::Dry => {
            let now = Time::singleton().get_ticks_msec() as i64;
            if !fx.get("sounds").booleanize() || now - fx.get("_last_dry_msec").to::<i64>() < 250 {
                return;
            }
            fx.set("_last_dry_msec", &now.to_variant());
            (handling(id, &"dry".into(), false), -4.0)
        }
        Handling::Equip(thrown) => {
            let pin = thrown
                .then(|| sounds::stock(&"pin_pull".into(), randi() as i64))
                .flatten();
            (pin.or_else(|| handling(id, &"equip".into(), false)), -6.0)
        }
        Handling::Shell => (
            sound().and_then(|mut sound| sounds::stream(&mut sound, &"reload_shell".into())),
            -4.0,
        ),
        Handling::Cue(..) => return,
    };
    say(fx, stream, at, db)
}

fn single(id: &StringName, class: &StringName) -> Option<Stream> {
    let mut sound = sound()?;
    if let Some(own) = sound.get("_overrides").to::<VarDictionary>().get(id) {
        return own.try_to().ok();
    }
    sounds::stream(&mut sound, class)
}

fn layered(
    fx: &mut Gd<Node3D>,
    id: &StringName,
    kind: &StringName,
    class: &StringName,
    at: Vector3,
) -> bool {
    if AUDIO.own(fx) & 1024 != 0 {
        return fx.call("_layered", vslice![*id, *kind, at]).booleanize();
    }
    if !fx.get("layered_shots").booleanize() || !fx.is_inside_tree() {
        return false;
    }
    if layer_class(class).is_empty() {
        return false;
    }
    let mut layers = fx.get("_layers").try_to::<Gd<Node>>().ok();
    if layers.is_none() {
        let Ok(mut script) =
            godot::tools::try_load::<Script>("res://addons/zee_weapons/view/zee_shot_layers.gd")
        else {
            return false;
        };
        #[cfg(feature = "audio")]
        let available = crate::gs_weapon::layered::available();
        #[cfg(not(feature = "audio"))]
        let available = false;
        if !available {
            fx.set("layered_shots", &false.to_variant());
            return false;
        }
        let Ok(mut node) = script.call("new", &[]).try_to::<Gd<Node>>() else {
            return false;
        };
        fx.add_child(&node);
        fx.set("_layers", &node.to_variant());
        static SETUP: Stock = Stock::new("zee_shot_layers.gd", &["setup"]);
        #[cfg(feature = "audio")]
        let ready = if SETUP.own(&node) == 0 {
            crate::gs_weapon::layered::setup_stock(&mut node, &fx.get("bus").to(), false)
        } else {
            node.call("setup", &[fx.get("bus")]).booleanize()
        };
        #[cfg(not(feature = "audio"))]
        let ready = false;
        if !ready {
            fx.set("layered_shots", &false.to_variant());
            return false;
        }
        layers = Some(node);
    }
    let Some(mut layers) = layers else {
        return false;
    };
    let listener = fx
        .get_viewport()
        .and_then(|v| v.get_camera_3d())
        .map_or(at, |camera| camera.get_global_position());
    static LAYERS: Stock = Stock::new("zee_shot_layers.gd", &["fire"]);
    if !LAYERS.extends(&layers) || LAYERS.own(&layers) != 0 {
        return layers
            .call("fire", vslice![*class, at, listener])
            .booleanize();
    }
    fire_class(&layers, class, at, listener)
}

/// The stock shot of a weapon class: the suppressed class plays the light set, empty has none.
fn layer_class(class: &StringName) -> StringName {
    match class.to_string().as_str() {
        "suppressed" => "light".into(),
        "light" | "magnum" | "smg" | "rifle" | "heavy" | "sniper" | "shotgun" | "launcher"
        | "minigun" | "beam" | "charge" | "swing" | "throw" => class.clone(),
        _ => StringName::default(),
    }
}

/// One layered shot through a built `zee_shot_layers.gd`; false when it could not play.
fn fire_class(layers: &Gd<Node>, class: &StringName, at: Vector3, listener: Vector3) -> bool {
    let stock = layer_class(class);
    if stock.is_empty() {
        return false;
    }
    if !layers.get("_ready_ok").booleanize() {
        return false;
    }
    let Ok(mut manager) = layers.get("manager").try_to::<Gd<Object>>() else {
        return false;
    };
    manager.set("listener_position", &listener.to_variant());
    if layers.get("_stock").is_nil() {
        return false;
    }
    let id = StringName::from(&format!("shot_{stock}"));
    let Ok(mut player) = layers.get("player").try_to::<Gd<Object>>() else {
        return false;
    };
    if !player.get("_native").is_nil() {
        return crate::shot_report::fire_layers(&player, &id, at, *class == "suppressed", 0.0);
    }
    player
        .call("fire", vslice![id, at, *class == "suppressed"])
        .try_to::<Gd<Object>>()
        .is_ok_and(|result| result.get("ok").booleanize() && result.get("value").to::<i64>() > 0)
}

pub(super) fn report(fx: &mut Gd<Node3D>, id: &StringName, kind: &StringName, at: Vector3) {
    if !stock(fx, 512) {
        fx.call("_report", vslice![*id, *kind, at]);
        return;
    }
    if !fx.get("sounds").booleanize() || *kind == "none" {
        return;
    }
    let indoors = fx
        .get("roof")
        .try_to::<Gd<Object>>()
        .is_ok_and(|roof| roof.get("roofed").booleanize());
    if let Ok(host) = fx.get("shot_sound").try_to::<Callable>()
        && host.is_valid()
        && host.call(vslice![*id, *kind, at, indoors]).booleanize()
    {
        return;
    }
    let class = class(id, kind);
    if layered(fx, id, kind, &class, at) {
        // An override that plays the layers through super has told of them already.
        if AUDIO.own(fx) & 1024 == 0 {
            fx.emit_signal("heard", vslice![single(id, &class)]);
        }
        return;
    }
    let far = if crate::shot_play::away(fx, at).is_some_and(|d| d > 60.0)
        && let Some(sound) = sound()
        && !sound
            .get("_overrides")
            .to::<VarDictionary>()
            .contains_key(id)
        && !sound
            .get("_overrides")
            .to::<VarDictionary>()
            .contains_key(&class)
    {
        sounds::far(&class, randi() as i64)
    } else {
        None
    };
    say(fx, far.or_else(|| single(id, &class)), at, 0.0);
    if !stock(fx, 2048) {
        fx.call("_play_tail", vslice![*id, *kind, at]);
        return;
    }
    tail(fx, &class, indoors, at)
}

fn tail(fx: &mut Gd<Node3D>, class: &StringName, indoors: bool, at: Vector3) {
    if !fx.is_inside_tree() {
        return;
    }
    let Ok(stock) = godot::tools::try_load::<Script>(STOCK) else {
        return;
    };
    let picker = stock.get("tail_picker").to::<Callable>();
    let roll = randi() as i64;
    let stream = if picker.is_valid() {
        picker
            .call(vslice![*class, indoors, roll])
            .try_to::<Stream>()
            .ok()
    } else if indoors {
        sounds::far(class, roll)
    } else {
        None
    };
    let Some(stream) = stream else { return };
    let id = fx.instance_id();
    // Bound, so a stream that only the picker made lives until it plays.
    let play = Callable::from_fn("zee_tail", move |args: &[&Variant]| {
        if let Ok(mut fx) = Gd::<Node3D>::try_from_instance_id(id)
            && fx.is_inside_tree()
            && let Some(stream) = args.first().and_then(|v| v.try_to::<Stream>().ok())
        {
            say(&mut fx, Some(stream), at, -9.0);
        }
    })
    .bind(&[stream.to_variant()]);
    fx.get_tree().create_timer(0.06).connect("timeout", &play);
}

pub(super) fn impact(fx: &mut Gd<Node3D>, at: Vector3, db: f64) {
    let stream = sound().and_then(|mut sound| sounds::stream(&mut sound, &"impact".into()));
    say(fx, stream, at, db)
}

pub(super) fn casing(fx: &mut Gd<Node3D>, at: Vector3, delay: f64) {
    if !stock(fx, 4096) {
        fx.call("_schedule_casing", vslice![at, delay]);
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    if !fx.get("sounds").booleanize()
        || !fx.is_inside_tree()
        || now - fx.get("_last_casing_msec").to::<i64>() < 90
    {
        return;
    }
    fx.set("_last_casing_msec", &now.to_variant());
    let id = fx.instance_id();
    let land = Callable::from_fn("zee_casing", move |_| {
        if let Ok(mut fx) = Gd::<Node3D>::try_from_instance_id(id)
            && fx.is_inside_tree()
        {
            if AUDIO.own(&fx) & 8192 != 0 {
                fx.call("_play_casing", vslice![at]);
            } else {
                play_case(&mut fx, at);
            }
        }
    });
    fx.get_tree()
        .create_timer(0.38 + delay)
        .connect("timeout", &land);
}

fn play_case(fx: &mut Gd<Node3D>, at: Vector3) {
    let stream = sound().and_then(|mut sound| sounds::stream(&mut sound, &"casing".into()));
    say(fx, stream, at - Vector3::new(0.0, 1.2, 0.0), -2.0);
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[cfg(feature = "audio")]
    #[func]
    fn zee_layer_setup(mut layers: Gd<Node>, bus: StringName) -> bool {
        crate::gs_weapon::layered::setup_stock(&mut layers, &bus, false)
    }
    /// The class a weapon's use sounds like: the kind for melee and throws, else the weapon's.
    #[func]
    fn zee_sound_class(id: StringName, kind: StringName) -> StringName {
        class(&id, &kind)
    }
    /// The report of a weapon: a game's own recording, else its class's stream.
    #[func]
    fn zee_stream(id: StringName, kind: StringName) -> Option<Stream> {
        single(&id, &class(&id, &kind))
    }
    /// The dry, equip or (`reload`) reload sound of a weapon.
    #[func]
    fn zee_stage_stream(id: StringName, stage: StringName, reload: bool) -> Option<Stream> {
        handling(&id, &stage, reload)
    }
    #[func]
    fn zee_layer_class(class: StringName) -> StringName {
        layer_class(&class)
    }
    #[func]
    fn zee_layer_fire(layers: Gd<Node>, class: StringName, at: Vector3, listener: Vector3) -> bool {
        fire_class(&layers, &class, at, listener)
    }
    #[func]
    fn zee_report(mut fx: Gd<Node3D>, id: StringName, kind: StringName, at: Vector3) {
        let _entered = crate::stock::entered(&fx, "_report");
        report(&mut fx, &id, &kind, at)
    }
    #[func]
    fn zee_schedule_case(mut fx: Gd<Node3D>, at: Vector3, delay: f64) {
        let _entered = crate::stock::entered(&fx, "_schedule_casing");
        casing(&mut fx, at, delay)
    }
    #[func]
    fn zee_case(mut fx: Gd<Node3D>, at: Vector3) {
        play_case(&mut fx, at)
    }
    #[func]
    fn zee_tail(mut fx: Gd<Node3D>, id: StringName, kind: StringName, at: Vector3) {
        let indoors = fx
            .get("roof")
            .try_to::<Obj>()
            .is_ok_and(|roof| roof.get("roofed").booleanize());
        tail(&mut fx, &class(&id, &kind), indoors, at)
    }
    #[func]
    fn zee_layered(mut fx: Gd<Node3D>, id: StringName, kind: StringName, at: Vector3) -> bool {
        let _entered = crate::stock::entered(&fx, "_layered");
        let class = class(&id, &kind);
        let played = layered(&mut fx, &id, &kind, &class, at);
        if played {
            fx.emit_signal("heard", vslice![single(&id, &class)]);
        }
        played
    }
    #[func]
    fn zee_voice(mut fx: Gd<Node3D>, stream: Option<Stream>, at: Vector3, db: f64) {
        let _entered = crate::stock::entered(&fx, "_play");
        say(&mut fx, stream, at, db)
    }
    #[func]
    fn zee_sound(mut fx: Gd<Node3D>, id: StringName, at: Vector3, kind: StringName, thrown: bool) {
        let action = match kind.to_string().as_str() {
            "dry" => Handling::Dry,
            "mode" => Handling::Mode(mode(&id)),
            "equip" => Handling::Equip(thrown),
            "shell" => Handling::Shell,
            _ => Handling::Reload(kind),
        };
        play(&mut fx, &id, at, action);
    }
}
